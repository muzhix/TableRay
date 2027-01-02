use std::collections::{BTreeMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use mysql_async::prelude::*;
use mysql_async::{Conn, Params, Row, Value};
use tableray_domain::{
    CheckConstraintSpec, ColumnDefaultKind, ColumnSchemaSpec, CompareEndpointDisplay,
    CompareEndpointIdentity, DATABASE_SCHEMA_SNAPSHOT_V1, DatabaseSchemaSnapshot,
    DialectColumnMeta, DialectIndexMeta, DialectTableMeta, EngineError, EngineFeatureFlags,
    EngineKind, ErrorCategory, ExecutionPhase, ForeignKeySpec, IndexKeyPart, IndexKind,
    IndexSchemaSpec, IndexSortDirection, KnownEffect, ObjectIdentity, ObjectType,
    SchemaPermissionGap, SnapshotScopeKind, TableSchemaSnapshot, TriggerSummary,
    UncoveredSchemaItem, compute_database_schema_digest, compute_schema_snapshot_digest,
    validate_sql_identifier,
};

use crate::session::{map_mysql_error, quote_mysql_ident};

pub(crate) async fn table_exists(
    conn: &mut Conn,
    target: &ObjectIdentity,
) -> Result<bool, EngineError> {
    validate_sql_identifier(&target.database, "database")?;
    validate_sql_identifier(&target.object_name, "table")?;

    let db_val = Value::Bytes(target.database.as_bytes().to_vec());
    let tbl_val = Value::Bytes(target.object_name.as_bytes().to_vec());

    let row: Option<i64> = conn
        .exec_first(
            "SELECT 1
             FROM information_schema.TABLES
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?
             LIMIT 1",
            Params::Positional(vec![db_val, tbl_val]),
        )
        .await
        .map_err(|err| map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    Ok(row.is_some())
}

pub(crate) async fn capture_table_schema_snapshot(
    conn: &mut Conn,
    target: &ObjectIdentity,
    engine_kind: EngineKind,
    is_mariadb: bool,
    cached_version: &str,
    features: &EngineFeatureFlags,
) -> Result<TableSchemaSnapshot, EngineError> {
    validate_sql_identifier(&target.database, "database")?;
    validate_sql_identifier(&target.object_name, "table")?;

    let version = if cached_version.trim().is_empty() {
        conn.query_first("SELECT VERSION()")
            .await
            .map_err(|err| map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None))?
            .unwrap_or_else(|| "8.4".to_owned())
    } else {
        cached_version.to_owned()
    };

    let db_val = Value::Bytes(target.database.as_bytes().to_vec());
    let tbl_val = Value::Bytes(target.object_name.as_bytes().to_vec());

    // 1. Table-level metadata
    type TableMetaRow = (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<u64>,
    );
    let table_row: Option<TableMetaRow> = conn
        .exec_first(
            "SELECT t.ENGINE, c.CHARACTER_SET_NAME, t.TABLE_COLLATION, t.ROW_FORMAT,
                    t.TABLE_COMMENT, t.CREATE_OPTIONS, t.AUTO_INCREMENT
             FROM information_schema.TABLES t
             LEFT JOIN information_schema.COLLATION_CHARACTER_SET_APPLICABILITY c
               ON c.COLLATION_NAME = t.TABLE_COLLATION
             WHERE t.TABLE_SCHEMA = ? AND t.TABLE_NAME = ?
             LIMIT 1",
            Params::Positional(vec![db_val.clone(), tbl_val.clone()]),
        )
        .await
        .map_err(|err| map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    let Some((
        engine,
        table_charset,
        table_collation,
        row_format,
        table_comment,
        create_options,
        auto_increment,
    )) = table_row
    else {
        return Err(EngineError::new(
            ErrorCategory::Permission,
            ExecutionPhase::Execute,
            KnownEffect::None,
            false,
            format!(
                "无法读取表 `{}`.`{}` 的结构元数据（对象不存在或当前账号无权限）。",
                target.database, target.object_name
            ),
            "请确认目标表仍存在，且当前账号具备该库表的元数据读取权限。",
        ));
    };

    let is_partitioned = create_options
        .as_deref()
        .is_some_and(|opts| opts.to_ascii_lowercase().contains("partitioned"));
    let comment = table_comment.filter(|c| !c.is_empty());

    // 2. Column definitions (routed by `supports_generated_columns`)
    let col_sql = if features.supports_generated_columns {
        "SELECT ORDINAL_POSITION, COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE,
                COLUMN_DEFAULT, CHARACTER_SET_NAME, COLLATION_NAME,
                COLUMN_KEY, EXTRA, GENERATION_EXPRESSION, COLUMN_COMMENT
         FROM information_schema.COLUMNS
         WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?
         ORDER BY ORDINAL_POSITION ASC"
    } else {
        "SELECT ORDINAL_POSITION, COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE,
                COLUMN_DEFAULT, CHARACTER_SET_NAME, COLLATION_NAME,
                COLUMN_KEY, EXTRA, '' AS GENERATION_EXPRESSION, COLUMN_COMMENT
         FROM information_schema.COLUMNS
         WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?
         ORDER BY ORDINAL_POSITION ASC"
    };
    let col_rows: Vec<Row> = conn
        .exec(
            col_sql,
            Params::Positional(vec![db_val.clone(), tbl_val.clone()]),
        )
        .await
        .map_err(|err| map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    let mut columns = Vec::with_capacity(col_rows.len());
    for (idx, row) in col_rows.into_iter().enumerate() {
        let ordinal: u32 = row.get::<u32, _>(0).unwrap_or((idx as u32) + 1);
        let name: String = row.get(1).unwrap_or_default();
        let data_type: String = row.get(2).unwrap_or_default();
        let is_nullable_str: String = row.get(3).unwrap_or_else(|| "YES".to_owned());
        let nullable = is_nullable_str.eq_ignore_ascii_case("YES");
        let raw_default: Option<String> = row.get(4).flatten();
        let charset: Option<String> = row.get(5).flatten();
        let collation: Option<String> = row.get(6).flatten();
        let column_key: String = row.get(7).unwrap_or_default();
        let extra_raw: String = row.get(8).unwrap_or_default();
        let gen_expr: Option<String> = row
            .get::<Option<String>, _>(9)
            .flatten()
            .filter(|s| !s.is_empty());
        let col_comment: Option<String> = row
            .get::<Option<String>, _>(10)
            .flatten()
            .filter(|s| !s.is_empty());

        let extra_lower = extra_raw.to_ascii_lowercase();
        let auto_increment = extra_lower.contains("auto_increment");
        let is_default_generated = extra_lower.contains("default_generated");
        let generation_kind = if extra_lower.contains("virtual generated") {
            Some("VIRTUAL GENERATED".to_owned())
        } else if extra_lower.contains("stored generated") {
            Some("STORED GENERATED".to_owned())
        } else {
            None
        };
        let on_update_expression = extract_mysql_on_update(&extra_raw);

        let default_value = match raw_default {
            None => {
                if nullable && generation_kind.is_none() && !auto_increment {
                    ColumnDefaultKind::Null
                } else {
                    ColumnDefaultKind::None
                }
            }
            Some(val) => {
                if is_default_generated
                    || val.eq_ignore_ascii_case("CURRENT_TIMESTAMP")
                    || val.to_ascii_uppercase().starts_with("CURRENT_TIMESTAMP(")
                {
                    ColumnDefaultKind::Expression(val)
                } else {
                    ColumnDefaultKind::Literal(val)
                }
            }
        };

        columns.push(ColumnSchemaSpec {
            ordinal: ordinal.saturating_sub(1),
            name,
            data_type,
            nullable,
            default_value,
            is_primary_key: column_key.eq_ignore_ascii_case("PRI"),
            comment: col_comment,
            dialect_meta: DialectColumnMeta::MySql {
                charset,
                collation,
                auto_increment,
                on_update_expression,
                generation_expression: gen_expr,
                generation_kind,
                extra_raw,
            },
        });
    }

    // 3. Indexes (routed by `supports_expression_indexes` and `supports_invisible_indexes`)
    let idx_sql = if features.supports_expression_indexes && features.supports_invisible_indexes {
        "SELECT INDEX_NAME, NON_UNIQUE, SEQ_IN_INDEX, COLUMN_NAME, EXPRESSION,
                COLLATION, SUB_PART, INDEX_TYPE, IS_VISIBLE, INDEX_COMMENT
         FROM information_schema.STATISTICS
         WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?
         ORDER BY (INDEX_NAME = 'PRIMARY') DESC, INDEX_NAME ASC, SEQ_IN_INDEX ASC"
    } else if features.supports_invisible_indexes {
        "SELECT INDEX_NAME, NON_UNIQUE, SEQ_IN_INDEX, COLUMN_NAME, NULL AS EXPRESSION,
                COLLATION, SUB_PART, INDEX_TYPE, IS_VISIBLE, INDEX_COMMENT
         FROM information_schema.STATISTICS
         WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?
         ORDER BY (INDEX_NAME = 'PRIMARY') DESC, INDEX_NAME ASC, SEQ_IN_INDEX ASC"
    } else {
        "SELECT INDEX_NAME, NON_UNIQUE, SEQ_IN_INDEX, COLUMN_NAME, NULL AS EXPRESSION,
                COLLATION, SUB_PART, INDEX_TYPE, 'YES' AS IS_VISIBLE, INDEX_COMMENT
         FROM information_schema.STATISTICS
         WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?
         ORDER BY (INDEX_NAME = 'PRIMARY') DESC, INDEX_NAME ASC, SEQ_IN_INDEX ASC"
    };
    let idx_rows: Vec<Row> = conn
        .exec(
            idx_sql,
            Params::Positional(vec![db_val.clone(), tbl_val.clone()]),
        )
        .await
        .map_err(|err| map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    let mut index_order: Vec<String> = Vec::new();
    let mut index_map: BTreeMap<String, IndexSchemaSpec> = BTreeMap::new();
    let mut uncovered_items: Vec<UncoveredSchemaItem> = Vec::new();
    if !features.supports_expression_indexes || !features.supports_invisible_indexes {
        uncovered_items.push(UncoveredSchemaItem {
            category: "index_catalog_limited".to_owned(),
            name: "STATISTICS".to_owned(),
            reason: "当前 MySQL 版本目录未提供 EXPRESSION / IS_VISIBLE 列，表达式索引与隐藏索引属性未纳入快照。".to_owned(),
        });
    }
    let mut seen_expr_indexes: HashSet<String> = HashSet::new();

    for row in idx_rows {
        let index_name: String = row.get(0).unwrap_or_default();
        let non_unique: i64 = row.get(1).unwrap_or(1);
        let seq_in_index: u32 = row.get(2).unwrap_or(1);
        let column_name: Option<String> = row.get(3).flatten();
        let expression: Option<String> = row
            .get::<Option<String>, _>(4)
            .flatten()
            .filter(|s| !s.is_empty());
        let collation: Option<String> = row.get(5).flatten();
        let sub_part: Option<u32> = row.get(6).flatten();
        let index_type: String = row.get(7).unwrap_or_else(|| "BTREE".to_owned());
        let is_visible_str: String = row.get(8).unwrap_or_else(|| "YES".to_owned());
        let index_comment: Option<String> = row
            .get::<Option<String>, _>(9)
            .flatten()
            .filter(|s| !s.is_empty());

        let direction = if collation.as_deref() == Some("D") {
            IndexSortDirection::Desc
        } else {
            IndexSortDirection::Asc
        };

        if expression.is_some() && seen_expr_indexes.insert(index_name.clone()) {
            uncovered_items.push(UncoveredSchemaItem {
                category: "expression_index".to_owned(),
                name: index_name.clone(),
                reason: "表达式索引在 1.0 仅支持只读展示与 PlanOnly 预览。".to_owned(),
            });
        }

        let entry = index_map.entry(index_name.clone()).or_insert_with(|| {
            index_order.push(index_name.clone());
            let kind = if index_name.eq_ignore_ascii_case("PRIMARY") {
                IndexKind::Primary
            } else if index_type.eq_ignore_ascii_case("FULLTEXT") {
                IndexKind::Fulltext
            } else if index_type.eq_ignore_ascii_case("SPATIAL") {
                IndexKind::Spatial
            } else if non_unique == 0 {
                IndexKind::Unique
            } else {
                IndexKind::Regular
            };
            IndexSchemaSpec {
                name: index_name,
                kind,
                method: index_type,
                key_parts: Vec::new(),
                include_columns: Vec::new(),
                comment: index_comment,
                dialect_meta: DialectIndexMeta::MySql {
                    is_visible: is_visible_str.eq_ignore_ascii_case("YES"),
                },
            }
        });

        entry.key_parts.push(IndexKeyPart {
            ordinal: seq_in_index.saturating_sub(1),
            column_name,
            expression,
            direction,
            prefix_length: sub_part,
            nulls_order: None,
        });
    }

    let indexes: Vec<IndexSchemaSpec> = index_order
        .into_iter()
        .filter_map(|name| index_map.remove(&name))
        .collect();

    // 4. Foreign keys
    let fk_rows: Vec<Row> = conn
        .exec(
            "SELECT k.CONSTRAINT_NAME, k.COLUMN_NAME, k.REFERENCED_TABLE_SCHEMA,
                    k.REFERENCED_TABLE_NAME, k.REFERENCED_COLUMN_NAME,
                    r.UPDATE_RULE, r.DELETE_RULE
             FROM information_schema.KEY_COLUMN_USAGE k
             JOIN information_schema.REFERENTIAL_CONSTRAINTS r
               ON r.CONSTRAINT_SCHEMA = k.CONSTRAINT_SCHEMA
              AND r.CONSTRAINT_NAME = k.CONSTRAINT_NAME
              AND r.TABLE_NAME = k.TABLE_NAME
             WHERE k.TABLE_SCHEMA = ? AND k.TABLE_NAME = ?
               AND k.REFERENCED_TABLE_NAME IS NOT NULL
             ORDER BY k.CONSTRAINT_NAME ASC, k.ORDINAL_POSITION ASC",
            Params::Positional(vec![db_val.clone(), tbl_val.clone()]),
        )
        .await
        .unwrap_or_default();

    let mut fk_map: BTreeMap<String, ForeignKeySpec> = BTreeMap::new();
    for row in fk_rows {
        let name: String = row.get(0).unwrap_or_default();
        let col: String = row.get(1).unwrap_or_default();
        let ref_schema: Option<String> = row.get(2).flatten();
        let ref_table: String = row.get(3).unwrap_or_default();
        let ref_col: String = row.get(4).unwrap_or_default();
        let on_update: String = row.get(5).unwrap_or_else(|| "NO ACTION".to_owned());
        let on_delete: String = row.get(6).unwrap_or_else(|| "NO ACTION".to_owned());
        let entry = fk_map
            .entry(name.clone())
            .or_insert_with(|| ForeignKeySpec {
                name,
                columns: Vec::new(),
                referenced_schema: ref_schema,
                referenced_table: ref_table,
                referenced_columns: Vec::new(),
                on_update,
                on_delete,
            });
        entry.columns.push(col);
        entry.referenced_columns.push(ref_col);
    }
    let foreign_keys: Vec<ForeignKeySpec> = fk_map.into_values().collect();
    for fk in &foreign_keys {
        uncovered_items.push(UncoveredSchemaItem {
            category: "foreign_key".to_owned(),
            name: fk.name.clone(),
            reason: "外键约束在 1.0 仅只读展示。".to_owned(),
        });
    }

    // 5. Check constraints (routed by `supports_check_constraints_catalog`, MySQL >= 8.0.16)
    let check_constraints: Vec<CheckConstraintSpec> = if features.supports_check_constraints_catalog
    {
        let chk_rows: Vec<(String, String)> = conn
            .exec(
                "SELECT tc.CONSTRAINT_NAME, cc.CHECK_CLAUSE
                 FROM information_schema.TABLE_CONSTRAINTS tc
                 JOIN information_schema.CHECK_CONSTRAINTS cc
                   ON cc.CONSTRAINT_SCHEMA = tc.CONSTRAINT_SCHEMA
                  AND cc.CONSTRAINT_NAME = tc.CONSTRAINT_NAME
                 WHERE tc.TABLE_SCHEMA = ? AND tc.TABLE_NAME = ?
                   AND tc.CONSTRAINT_TYPE = 'CHECK'
                 ORDER BY tc.CONSTRAINT_NAME ASC",
                Params::Positional(vec![db_val.clone(), tbl_val.clone()]),
            )
            .await
            .unwrap_or_default();
        chk_rows
            .into_iter()
            .filter(|(_, expression)| {
                !(is_mariadb && crate::adapter::is_mariadb_implicit_json_check(expression))
            })
            .map(|(name, expression)| CheckConstraintSpec { name, expression })
            .collect()
    } else {
        uncovered_items.push(UncoveredSchemaItem {
            category: "check_constraint_catalog_unavailable".to_owned(),
            name: "CHECK_CONSTRAINTS".to_owned(),
            reason: "当前服务端版本未提供 information_schema.CHECK_CONSTRAINTS 元数据视图，CHECK 约束未纳入快照。".to_owned(),
        });
        Vec::new()
    };

    // 6. Triggers
    let trig_rows: Vec<(String, String, String)> = conn
        .exec(
            "SELECT TRIGGER_NAME, ACTION_TIMING, EVENT_MANIPULATION
             FROM information_schema.TRIGGERS
             WHERE EVENT_OBJECT_SCHEMA = ? AND EVENT_OBJECT_TABLE = ?
             ORDER BY TRIGGER_NAME ASC",
            Params::Positional(vec![db_val, tbl_val]),
        )
        .await
        .unwrap_or_default();
    let triggers: Vec<TriggerSummary> = trig_rows
        .into_iter()
        .map(|(name, timing, event)| TriggerSummary {
            name,
            timing,
            event,
        })
        .collect();
    for t in &triggers {
        uncovered_items.push(UncoveredSchemaItem {
            category: "trigger".to_owned(),
            name: t.name.clone(),
            reason: "触发器在 1.0 仅只读展示。".to_owned(),
        });
    }

    if is_partitioned {
        uncovered_items.push(UncoveredSchemaItem {
            category: "partition".to_owned(),
            name: target.object_name.clone(),
            reason: "分区定义在 1.0 仅通过原始 DDL 展示。".to_owned(),
        });
    }

    // 7. Authoritative raw DDL via SHOW CREATE TABLE
    let show_sql = format!(
        "SHOW CREATE TABLE {}.{}",
        quote_mysql_ident(&target.database),
        quote_mysql_ident(&target.object_name)
    );
    let raw_ddl = match conn.query_first::<Row, _>(show_sql).await {
        Ok(Some(row)) => row.get::<String, _>(1).unwrap_or_default(),
        _ => String::new(),
    };

    if is_mariadb {
        uncovered_items.extend(crate::adapter::detect_mariadb_uncovered_objects(
            &raw_ddl,
            &target.object_name,
            None,
        ));
    }

    let table_meta = DialectTableMeta::MySql {
        engine,
        charset: table_charset,
        collation: table_collation,
        row_format,
        auto_increment,
        is_partitioned,
    };

    let schema_digest = compute_schema_snapshot_digest(
        target,
        &columns,
        &indexes,
        &foreign_keys,
        &check_constraints,
        comment.as_deref(),
        &table_meta,
    );
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    Ok(TableSchemaSnapshot {
        identity: target.clone(),
        engine_kind,
        server_version: version,
        snapshot_revision: now_secs,
        schema_digest,
        captured_at: format_unix_rfc3339(now_secs),
        comment,
        columns,
        indexes,
        foreign_keys,
        check_constraints,
        triggers,
        table_meta,
        raw_ddl,
        uncovered_items,
    })
}

pub(crate) async fn capture_database_schema_snapshot(
    conn: &mut Conn,
    endpoint: &CompareEndpointIdentity,
    display: &CompareEndpointDisplay,
    scope: &SnapshotScopeKind,
    cached_version: &str,
    features: &EngineFeatureFlags,
) -> Result<DatabaseSchemaSnapshot, EngineError> {
    validate_sql_identifier(&endpoint.database, "database")?;
    let single_table_filter = match scope {
        SnapshotScopeKind::WholeDatabase => None,
        SnapshotScopeKind::SingleSchema { .. } => {
            return Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                "MySQL 不支持 PostgreSQL 风格的 SingleSchema 比较范围。",
                "请使用整库（WholeDatabase）或单表（SingleTable）比较范围。",
            ));
        }
        SnapshotScopeKind::SingleTable { table_name, .. } => {
            validate_sql_identifier(table_name, "table")?;
            Some(table_name.as_str())
        }
    };

    // Reuse handshake-cached server version (falls back to SELECT VERSION() only if empty).
    let version: String = if cached_version.trim().is_empty() {
        conn.query_first("SELECT VERSION()")
            .await
            .map_err(|err| map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None))?
            .unwrap_or_else(|| endpoint.server_version.clone())
    } else {
        cached_version.to_owned()
    };

    let db_val = Value::Bytes(endpoint.database.as_bytes().to_vec());

    // Query 2: verify target database visibility (never fake missing/denied DB as empty table set)
    let db_visible: Option<String> = conn
        .exec_first(
            "SELECT SCHEMA_NAME FROM information_schema.SCHEMATA WHERE SCHEMA_NAME = ? LIMIT 1",
            Params::Positional(vec![db_val.clone()]),
        )
        .await
        .map_err(|err| map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    if db_visible.is_none() {
        return Err(EngineError::new(
            ErrorCategory::Permission,
            ExecutionPhase::Execute,
            KnownEffect::None,
            false,
            format!(
                "无法读取 MySQL 目标库 `{}` 的结构元数据（库不存在或当前账号无权限）。",
                endpoint.database
            ),
            "请确认目标数据库存在且当前账号具备元数据读取权限；引擎不会将无权限库视为空库。",
        ));
    }

    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let captured_at = format_unix_rfc3339(now_secs);

    let mut effective_endpoint = endpoint.clone();
    effective_endpoint.engine_kind = EngineKind::MySql;
    effective_endpoint.server_version = version.clone();
    effective_endpoint.schema = None;

    // Query 3: batch TABLES (+ views for uncovered_items)
    let mut db_uncovered: Vec<UncoveredSchemaItem> = Vec::new();
    let mut permission_gaps: Vec<SchemaPermissionGap> = Vec::new();

    #[derive(Debug)]
    struct RawTableMeta {
        engine: Option<String>,
        charset: Option<String>,
        collation: Option<String>,
        row_format: Option<String>,
        comment: Option<String>,
        auto_increment: Option<u64>,
        is_partitioned: bool,
    }

    let mut table_metas: BTreeMap<String, RawTableMeta> = BTreeMap::new();
    let table_rows: Vec<Row> = if let Some(tbl_name) = single_table_filter {
        conn.exec(
            "SELECT t.TABLE_NAME, t.TABLE_TYPE, t.ENGINE, c.CHARACTER_SET_NAME, t.TABLE_COLLATION,
                    t.ROW_FORMAT, t.TABLE_COMMENT, t.CREATE_OPTIONS, t.AUTO_INCREMENT
             FROM information_schema.TABLES t
             LEFT JOIN information_schema.COLLATION_CHARACTER_SET_APPLICABILITY c
               ON c.COLLATION_NAME = t.TABLE_COLLATION
             WHERE t.TABLE_SCHEMA = ? AND t.TABLE_NAME = ?
             ORDER BY t.TABLE_NAME ASC",
            Params::Positional(vec![
                db_val.clone(),
                Value::Bytes(tbl_name.as_bytes().to_vec()),
            ]),
        )
        .await
        .map_err(|err| map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None))?
    } else {
        conn.exec(
            "SELECT t.TABLE_NAME, t.TABLE_TYPE, t.ENGINE, c.CHARACTER_SET_NAME, t.TABLE_COLLATION,
                    t.ROW_FORMAT, t.TABLE_COMMENT, t.CREATE_OPTIONS, t.AUTO_INCREMENT
             FROM information_schema.TABLES t
             LEFT JOIN information_schema.COLLATION_CHARACTER_SET_APPLICABILITY c
               ON c.COLLATION_NAME = t.TABLE_COLLATION
             WHERE t.TABLE_SCHEMA = ?
             ORDER BY t.TABLE_NAME ASC",
            Params::Positional(vec![db_val.clone()]),
        )
        .await
        .map_err(|err| map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None))?
    };

    for row in table_rows {
        let name: String = row.get(0).unwrap_or_default();
        let table_type: String = row.get(1).unwrap_or_default();
        if table_type.eq_ignore_ascii_case("VIEW") {
            db_uncovered.push(UncoveredSchemaItem {
                category: "view".to_owned(),
                name,
                reason: "视图（VIEW）在 1.0 不参与跨环境自动迁移比较。".to_owned(),
            });
            continue;
        }
        if !table_type.eq_ignore_ascii_case("BASE TABLE") {
            continue;
        }
        let engine: Option<String> = row.get(2).flatten();
        let charset: Option<String> = row.get(3).flatten();
        let collation: Option<String> = row.get(4).flatten();
        let row_format: Option<String> = row.get(5).flatten();
        let comment: Option<String> = row
            .get::<Option<String>, _>(6)
            .flatten()
            .filter(|s| !s.is_empty());
        let create_options: Option<String> = row.get(7).flatten();
        let auto_increment: Option<u64> = row.get(8).flatten();
        let is_partitioned = create_options
            .as_deref()
            .is_some_and(|opts| opts.to_ascii_lowercase().contains("partitioned"));

        table_metas.insert(
            name,
            RawTableMeta {
                engine,
                charset,
                collation,
                row_format,
                comment,
                auto_increment,
                is_partitioned,
            },
        );
    }

    // If database is visible/accessible and SingleTable target is absent (or DB has 0 base tables),
    // return a valid snapshot with empty `tables` so comparison naturally emits `CreateTable`.
    if table_metas.is_empty() {
        let schema_digest = compute_database_schema_digest(
            &effective_endpoint,
            &[],
            &db_uncovered,
            &permission_gaps,
        );
        return Ok(DatabaseSchemaSnapshot {
            schema_v: DATABASE_SCHEMA_SNAPSHOT_V1,
            snapshot_id: tableray_domain::new_snapshot_id(),
            endpoint: effective_endpoint,
            display: display.clone(),
            scope: scope.clone(),
            snapshot_revision: now_secs,
            schema_digest,
            captured_at,
            tables: Vec::new(),
            uncovered_items: db_uncovered,
            permission_gaps,
        });
    }

    let filter_params = || -> Vec<Value> {
        if let Some(tbl_name) = single_table_filter {
            vec![db_val.clone(), Value::Bytes(tbl_name.as_bytes().to_vec())]
        } else {
            vec![db_val.clone()]
        }
    };

    // Query 4: batch COLUMNS (routed by `supports_generated_columns`)
    let col_sql = match (
        single_table_filter.is_some(),
        features.supports_generated_columns,
    ) {
        (true, true) => {
            "SELECT TABLE_NAME, ORDINAL_POSITION, COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE,
                    COLUMN_DEFAULT, CHARACTER_SET_NAME, COLLATION_NAME,
                    COLUMN_KEY, EXTRA, GENERATION_EXPRESSION, COLUMN_COMMENT
             FROM information_schema.COLUMNS
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?
             ORDER BY TABLE_NAME ASC, ORDINAL_POSITION ASC"
        }
        (false, true) => {
            "SELECT TABLE_NAME, ORDINAL_POSITION, COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE,
                    COLUMN_DEFAULT, CHARACTER_SET_NAME, COLLATION_NAME,
                    COLUMN_KEY, EXTRA, GENERATION_EXPRESSION, COLUMN_COMMENT
             FROM information_schema.COLUMNS
             WHERE TABLE_SCHEMA = ?
             ORDER BY TABLE_NAME ASC, ORDINAL_POSITION ASC"
        }
        (true, false) => {
            "SELECT TABLE_NAME, ORDINAL_POSITION, COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE,
                    COLUMN_DEFAULT, CHARACTER_SET_NAME, COLLATION_NAME,
                    COLUMN_KEY, EXTRA, '' AS GENERATION_EXPRESSION, COLUMN_COMMENT
             FROM information_schema.COLUMNS
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?
             ORDER BY TABLE_NAME ASC, ORDINAL_POSITION ASC"
        }
        (false, false) => {
            "SELECT TABLE_NAME, ORDINAL_POSITION, COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE,
                    COLUMN_DEFAULT, CHARACTER_SET_NAME, COLLATION_NAME,
                    COLUMN_KEY, EXTRA, '' AS GENERATION_EXPRESSION, COLUMN_COMMENT
             FROM information_schema.COLUMNS
             WHERE TABLE_SCHEMA = ?
             ORDER BY TABLE_NAME ASC, ORDINAL_POSITION ASC"
        }
    };
    let col_rows: Vec<Row> = conn
        .exec(col_sql, Params::Positional(filter_params()))
        .await
        .map_err(|err| map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    let mut cols_by_table: BTreeMap<String, Vec<ColumnSchemaSpec>> = BTreeMap::new();
    for row in col_rows {
        let tbl_name: String = row.get(0).unwrap_or_default();
        if !table_metas.contains_key(&tbl_name) {
            continue;
        }
        let ordinal: u32 = row.get::<u32, _>(1).unwrap_or(1);
        let name: String = row.get(2).unwrap_or_default();
        let data_type: String = row.get(3).unwrap_or_default();
        let is_nullable_str: String = row.get(4).unwrap_or_else(|| "YES".to_owned());
        let nullable = is_nullable_str.eq_ignore_ascii_case("YES");
        let raw_default: Option<String> = row.get(5).flatten();
        let charset: Option<String> = row.get(6).flatten();
        let collation: Option<String> = row.get(7).flatten();
        let column_key: String = row.get(8).unwrap_or_default();
        let extra_raw: String = row.get(9).unwrap_or_default();
        let gen_expr: Option<String> = row
            .get::<Option<String>, _>(10)
            .flatten()
            .filter(|s| !s.is_empty());
        let col_comment: Option<String> = row
            .get::<Option<String>, _>(11)
            .flatten()
            .filter(|s| !s.is_empty());

        let extra_lower = extra_raw.to_ascii_lowercase();
        let auto_increment = extra_lower.contains("auto_increment");
        let is_default_generated = extra_lower.contains("default_generated");
        let generation_kind = if extra_lower.contains("virtual generated") {
            Some("VIRTUAL GENERATED".to_owned())
        } else if extra_lower.contains("stored generated") {
            Some("STORED GENERATED".to_owned())
        } else {
            None
        };
        let on_update_expression = extract_mysql_on_update(&extra_raw);

        let default_value = match raw_default {
            None => {
                if nullable && generation_kind.is_none() && !auto_increment {
                    ColumnDefaultKind::Null
                } else {
                    ColumnDefaultKind::None
                }
            }
            Some(val) => {
                if is_default_generated
                    || val.eq_ignore_ascii_case("CURRENT_TIMESTAMP")
                    || val.to_ascii_uppercase().starts_with("CURRENT_TIMESTAMP(")
                {
                    ColumnDefaultKind::Expression(val)
                } else {
                    ColumnDefaultKind::Literal(val)
                }
            }
        };

        cols_by_table
            .entry(tbl_name)
            .or_default()
            .push(ColumnSchemaSpec {
                ordinal: ordinal.saturating_sub(1),
                name,
                data_type,
                nullable,
                default_value,
                is_primary_key: column_key.eq_ignore_ascii_case("PRI"),
                comment: col_comment,
                dialect_meta: DialectColumnMeta::MySql {
                    charset,
                    collation,
                    auto_increment,
                    on_update_expression,
                    generation_expression: gen_expr,
                    generation_kind,
                    extra_raw,
                },
            });
    }

    // Query 5: batch STATISTICS (routed by `supports_expression_indexes` and `supports_invisible_indexes`)
    let idx_select = if features.supports_expression_indexes && features.supports_invisible_indexes
    {
        "SELECT TABLE_NAME, INDEX_NAME, NON_UNIQUE, SEQ_IN_INDEX, COLUMN_NAME, EXPRESSION,
                COLLATION, SUB_PART, INDEX_TYPE, IS_VISIBLE, INDEX_COMMENT
         FROM information_schema.STATISTICS"
    } else if features.supports_invisible_indexes {
        "SELECT TABLE_NAME, INDEX_NAME, NON_UNIQUE, SEQ_IN_INDEX, COLUMN_NAME, NULL AS EXPRESSION,
                COLLATION, SUB_PART, INDEX_TYPE, IS_VISIBLE, INDEX_COMMENT
         FROM information_schema.STATISTICS"
    } else {
        db_uncovered.push(UncoveredSchemaItem {
            category: "index_catalog_limited".to_owned(),
            name: "STATISTICS".to_owned(),
            reason: "当前 MySQL 版本目录未提供 EXPRESSION / IS_VISIBLE 列，表达式索引与隐藏索引属性未纳入快照。".to_owned(),
        });
        "SELECT TABLE_NAME, INDEX_NAME, NON_UNIQUE, SEQ_IN_INDEX, COLUMN_NAME, NULL AS EXPRESSION,
                COLLATION, SUB_PART, INDEX_TYPE, 'YES' AS IS_VISIBLE, INDEX_COMMENT
         FROM information_schema.STATISTICS"
    };
    let idx_sql = if single_table_filter.is_some() {
        format!(
            "{idx_select}
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?
             ORDER BY TABLE_NAME ASC, (INDEX_NAME = 'PRIMARY') DESC, INDEX_NAME ASC, SEQ_IN_INDEX ASC"
        )
    } else {
        format!(
            "{idx_select}
             WHERE TABLE_SCHEMA = ?
             ORDER BY TABLE_NAME ASC, (INDEX_NAME = 'PRIMARY') DESC, INDEX_NAME ASC, SEQ_IN_INDEX ASC"
        )
    };
    let idx_rows: Vec<Row> = conn
        .exec(idx_sql, Params::Positional(filter_params()))
        .await
        .map_err(|err| map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    let mut idx_by_table: BTreeMap<String, BTreeMap<String, IndexSchemaSpec>> = BTreeMap::new();
    let mut expr_idx_uncovered: BTreeMap<String, Vec<UncoveredSchemaItem>> = BTreeMap::new();
    let mut seen_expr: HashSet<(String, String)> = HashSet::new();

    for row in idx_rows {
        let tbl_name: String = row.get(0).unwrap_or_default();
        if !table_metas.contains_key(&tbl_name) {
            continue;
        }
        let index_name: String = row.get(1).unwrap_or_default();
        let non_unique: i64 = row.get(2).unwrap_or(1);
        let seq_in_index: u32 = row.get(3).unwrap_or(1);
        let column_name: Option<String> = row.get(4).flatten();
        let expression: Option<String> = row
            .get::<Option<String>, _>(5)
            .flatten()
            .filter(|s| !s.is_empty());
        let collation: Option<String> = row.get(6).flatten();
        let sub_part: Option<u32> = row.get(7).flatten();
        let index_type: String = row.get(8).unwrap_or_else(|| "BTREE".to_owned());
        let is_visible_str: String = row.get(9).unwrap_or_else(|| "YES".to_owned());
        let index_comment: Option<String> = row
            .get::<Option<String>, _>(10)
            .flatten()
            .filter(|s| !s.is_empty());

        let direction = if collation.as_deref() == Some("D") {
            IndexSortDirection::Desc
        } else {
            IndexSortDirection::Asc
        };

        if expression.is_some() && seen_expr.insert((tbl_name.clone(), index_name.clone())) {
            expr_idx_uncovered
                .entry(tbl_name.clone())
                .or_default()
                .push(UncoveredSchemaItem {
                    category: "expression_index".to_owned(),
                    name: index_name.clone(),
                    reason: "表达式索引在 1.0 仅只读展示，不纳入自动迁移 DDL。".to_owned(),
                });
        }

        let entry = idx_by_table
            .entry(tbl_name)
            .or_default()
            .entry(index_name.clone())
            .or_insert_with(|| {
                let kind = if index_name.eq_ignore_ascii_case("PRIMARY") {
                    IndexKind::Primary
                } else if index_type.eq_ignore_ascii_case("FULLTEXT") {
                    IndexKind::Fulltext
                } else if index_type.eq_ignore_ascii_case("SPATIAL") {
                    IndexKind::Spatial
                } else if non_unique == 0 {
                    IndexKind::Unique
                } else {
                    IndexKind::Regular
                };
                IndexSchemaSpec {
                    name: index_name,
                    kind,
                    method: index_type,
                    key_parts: Vec::new(),
                    include_columns: Vec::new(),
                    comment: index_comment,
                    dialect_meta: DialectIndexMeta::MySql {
                        is_visible: is_visible_str.eq_ignore_ascii_case("YES"),
                    },
                }
            });

        entry.key_parts.push(IndexKeyPart {
            ordinal: seq_in_index.saturating_sub(1),
            column_name,
            expression,
            direction,
            prefix_length: sub_part,
            nulls_order: None,
        });
    }

    // Query 6: batch Foreign Keys
    let fk_sql = if single_table_filter.is_some() {
        "SELECT k.TABLE_NAME, k.CONSTRAINT_NAME, k.COLUMN_NAME, k.REFERENCED_TABLE_SCHEMA,
                k.REFERENCED_TABLE_NAME, k.REFERENCED_COLUMN_NAME,
                r.UPDATE_RULE, r.DELETE_RULE
         FROM information_schema.KEY_COLUMN_USAGE k
         JOIN information_schema.REFERENTIAL_CONSTRAINTS r
           ON r.CONSTRAINT_SCHEMA = k.CONSTRAINT_SCHEMA
          AND r.CONSTRAINT_NAME = k.CONSTRAINT_NAME
          AND r.TABLE_NAME = k.TABLE_NAME
         WHERE k.TABLE_SCHEMA = ? AND k.TABLE_NAME = ?
           AND k.REFERENCED_TABLE_NAME IS NOT NULL
         ORDER BY k.TABLE_NAME ASC, k.CONSTRAINT_NAME ASC, k.ORDINAL_POSITION ASC"
    } else {
        "SELECT k.TABLE_NAME, k.CONSTRAINT_NAME, k.COLUMN_NAME, k.REFERENCED_TABLE_SCHEMA,
                k.REFERENCED_TABLE_NAME, k.REFERENCED_COLUMN_NAME,
                r.UPDATE_RULE, r.DELETE_RULE
         FROM information_schema.KEY_COLUMN_USAGE k
         JOIN information_schema.REFERENTIAL_CONSTRAINTS r
           ON r.CONSTRAINT_SCHEMA = k.CONSTRAINT_SCHEMA
          AND r.CONSTRAINT_NAME = k.CONSTRAINT_NAME
          AND r.TABLE_NAME = k.TABLE_NAME
         WHERE k.TABLE_SCHEMA = ?
           AND k.REFERENCED_TABLE_NAME IS NOT NULL
         ORDER BY k.TABLE_NAME ASC, k.CONSTRAINT_NAME ASC, k.ORDINAL_POSITION ASC"
    };
    let mut fks_by_table: BTreeMap<String, BTreeMap<String, ForeignKeySpec>> = BTreeMap::new();
    match conn
        .exec::<Row, _, _>(fk_sql, Params::Positional(filter_params()))
        .await
    {
        Ok(rows) => {
            for row in rows {
                let tbl_name: String = row.get(0).unwrap_or_default();
                if !table_metas.contains_key(&tbl_name) {
                    continue;
                }
                let name: String = row.get(1).unwrap_or_default();
                let col: String = row.get(2).unwrap_or_default();
                let ref_schema: Option<String> = row.get(3).flatten();
                let ref_table: String = row.get(4).unwrap_or_default();
                let ref_col: String = row.get(5).unwrap_or_default();
                let on_update: String = row.get(6).unwrap_or_else(|| "NO ACTION".to_owned());
                let on_delete: String = row.get(7).unwrap_or_else(|| "NO ACTION".to_owned());
                let entry = fks_by_table
                    .entry(tbl_name)
                    .or_default()
                    .entry(name.clone())
                    .or_insert_with(|| ForeignKeySpec {
                        name,
                        columns: Vec::new(),
                        referenced_schema: ref_schema,
                        referenced_table: ref_table,
                        referenced_columns: Vec::new(),
                        on_update,
                        on_delete,
                    });
                entry.columns.push(col);
                entry.referenced_columns.push(ref_col);
            }
        }
        Err(err) => {
            record_mysql_catalog_gap(
                &err,
                "information_schema.REFERENTIAL_CONSTRAINTS",
                &mut permission_gaps,
                &mut db_uncovered,
            )?;
        }
    }

    // Query 7: batch CHECK constraints (routed by `supports_check_constraints_catalog`, MySQL >= 8.0.16)
    let mut chks_by_table: BTreeMap<String, Vec<CheckConstraintSpec>> = BTreeMap::new();
    if features.supports_check_constraints_catalog {
        let chk_sql = if single_table_filter.is_some() {
            "SELECT tc.TABLE_NAME, tc.CONSTRAINT_NAME, cc.CHECK_CLAUSE
             FROM information_schema.TABLE_CONSTRAINTS tc
             JOIN information_schema.CHECK_CONSTRAINTS cc
               ON cc.CONSTRAINT_SCHEMA = tc.CONSTRAINT_SCHEMA
              AND cc.CONSTRAINT_NAME = tc.CONSTRAINT_NAME
             WHERE tc.TABLE_SCHEMA = ? AND tc.TABLE_NAME = ?
               AND tc.CONSTRAINT_TYPE = 'CHECK'
             ORDER BY tc.TABLE_NAME ASC, tc.CONSTRAINT_NAME ASC"
        } else {
            "SELECT tc.TABLE_NAME, tc.CONSTRAINT_NAME, cc.CHECK_CLAUSE
             FROM information_schema.TABLE_CONSTRAINTS tc
             JOIN information_schema.CHECK_CONSTRAINTS cc
               ON cc.CONSTRAINT_SCHEMA = tc.CONSTRAINT_SCHEMA
              AND cc.CONSTRAINT_NAME = tc.CONSTRAINT_NAME
             WHERE tc.TABLE_SCHEMA = ?
               AND tc.CONSTRAINT_TYPE = 'CHECK'
             ORDER BY tc.TABLE_NAME ASC, tc.CONSTRAINT_NAME ASC"
        };
        match conn
            .exec::<(String, String, String), _, _>(chk_sql, Params::Positional(filter_params()))
            .await
        {
            Ok(rows) => {
                for (tbl_name, name, expression) in rows {
                    if table_metas.contains_key(&tbl_name) {
                        chks_by_table
                            .entry(tbl_name)
                            .or_default()
                            .push(CheckConstraintSpec { name, expression });
                    }
                }
            }
            Err(err) => {
                record_mysql_catalog_gap(
                    &err,
                    "information_schema.CHECK_CONSTRAINTS",
                    &mut permission_gaps,
                    &mut db_uncovered,
                )?;
            }
        }
    } else {
        db_uncovered.push(UncoveredSchemaItem {
            category: "check_constraint_catalog_unavailable".to_owned(),
            name: "CHECK_CONSTRAINTS".to_owned(),
            reason: "当前服务端版本未提供 information_schema.CHECK_CONSTRAINTS 元数据视图，CHECK 约束未纳入快照。".to_owned(),
        });
    }

    // Query 8 (7th catalog query excluding VERSION): batch TRIGGERS
    let trig_sql = if single_table_filter.is_some() {
        "SELECT EVENT_OBJECT_TABLE, TRIGGER_NAME, ACTION_TIMING, EVENT_MANIPULATION
         FROM information_schema.TRIGGERS
         WHERE EVENT_OBJECT_SCHEMA = ? AND EVENT_OBJECT_TABLE = ?
         ORDER BY EVENT_OBJECT_TABLE ASC, TRIGGER_NAME ASC"
    } else {
        "SELECT EVENT_OBJECT_TABLE, TRIGGER_NAME, ACTION_TIMING, EVENT_MANIPULATION
         FROM information_schema.TRIGGERS
         WHERE EVENT_OBJECT_SCHEMA = ?
         ORDER BY EVENT_OBJECT_TABLE ASC, TRIGGER_NAME ASC"
    };
    let mut trigs_by_table: BTreeMap<String, Vec<TriggerSummary>> = BTreeMap::new();
    match conn
        .exec::<(String, String, String, String), _, _>(
            trig_sql,
            Params::Positional(filter_params()),
        )
        .await
    {
        Ok(rows) => {
            for (tbl_name, name, timing, event) in rows {
                if table_metas.contains_key(&tbl_name) {
                    trigs_by_table
                        .entry(tbl_name)
                        .or_default()
                        .push(TriggerSummary {
                            name,
                            timing,
                            event,
                        });
                }
            }
        }
        Err(err) => {
            record_mysql_catalog_gap(
                &err,
                "information_schema.TRIGGERS",
                &mut permission_gaps,
                &mut db_uncovered,
            )?;
        }
    }

    // Assemble TableSchemaSnapshot vector in deterministic BTreeMap table-name ascending order.
    let mut tables = Vec::with_capacity(table_metas.len());
    for (tbl_name, meta) in table_metas {
        let identity = ObjectIdentity {
            connection_id: effective_endpoint.connection_id.clone(),
            config_revision: effective_endpoint.config_revision,
            account_context: effective_endpoint.account_context.clone(),
            database: effective_endpoint.database.clone(),
            schema: None,
            object_type: ObjectType::Table,
            object_name: tbl_name.clone(),
        };

        let columns = cols_by_table.remove(&tbl_name).unwrap_or_default();
        let mut indexes: Vec<IndexSchemaSpec> = idx_by_table
            .remove(&tbl_name)
            .map(|m| m.into_values().collect())
            .unwrap_or_default();
        indexes.sort_by(|a, b| {
            let a_pk = a.kind == IndexKind::Primary;
            let b_pk = b.kind == IndexKind::Primary;
            b_pk.cmp(&a_pk).then_with(|| a.name.cmp(&b.name))
        });

        let foreign_keys: Vec<ForeignKeySpec> = fks_by_table
            .remove(&tbl_name)
            .map(|m| m.into_values().collect())
            .unwrap_or_default();
        let check_constraints = chks_by_table.remove(&tbl_name).unwrap_or_default();
        let triggers = trigs_by_table.remove(&tbl_name).unwrap_or_default();

        let mut uncovered_items = expr_idx_uncovered.remove(&tbl_name).unwrap_or_default();
        for fk in &foreign_keys {
            uncovered_items.push(UncoveredSchemaItem {
                category: "foreign_key".to_owned(),
                name: fk.name.clone(),
                reason: "外键约束在 1.0 仅只读展示，不纳入自动迁移 DDL。".to_owned(),
            });
        }
        for t in &triggers {
            uncovered_items.push(UncoveredSchemaItem {
                category: "trigger".to_owned(),
                name: t.name.clone(),
                reason: "触发器在 1.0 仅只读展示，不纳入自动迁移 DDL。".to_owned(),
            });
        }
        if meta.is_partitioned {
            uncovered_items.push(UncoveredSchemaItem {
                category: "partition".to_owned(),
                name: tbl_name.clone(),
                reason: "分区表在 1.0 不自动生成跨环境迁移 DDL。".to_owned(),
            });
        }

        let table_meta = DialectTableMeta::MySql {
            engine: meta.engine,
            charset: meta.charset,
            collation: meta.collation,
            row_format: meta.row_format,
            auto_increment: meta.auto_increment,
            is_partitioned: meta.is_partitioned,
        };
        let schema_digest = compute_schema_snapshot_digest(
            &identity,
            &columns,
            &indexes,
            &foreign_keys,
            &check_constraints,
            meta.comment.as_deref(),
            &table_meta,
        );

        tables.push(TableSchemaSnapshot {
            identity,
            engine_kind: EngineKind::MySql,
            server_version: version.clone(),
            snapshot_revision: now_secs,
            schema_digest,
            captured_at: captured_at.clone(),
            comment: meta.comment,
            columns,
            indexes,
            foreign_keys,
            check_constraints,
            triggers,
            table_meta,
            // Batch capture avoids N+1 SHOW CREATE TABLE round-trips; skeleton DDL is deterministic.
            raw_ddl: String::new(),
            uncovered_items,
        });
    }

    let schema_digest = compute_database_schema_digest(
        &effective_endpoint,
        &tables,
        &db_uncovered,
        &permission_gaps,
    );

    Ok(DatabaseSchemaSnapshot {
        schema_v: DATABASE_SCHEMA_SNAPSHOT_V1,
        snapshot_id: tableray_domain::new_snapshot_id(),
        endpoint: effective_endpoint,
        display: display.clone(),
        scope: scope.clone(),
        snapshot_revision: now_secs,
        schema_digest,
        captured_at,
        tables,
        uncovered_items: db_uncovered,
        permission_gaps,
    })
}

fn record_mysql_catalog_gap(
    err: &mysql_async::Error,
    scope_label: &str,
    permission_gaps: &mut Vec<SchemaPermissionGap>,
    uncovered: &mut Vec<UncoveredSchemaItem>,
) -> Result<(), EngineError> {
    let is_permission_denied = matches!(
        err,
        mysql_async::Error::Server(server_err)
            if matches!(server_err.code, 1044 | 1142 | 1227)
    );
    if !is_permission_denied {
        return Err(map_mysql_error(
            err,
            ExecutionPhase::Execute,
            KnownEffect::None,
        ));
    }
    let reason = format!("读取 {scope_label} 受限：{err}");
    permission_gaps.push(SchemaPermissionGap {
        scope_label: scope_label.to_owned(),
        object_name: None,
        reason: reason.clone(),
    });
    uncovered.push(UncoveredSchemaItem {
        category: "permission_gap".to_owned(),
        name: scope_label.to_owned(),
        reason,
    });
    Ok(())
}

pub(crate) async fn execute_ddl_step(conn: &mut Conn, sql: &str) -> Result<(), EngineError> {
    conn.query_drop(sql).await.map_err(|err| {
        if matches!(
            err,
            mysql_async::Error::Io(_) | mysql_async::Error::Driver(_)
        ) {
            EngineError::new(
                ErrorCategory::UnknownCommit,
                ExecutionPhase::Commit,
                KnownEffect::Unknown,
                false,
                format!("发送 DDL 后连接断开，结果待核实：{err}"),
                "请使用只读核验检查表结构是否已生效，严禁直接重复执行。",
            )
        } else {
            map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None)
        }
    })
}

fn extract_mysql_on_update(extra: &str) -> Option<String> {
    let lower = extra.to_ascii_lowercase();
    let idx = lower.find("on update ")?;
    let tail = extra[idx + "on update ".len()..].trim();
    if tail.is_empty() {
        None
    } else {
        Some(tail.to_owned())
    }
}

fn format_unix_rfc3339(secs: u64) -> String {
    // Simple UTC ISO-8601 formatter without external chrono dependency.
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:{sec:02}Z")
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year, m as u32, d as u32)
}
