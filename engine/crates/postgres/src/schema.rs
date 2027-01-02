use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use tableray_domain::{
    CheckConstraintSpec, ColumnDefaultKind, ColumnSchemaSpec, CompareEndpointDisplay,
    CompareEndpointIdentity, DATABASE_SCHEMA_SNAPSHOT_V1, DatabaseSchemaSnapshot,
    DialectColumnMeta, DialectIndexMeta, DialectTableMeta, EngineError, EngineFeatureFlags,
    EngineKind, ErrorCategory, ExecutionPhase, ForeignKeySpec, IndexKeyPart, IndexKind,
    IndexSchemaSpec, IndexSortDirection, KnownEffect, ObjectIdentity, ObjectType,
    SchemaPermissionGap, ServerFlavor, SnapshotScopeKind, TableSchemaSnapshot, TriggerSummary,
    UncoveredSchemaItem, compute_database_schema_digest, compute_schema_snapshot_digest,
    new_snapshot_id, validate_sql_identifier,
};
use tokio_postgres::Client;

use crate::session::{map_pg_error, quote_pg_ident};

/// Classifies PostgreSQL `pg_attribute.attgenerated` including PG 18 virtual generated columns (`'v'`).
#[must_use]
pub(crate) fn parse_pg_generation_kind(attgenerated: &str) -> Option<String> {
    match attgenerated.trim() {
        "s" | "S" => Some("STORED".to_owned()),
        "v" | "V" => Some("VIRTUAL".to_owned()),
        "" => None,
        other => Some(other.to_ascii_uppercase()),
    }
}

pub(crate) async fn table_exists(
    client: &Client,
    target: &ObjectIdentity,
) -> Result<bool, EngineError> {
    let schema_name = target.schema.as_deref().unwrap_or("public");
    validate_sql_identifier(schema_name, "schema")?;
    validate_sql_identifier(&target.object_name, "table")?;

    let row = client
        .query_opt(
            "SELECT 1
             FROM pg_catalog.pg_class c
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
             WHERE n.nspname = $1 AND c.relname = $2
               AND c.relkind IN ('r', 'p', 'f', 'v', 'm')
             LIMIT 1",
            &[&schema_name, &target.object_name],
        )
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    Ok(row.is_some())
}

pub(crate) async fn capture_table_schema_snapshot(
    client: &Client,
    target: &ObjectIdentity,
    cached_version: &str,
    features: &EngineFeatureFlags,
    flavor: &ServerFlavor,
) -> Result<TableSchemaSnapshot, EngineError> {
    let schema_name = target.schema.as_deref().unwrap_or("public");
    validate_sql_identifier(schema_name, "schema")?;
    validate_sql_identifier(&target.object_name, "table")?;

    let version: String = if cached_version.trim().is_empty() {
        client
            .query_one("SELECT current_setting('server_version')", &[])
            .await
            .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?
            .get(0)
    } else {
        cached_version.to_owned()
    };

    if *flavor != ServerFlavor::PostgresOfficial {
        // Read-only `information_schema` fallback for non-official PG-wire derivatives.
        let col_rows = client
            .query(
                "SELECT ordinal_position::int, column_name, data_type, is_nullable, column_default
                 FROM information_schema.columns
                 WHERE table_schema = $1 AND table_name = $2
                 ORDER BY ordinal_position ASC",
                &[&schema_name, &target.object_name],
            )
            .await
            .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;
        let columns: Vec<ColumnSchemaSpec> = col_rows
            .into_iter()
            .enumerate()
            .map(|(idx, row)| {
                let name: String = row.get(1);
                let data_type: String = row.get(2);
                let is_null: String = row.get(3);
                let def_expr: Option<String> = row.get(4);
                ColumnSchemaSpec {
                    ordinal: idx as u32,
                    name,
                    data_type,
                    nullable: is_null.eq_ignore_ascii_case("YES"),
                    default_value: def_expr
                        .map(|e| classify_pg_default(&e))
                        .unwrap_or(ColumnDefaultKind::None),
                    is_primary_key: false,
                    comment: None,
                    dialect_meta: DialectColumnMeta::Postgres {
                        collation: None,
                        identity: None,
                        generation_expression: None,
                        storage: None,
                    },
                }
            })
            .collect();
        let table_meta = DialectTableMeta::Postgres {
            tablespace: None,
            relkind: "r".to_owned(),
            has_rls: false,
            is_partitioned: false,
        };
        let schema_digest =
            compute_schema_snapshot_digest(target, &columns, &[], &[], &[], None, &table_meta);
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        return Ok(TableSchemaSnapshot {
            identity: target.clone(),
            engine_kind: EngineKind::Postgres,
            server_version: version,
            snapshot_revision: now_secs,
            schema_digest,
            captured_at: format_unix_rfc3339(now_secs),
            comment: None,
            columns,
            indexes: Vec::new(),
            foreign_keys: Vec::new(),
            check_constraints: Vec::new(),
            triggers: Vec::new(),
            table_meta,
            raw_ddl: format!(
                "-- Read-only information_schema fallback for {} ({schema_name}.{})",
                flavor.display_label(),
                target.object_name
            ),
            uncovered_items: vec![UncoveredSchemaItem {
                category: "derivative_catalog_fallback".to_owned(),
                name: flavor.display_label(),
                reason:
                    "当前变体使用标准 information_schema 只读回退，索引/约束/触发器未纳入快照。"
                        .to_owned(),
            }],
        });
    }

    // 1. Table-level metadata (routed by `supports_rls_metadata`)
    let rls_expr = if features.supports_rls_metadata {
        "c.relrowsecurity"
    } else {
        "false AS relrowsecurity"
    };
    let table_sql = format!(
        "SELECT c.oid, c.relkind::text, {rls_expr},
                COALESCE(ts.spcname, '') AS tablespace_name,
                pg_catalog.obj_description(c.oid, 'pg_class') AS table_comment
         FROM pg_catalog.pg_class c
         JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
         LEFT JOIN pg_catalog.pg_tablespace ts ON ts.oid = c.reltablespace
         WHERE n.nspname = $1 AND c.relname = $2
           AND c.relkind IN ('r', 'p', 'f', 'v', 'm')
         LIMIT 1"
    );
    let table_row = client
        .query_opt(&table_sql, &[&schema_name, &target.object_name])
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    let Some(table_row) = table_row else {
        return Err(EngineError::new(
            ErrorCategory::Permission,
            ExecutionPhase::Execute,
            KnownEffect::None,
            false,
            format!(
                "无法读取表 \"{}\".\"{}\" 的结构元数据（对象不存在或当前账号无权限）。",
                schema_name, target.object_name
            ),
            "请确认目标表仍存在，且当前账号具备该 Schema 与表的元数据读取权限。",
        ));
    };

    let table_oid: u32 = table_row.get(0);
    let relkind: String = table_row.get(1);
    let has_rls: bool = table_row.get(2);
    let tablespace_raw: String = table_row.get(3);
    let tablespace = if tablespace_raw.is_empty() {
        None
    } else {
        Some(tablespace_raw)
    };
    let comment: Option<String> = table_row
        .get::<_, Option<String>>(4)
        .filter(|c| !c.is_empty());
    let is_partitioned = relkind == "p";

    // Primary key attnums
    let pk_attnums_row = client
        .query_opt(
            "SELECT ix.indkey::int2[]
             FROM pg_catalog.pg_index ix
             WHERE ix.indrelid = $1 AND ix.indisprimary
             LIMIT 1",
            &[&table_oid],
        )
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;
    let pk_attnum_set: HashSet<i16> = pk_attnums_row
        .map(|r| r.get::<_, Vec<i16>>(0).into_iter().collect())
        .unwrap_or_default();

    // 2. Column definitions (routed by `supports_identity_columns` & `supports_generated_columns`)
    let attidentity_expr = if features.supports_identity_columns {
        "a.attidentity::text"
    } else {
        "''::text"
    };
    let attgenerated_expr = if features.supports_generated_columns {
        "a.attgenerated::text"
    } else {
        "''::text"
    };
    let col_sql = format!(
        "SELECT a.attnum, a.attname,
                pg_catalog.format_type(a.atttypid, a.atttypmod) AS formatted_type,
                a.attnotnull,
                pg_catalog.pg_get_expr(d.adbin, d.adrelid) AS default_expr,
                {attidentity_expr},
                {attgenerated_expr},
                a.attstorage::text,
                co.collname,
                pg_catalog.col_description(a.attrelid, a.attnum) AS col_comment
         FROM pg_catalog.pg_attribute a
         LEFT JOIN pg_catalog.pg_attrdef d
           ON d.adrelid = a.attrelid AND d.adnum = a.attnum
         LEFT JOIN pg_catalog.pg_collation co
           ON co.oid = a.attcollation AND a.attcollation <> 0
         WHERE a.attrelid = $1 AND a.attnum > 0 AND NOT a.attisdropped
         ORDER BY a.attnum ASC"
    );
    let col_rows = client
        .query(&col_sql, &[&table_oid])
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    let mut columns = Vec::with_capacity(col_rows.len());
    let mut virtual_gen_uncovered: Vec<UncoveredSchemaItem> = Vec::new();
    for (idx, row) in col_rows.into_iter().enumerate() {
        let attnum: i16 = row.get(0);
        let name: String = row.get(1);
        let data_type: String = row.get(2);
        let not_null: bool = row.get(3);
        let default_expr: Option<String> = row.get(4);
        let attidentity: String = row.get(5);
        let attgenerated: String = row.get(6);
        let attstorage: String = row.get(7);
        let collation: Option<String> = row.get::<_, Option<String>>(8).filter(|c| c != "default");
        let col_comment: Option<String> = row.get::<_, Option<String>>(9).filter(|c| !c.is_empty());

        let identity = match attidentity.as_str() {
            "a" => Some("ALWAYS".to_owned()),
            "d" => Some("BY DEFAULT".to_owned()),
            _ => None,
        };
        let generation_kind = parse_pg_generation_kind(&attgenerated);
        let is_generated = generation_kind.is_some();
        if generation_kind.as_deref() == Some("VIRTUAL") {
            virtual_gen_uncovered.push(UncoveredSchemaItem {
                category: "virtual_generated_column".to_owned(),
                name: name.clone(),
                reason: "PostgreSQL 18+ 虚拟生成列（GENERATED VIRTUAL）在网格中强制只读且不纳入自动迁移 DDL。"
                    .to_owned(),
            });
        }
        let generation_expression = if is_generated {
            default_expr.clone()
        } else {
            None
        };
        let storage = match attstorage.as_str() {
            "p" => Some("plain".to_owned()),
            "e" => Some("external".to_owned()),
            "m" => Some("main".to_owned()),
            "x" => Some("extended".to_owned()),
            _ => None,
        };

        let default_value = if is_generated {
            ColumnDefaultKind::None
        } else {
            match default_expr {
                None => ColumnDefaultKind::None,
                Some(expr) => classify_pg_default(&expr),
            }
        };

        columns.push(ColumnSchemaSpec {
            ordinal: idx as u32,
            name,
            data_type,
            nullable: !not_null,
            default_value,
            is_primary_key: pk_attnum_set.contains(&attnum),
            comment: col_comment,
            dialect_meta: DialectColumnMeta::Postgres {
                collation,
                identity,
                generation_expression,
                storage,
            },
        });
    }

    // 3. Indexes (routed by `supports_include_indexes`)
    let indnkeyatts_expr = if features.supports_include_indexes {
        "ix.indnkeyatts"
    } else {
        "ix.indnatts AS indnkeyatts"
    };
    let idx_sql = format!(
        "SELECT ix.indexrelid, ic.relname, ix.indisprimary, ix.indisunique, ix.indisvalid,
                am.amname, ix.indnatts, {indnkeyatts_expr},
                ix.indkey::int2[], ix.indoption::int2[],
                pg_catalog.pg_get_expr(ix.indpred, ix.indrelid) AS partial_pred,
                COALESCE(ts.spcname, '') AS idx_tablespace,
                pg_catalog.obj_description(ix.indexrelid, 'pg_class') AS idx_comment,
                pg_catalog.pg_get_indexdef(ix.indexrelid) AS index_def
         FROM pg_catalog.pg_index ix
         JOIN pg_catalog.pg_class ic ON ic.oid = ix.indexrelid
         JOIN pg_catalog.pg_am am ON am.oid = ic.relam
         LEFT JOIN pg_catalog.pg_tablespace ts ON ts.oid = ic.reltablespace
         WHERE ix.indrelid = $1
         ORDER BY ix.indisprimary DESC, ic.relname ASC"
    );
    let idx_rows = client
        .query(&idx_sql, &[&table_oid])
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    let mut indexes = Vec::with_capacity(idx_rows.len());
    let mut index_defs_for_ddl: Vec<String> = Vec::new();
    let mut uncovered_items: Vec<UncoveredSchemaItem> = virtual_gen_uncovered;

    for row in idx_rows {
        let index_oid: u32 = row.get(0);
        let name: String = row.get(1);
        let is_primary: bool = row.get(2);
        let is_unique: bool = row.get(3);
        let is_valid: bool = row.get(4);
        let method: String = row.get(5);
        let indnatts: i16 = row.get(6);
        let indnkeyatts: i16 = row.get(7);
        let indkey: Vec<i16> = row.get(8);
        let indoption: Vec<i16> = row.get(9);
        let partial_predicate: Option<String> =
            row.get::<_, Option<String>>(10).filter(|s| !s.is_empty());
        let idx_ts_raw: String = row.get(11);
        let idx_tablespace = if idx_ts_raw.is_empty() {
            None
        } else {
            Some(idx_ts_raw)
        };
        let idx_comment: Option<String> =
            row.get::<_, Option<String>>(12).filter(|c| !c.is_empty());
        let index_def: String = row.get(13);

        if !is_primary {
            index_defs_for_ddl.push(index_def);
        }

        let mut key_parts = Vec::new();
        let mut include_columns = Vec::new();
        let mut has_expr = false;

        for pos in 1..=indnatts {
            let key_def: String = client
                .query_one(
                    "SELECT pg_catalog.pg_get_indexdef($1, $2, true)",
                    &[&index_oid, &(pos as i32)],
                )
                .await
                .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?
                .get(0);

            let attnum = indkey.get((pos - 1) as usize).copied().unwrap_or(0);
            if pos > indnkeyatts {
                include_columns.push(strip_pg_quotes(&key_def));
                continue;
            }

            let opt = indoption.get((pos - 1) as usize).copied().unwrap_or(0);
            let direction = if (opt & 1) != 0 {
                IndexSortDirection::Desc
            } else {
                IndexSortDirection::Asc
            };
            let nulls_order = Some(if (opt & 2) != 0 { "FIRST" } else { "LAST" }.to_owned());

            if attnum == 0 {
                has_expr = true;
                key_parts.push(IndexKeyPart {
                    ordinal: (pos - 1) as u32,
                    column_name: None,
                    expression: Some(key_def),
                    direction,
                    prefix_length: None,
                    nulls_order,
                });
            } else {
                key_parts.push(IndexKeyPart {
                    ordinal: (pos - 1) as u32,
                    column_name: Some(strip_pg_quotes(&key_def)),
                    expression: None,
                    direction,
                    prefix_length: None,
                    nulls_order,
                });
            }
        }

        if has_expr || partial_predicate.is_some() {
            uncovered_items.push(UncoveredSchemaItem {
                category: if partial_predicate.is_some() {
                    "partial_index".to_owned()
                } else {
                    "expression_index".to_owned()
                },
                name: name.clone(),
                reason: "部分/表达式索引在 1.0 仅只读展示，变更需通过 SQL 标签执行。".to_owned(),
            });
        }

        let kind = if is_primary {
            IndexKind::Primary
        } else if is_unique {
            IndexKind::Unique
        } else {
            IndexKind::Regular
        };

        indexes.push(IndexSchemaSpec {
            name,
            kind,
            method,
            key_parts,
            include_columns,
            comment: idx_comment,
            dialect_meta: DialectIndexMeta::Postgres {
                is_valid,
                partial_predicate,
                tablespace: idx_tablespace,
            },
        });
    }

    // 4. Foreign keys & CHECK constraints
    let fk_rows = client
        .query(
            "SELECT con.conname,
                    ARRAY(
                        SELECT a.attname
                        FROM unnest(con.conkey) WITH ORDINALITY AS u(attnum, ord)
                        JOIN pg_catalog.pg_attribute a
                          ON a.attrelid = con.conrelid AND a.attnum = u.attnum
                        ORDER BY u.ord
                    ) AS cols,
                    rn.nspname AS ref_schema,
                    rc.relname AS ref_table,
                    ARRAY(
                        SELECT ra.attname
                        FROM unnest(con.confkey) WITH ORDINALITY AS u(attnum, ord)
                        JOIN pg_catalog.pg_attribute ra
                          ON ra.attrelid = con.confrelid AND ra.attnum = u.attnum
                        ORDER BY u.ord
                    ) AS ref_cols,
                    con.confupdtype::text,
                    con.confdeltype::text
             FROM pg_catalog.pg_constraint con
             JOIN pg_catalog.pg_class rc ON rc.oid = con.confrelid
             JOIN pg_catalog.pg_namespace rn ON rn.oid = rc.relnamespace
             WHERE con.conrelid = $1 AND con.contype = 'f'
             ORDER BY con.conname ASC",
            &[&table_oid],
        )
        .await
        .unwrap_or_default();

    let mut foreign_keys = Vec::with_capacity(fk_rows.len());
    for row in fk_rows {
        let name: String = row.get(0);
        let cols: Vec<String> = row.get(1);
        let ref_schema: String = row.get(2);
        let ref_table: String = row.get(3);
        let ref_cols: Vec<String> = row.get(4);
        let upd_code: String = row.get(5);
        let del_code: String = row.get(6);
        foreign_keys.push(ForeignKeySpec {
            name: name.clone(),
            columns: cols,
            referenced_schema: Some(ref_schema),
            referenced_table: ref_table,
            referenced_columns: ref_cols,
            on_update: pg_fk_action_name(&upd_code),
            on_delete: pg_fk_action_name(&del_code),
        });
        uncovered_items.push(UncoveredSchemaItem {
            category: "foreign_key".to_owned(),
            name,
            reason: "外键约束在 1.0 仅只读展示。".to_owned(),
        });
    }

    let chk_rows = client
        .query(
            "SELECT con.conname, pg_catalog.pg_get_constraintdef(con.oid)
             FROM pg_catalog.pg_constraint con
             WHERE con.conrelid = $1 AND con.contype = 'c'
             ORDER BY con.conname ASC",
            &[&table_oid],
        )
        .await
        .unwrap_or_default();
    let check_constraints: Vec<CheckConstraintSpec> = chk_rows
        .into_iter()
        .map(|row| CheckConstraintSpec {
            name: row.get(0),
            expression: row.get(1),
        })
        .collect();

    // 5. Triggers
    let trig_rows = client
        .query(
            "SELECT tgname,
                    CASE
                        WHEN (tgtype::int & 2) <> 0 THEN 'BEFORE'
                        WHEN (tgtype::int & 64) <> 0 THEN 'INSTEAD OF'
                        ELSE 'AFTER'
                    END AS timing,
                    concat_ws(' OR ',
                        CASE WHEN (tgtype::int & 4) <> 0 THEN 'INSERT' END,
                        CASE WHEN (tgtype::int & 8) <> 0 THEN 'DELETE' END,
                        CASE WHEN (tgtype::int & 16) <> 0 THEN 'UPDATE' END,
                        CASE WHEN (tgtype::int & 32) <> 0 THEN 'TRUNCATE' END
                    ) AS event
             FROM pg_catalog.pg_trigger
             WHERE tgrelid = $1 AND NOT tgisinternal
             ORDER BY tgname ASC",
            &[&table_oid],
        )
        .await
        .unwrap_or_default();
    let triggers: Vec<TriggerSummary> = trig_rows
        .into_iter()
        .map(|row| TriggerSummary {
            name: row.get(0),
            timing: row.get(1),
            event: row.get(2),
        })
        .collect();
    for t in &triggers {
        uncovered_items.push(UncoveredSchemaItem {
            category: "trigger".to_owned(),
            name: t.name.clone(),
            reason: "触发器在 1.0 仅只读展示。".to_owned(),
        });
    }

    if has_rls {
        uncovered_items.push(UncoveredSchemaItem {
            category: "rls".to_owned(),
            name: target.object_name.clone(),
            reason: "行级安全策略（RLS）在 1.0 仅只读提示。".to_owned(),
        });
    }
    if is_partitioned {
        uncovered_items.push(UncoveredSchemaItem {
            category: "partition".to_owned(),
            name: target.object_name.clone(),
            reason: "分区定义在 1.0 仅只读提示。".to_owned(),
        });
    }

    let raw_ddl = build_pg_raw_ddl(
        schema_name,
        &target.object_name,
        &columns,
        &indexes,
        &foreign_keys,
        &check_constraints,
        &index_defs_for_ddl,
        comment.as_deref(),
    );

    let table_meta = DialectTableMeta::Postgres {
        tablespace,
        relkind,
        has_rls,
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
        engine_kind: EngineKind::Postgres,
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
    client: &Client,
    endpoint: &CompareEndpointIdentity,
    display: &CompareEndpointDisplay,
    scope: &SnapshotScopeKind,
    cached_version: &str,
    features: &EngineFeatureFlags,
) -> Result<DatabaseSchemaSnapshot, EngineError> {
    validate_sql_identifier(&endpoint.database, "database")?;

    // Reuse handshake-cached server version (falls back to current_setting only if empty).
    let version: String = if cached_version.trim().is_empty() {
        client
            .query_one("SELECT current_setting('server_version')", &[])
            .await
            .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?
            .get(0)
    } else {
        cached_version.to_owned()
    };

    let mut db_uncovered: Vec<UncoveredSchemaItem> = Vec::new();
    let mut permission_gaps: Vec<SchemaPermissionGap> = Vec::new();

    let (target_schemas, single_table_filter): (Vec<String>, Option<String>) = match scope {
        SnapshotScopeKind::SingleSchema { schema_name } => {
            validate_sql_identifier(schema_name, "schema")?;
            let row = client
                .query_opt(
                    "SELECT n.nspname, pg_catalog.has_schema_privilege(n.oid, 'USAGE')
                     FROM pg_catalog.pg_namespace n
                     WHERE n.nspname = $1
                     LIMIT 1",
                    &[schema_name],
                )
                .await
                .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;
            match row {
                Some(r) if r.get::<_, bool>(1) => (vec![schema_name.clone()], None),
                _ => {
                    return Err(EngineError::new(
                        ErrorCategory::Permission,
                        ExecutionPhase::Execute,
                        KnownEffect::None,
                        false,
                        format!(
                            "无法读取 PostgreSQL Schema \"{schema_name}\" 的结构元数据（Schema 不存在或当前账号无 USAGE 权限）。"
                        ),
                        "请确认目标 Schema 存在且当前账号具备 USAGE 权限；引擎不会将无权限 Schema 视为空。",
                    ));
                }
            }
        }
        SnapshotScopeKind::SingleTable {
            schema_name,
            table_name,
        } => {
            let eff_schema = schema_name
                .as_deref()
                .or(endpoint.schema.as_deref())
                .unwrap_or("public");
            validate_sql_identifier(eff_schema, "schema")?;
            validate_sql_identifier(table_name, "table")?;
            let row = client
                .query_opt(
                    "SELECT n.nspname, pg_catalog.has_schema_privilege(n.oid, 'USAGE')
                     FROM pg_catalog.pg_namespace n
                     WHERE n.nspname = $1
                     LIMIT 1",
                    &[&eff_schema],
                )
                .await
                .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;
            match row {
                Some(r) if r.get::<_, bool>(1) => {
                    (vec![eff_schema.to_owned()], Some(table_name.clone()))
                }
                _ => {
                    return Err(EngineError::new(
                        ErrorCategory::Permission,
                        ExecutionPhase::Execute,
                        KnownEffect::None,
                        false,
                        format!(
                            "无法读取 PostgreSQL Schema \"{eff_schema}\" 的结构元数据（Schema 不存在或当前账号无 USAGE 权限）。"
                        ),
                        "请确认目标 Schema 存在且当前账号具备 USAGE 权限。",
                    ));
                }
            }
        }
        SnapshotScopeKind::WholeDatabase => {
            let ns_rows = client
                .query(
                    "SELECT n.nspname, pg_catalog.has_schema_privilege(n.oid, 'USAGE')
                     FROM pg_catalog.pg_namespace n
                     WHERE n.nspname NOT IN ('pg_catalog', 'information_schema')
                       AND n.nspname NOT LIKE 'pg_toast%'
                       AND n.nspname NOT LIKE 'pg_temp%'
                     ORDER BY n.nspname ASC",
                    &[],
                )
                .await
                .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;
            let mut accessible = Vec::new();
            for r in ns_rows {
                let ns: String = r.get(0);
                let can_use: bool = r.get(1);
                if can_use {
                    accessible.push(ns);
                } else {
                    let reason = format!(
                        "当前账号对 Schema \"{ns}\" 缺少 USAGE 权限，已排除于缺失比对以防误生成删除脚本。"
                    );
                    permission_gaps.push(SchemaPermissionGap {
                        scope_label: format!("schema:{ns}"),
                        object_name: Some(ns.clone()),
                        reason: reason.clone(),
                    });
                    db_uncovered.push(UncoveredSchemaItem {
                        category: "permission_gap".to_owned(),
                        name: ns,
                        reason,
                    });
                }
            }
            (accessible, None)
        }
    };

    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let captured_at = format_unix_rfc3339(now_secs);

    let mut effective_endpoint = endpoint.clone();
    effective_endpoint.engine_kind = EngineKind::Postgres;
    effective_endpoint.server_version = version.clone();
    effective_endpoint.schema = match scope {
        SnapshotScopeKind::SingleSchema { schema_name } => Some(schema_name.clone()),
        SnapshotScopeKind::SingleTable { schema_name, .. } => schema_name
            .clone()
            .or_else(|| endpoint.schema.clone())
            .or_else(|| Some("public".to_owned())),
        SnapshotScopeKind::WholeDatabase => None,
    };

    if target_schemas.is_empty() {
        let schema_digest = compute_database_schema_digest(
            &effective_endpoint,
            &[],
            &db_uncovered,
            &permission_gaps,
        );
        return Ok(DatabaseSchemaSnapshot {
            schema_v: DATABASE_SCHEMA_SNAPSHOT_V1,
            snapshot_id: new_snapshot_id(),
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

    // Query 2: batch pg_class across target schemas
    #[derive(Debug)]
    struct RawPgTable {
        oid: u32,
        schema: String,
        name: String,
        relkind: String,
        has_rls: bool,
        tablespace: Option<String>,
        comment: Option<String>,
    }

    let rls_expr = if features.supports_rls_metadata {
        "c.relrowsecurity"
    } else {
        "false AS relrowsecurity"
    };
    let is_partition_expr = if features.supports_identity_columns {
        "c.relispartition"
    } else {
        "false AS relispartition"
    };
    let class_rows = if let Some(ref tbl_name) = single_table_filter {
        let sql = format!(
            "SELECT c.oid, n.nspname, c.relname, c.relkind::text, {rls_expr},
                    COALESCE(ts.spcname, '') AS tablespace_name,
                    pg_catalog.obj_description(c.oid, 'pg_class') AS table_comment,
                    {is_partition_expr}
             FROM pg_catalog.pg_class c
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
             LEFT JOIN pg_catalog.pg_tablespace ts ON ts.oid = c.reltablespace
             WHERE n.nspname = ANY($1)
               AND c.relname = $2
               AND c.relkind IN ('r', 'p', 'f', 'v', 'm')
             ORDER BY n.nspname ASC, c.relname ASC"
        );
        client
            .query(&sql, &[&target_schemas, tbl_name])
            .await
            .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?
    } else {
        let sql = format!(
            "SELECT c.oid, n.nspname, c.relname, c.relkind::text, {rls_expr},
                    COALESCE(ts.spcname, '') AS tablespace_name,
                    pg_catalog.obj_description(c.oid, 'pg_class') AS table_comment,
                    {is_partition_expr}
             FROM pg_catalog.pg_class c
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
             LEFT JOIN pg_catalog.pg_tablespace ts ON ts.oid = c.reltablespace
             WHERE n.nspname = ANY($1)
               AND c.relkind IN ('r', 'p', 'f', 'v', 'm')
             ORDER BY n.nspname ASC, c.relname ASC"
        );
        client
            .query(&sql, &[&target_schemas])
            .await
            .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?
    };

    let mut tables_by_key: BTreeMap<(String, String), RawPgTable> = BTreeMap::new();
    let mut oid_to_key: HashMap<u32, (String, String)> = HashMap::new();
    let mut table_oids: Vec<u32> = Vec::new();

    for row in class_rows {
        let oid: u32 = row.get(0);
        let ns: String = row.get(1);
        let name: String = row.get(2);
        let relkind: String = row.get(3);
        let has_rls: bool = row.get(4);
        let ts_raw: String = row.get(5);
        let comment: Option<String> = row.get::<_, Option<String>>(6).filter(|s| !s.is_empty());
        let is_partition_child: bool = row.get(7);

        let fq_name = format!("{ns}.{name}");
        match relkind.as_str() {
            "r" if is_partition_child => db_uncovered.push(UncoveredSchemaItem {
                category: "partition_child".to_owned(),
                name: fq_name,
                reason: "分区子表（relispartition=true）在 1.0 不参与跨环境自动迁移比较。"
                    .to_owned(),
            }),
            "r" => {
                let key = (ns.clone(), name.clone());
                oid_to_key.insert(oid, key.clone());
                table_oids.push(oid);
                tables_by_key.insert(
                    key,
                    RawPgTable {
                        oid,
                        schema: ns,
                        name,
                        relkind,
                        has_rls,
                        tablespace: if ts_raw.is_empty() {
                            None
                        } else {
                            Some(ts_raw)
                        },
                        comment,
                    },
                );
            }
            "p" => db_uncovered.push(UncoveredSchemaItem {
                category: "partitioned_table".to_owned(),
                name: fq_name,
                reason: "分区父表（relkind='p'）在 1.0 不自动生成跨环境迁移 DDL。".to_owned(),
            }),
            "f" => db_uncovered.push(UncoveredSchemaItem {
                category: "foreign_table".to_owned(),
                name: fq_name,
                reason: "外部表（relkind='f'）在 1.0 不参与跨环境自动迁移比较。".to_owned(),
            }),
            "v" => db_uncovered.push(UncoveredSchemaItem {
                category: "view".to_owned(),
                name: fq_name,
                reason: "视图（relkind='v'）在 1.0 不参与跨环境自动迁移比较。".to_owned(),
            }),
            "m" => db_uncovered.push(UncoveredSchemaItem {
                category: "materialized_view".to_owned(),
                name: fq_name,
                reason: "物化视图（relkind='m'）在 1.0 不参与跨环境自动迁移比较。".to_owned(),
            }),
            _ => {}
        }
    }

    // Query 8 (collected even when 0 regular tables exist in WholeDatabase/SingleSchema):
    // non-system extensions & user-defined functions in target schemas.
    if single_table_filter.is_none() {
        let ext_rows = handle_pg_optional_catalog_result(
            client
                .query(
                    "SELECT extname FROM pg_catalog.pg_extension WHERE extname <> 'plpgsql' ORDER BY extname ASC",
                    &[],
                )
                .await,
            "pg_catalog.pg_extension",
            &mut permission_gaps,
            &mut db_uncovered,
        )?;
        for r in ext_rows {
            let extname: String = r.get(0);
            db_uncovered.push(UncoveredSchemaItem {
                category: "extension".to_owned(),
                name: extname,
                reason: "PostgreSQL 扩展（Extension）在 1.0 仅只读单列于未覆盖清单。".to_owned(),
            });
        }
        let proc_rows = handle_pg_optional_catalog_result(
            client
                .query(
                    "SELECT n.nspname, p.proname, COUNT(*)::bigint
                     FROM pg_catalog.pg_proc p
                     JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace
                     WHERE n.nspname = ANY($1)
                     GROUP BY n.nspname, p.proname
                     ORDER BY n.nspname ASC, p.proname ASC",
                    &[&target_schemas],
                )
                .await,
            "pg_catalog.pg_proc",
            &mut permission_gaps,
            &mut db_uncovered,
        )?;
        for r in proc_rows {
            let ns: String = r.get(0);
            let proname: String = r.get(1);
            let overloads: i64 = r.get(2);
            let label = if overloads > 1 {
                format!("{ns}.{proname} ({overloads} overloads)")
            } else {
                format!("{ns}.{proname}")
            };
            db_uncovered.push(UncoveredSchemaItem {
                category: "function".to_owned(),
                name: label,
                reason: "用户自定义函数/过程在 1.0 仅只读单列于未覆盖清单。".to_owned(),
            });
        }
    }

    if table_oids.is_empty() {
        let schema_digest = compute_database_schema_digest(
            &effective_endpoint,
            &[],
            &db_uncovered,
            &permission_gaps,
        );
        return Ok(DatabaseSchemaSnapshot {
            schema_v: DATABASE_SCHEMA_SNAPSHOT_V1,
            snapshot_id: new_snapshot_id(),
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

    // Query 3: batch pg_index (routed by `supports_include_indexes`)
    let indnkeyatts_expr = if features.supports_include_indexes {
        "ix.indnkeyatts"
    } else {
        "ix.indnatts AS indnkeyatts"
    };
    let idx_sql = format!(
        "SELECT ix.indrelid, ic.relname, ix.indisprimary, ix.indisunique, ix.indisvalid,
                am.amname, ix.indnatts, {indnkeyatts_expr},
                ix.indkey::int2[], ix.indoption::int2[],
                pg_catalog.pg_get_expr(ix.indpred, ix.indrelid) AS partial_pred,
                COALESCE(ts.spcname, '') AS idx_tablespace,
                pg_catalog.obj_description(ix.indexrelid, 'pg_class') AS idx_comment,
                ARRAY(
                    SELECT pg_catalog.pg_get_indexdef(ix.indexrelid, pos, true)
                    FROM pg_catalog.generate_series(1, ix.indnatts) AS pos
                ) AS key_defs
         FROM pg_catalog.pg_index ix
         JOIN pg_catalog.pg_class ic ON ic.oid = ix.indexrelid
         JOIN pg_catalog.pg_am am ON am.oid = ic.relam
         LEFT JOIN pg_catalog.pg_tablespace ts ON ts.oid = ic.reltablespace
         WHERE ix.indrelid = ANY($1)
         ORDER BY ix.indrelid ASC, ix.indisprimary DESC, ic.relname ASC"
    );
    let idx_rows = client
        .query(&idx_sql, &[&table_oids])
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    let mut pk_attnums_by_oid: HashMap<u32, HashSet<i16>> = HashMap::new();
    let mut indexes_by_oid: HashMap<u32, Vec<IndexSchemaSpec>> = HashMap::new();
    let mut idx_uncovered_by_oid: HashMap<u32, Vec<UncoveredSchemaItem>> = HashMap::new();

    for row in idx_rows {
        let rel_oid: u32 = row.get(0);
        let name: String = row.get(1);
        let is_primary: bool = row.get(2);
        let is_unique: bool = row.get(3);
        let is_valid: bool = row.get(4);
        let method: String = row.get(5);
        let indnatts: i16 = row.get(6);
        let indnkeyatts: i16 = row.get(7);
        let indkey: Vec<i16> = row.get(8);
        let indoption: Vec<i16> = row.get(9);
        let partial_predicate: Option<String> =
            row.get::<_, Option<String>>(10).filter(|s| !s.is_empty());
        let idx_ts_raw: String = row.get(11);
        let idx_tablespace = if idx_ts_raw.is_empty() {
            None
        } else {
            Some(idx_ts_raw)
        };
        let idx_comment: Option<String> =
            row.get::<_, Option<String>>(12).filter(|s| !s.is_empty());
        let key_defs: Vec<String> = row.get(13);

        if is_primary {
            let key_count = usize::try_from(indnkeyatts.max(0))
                .unwrap_or(0)
                .min(indkey.len());
            pk_attnums_by_oid
                .entry(rel_oid)
                .or_default()
                .extend(indkey[..key_count].iter().copied());
        }

        let mut key_parts = Vec::new();
        let mut include_columns = Vec::new();
        let mut has_expr = false;

        for pos in 1..=indnatts {
            let idx_0 = (pos - 1) as usize;
            let key_def = key_defs.get(idx_0).cloned().unwrap_or_default();
            let attnum = indkey.get(idx_0).copied().unwrap_or(0);
            if pos > indnkeyatts {
                include_columns.push(strip_pg_quotes(&key_def));
                continue;
            }
            let opt = indoption.get(idx_0).copied().unwrap_or(0);
            let direction = if (opt & 1) != 0 {
                IndexSortDirection::Desc
            } else {
                IndexSortDirection::Asc
            };
            let nulls_order = Some(if (opt & 2) != 0 { "FIRST" } else { "LAST" }.to_owned());
            if attnum == 0 {
                has_expr = true;
                key_parts.push(IndexKeyPart {
                    ordinal: idx_0 as u32,
                    column_name: None,
                    expression: Some(key_def),
                    direction,
                    prefix_length: None,
                    nulls_order,
                });
            } else {
                key_parts.push(IndexKeyPart {
                    ordinal: idx_0 as u32,
                    column_name: Some(strip_pg_quotes(&key_def)),
                    expression: None,
                    direction,
                    prefix_length: None,
                    nulls_order,
                });
            }
        }

        if has_expr || partial_predicate.is_some() {
            idx_uncovered_by_oid
                .entry(rel_oid)
                .or_default()
                .push(UncoveredSchemaItem {
                    category: if partial_predicate.is_some() {
                        "partial_index".to_owned()
                    } else {
                        "expression_index".to_owned()
                    },
                    name: name.clone(),
                    reason: "部分/表达式索引在 1.0 不自动生成跨环境迁移 DDL。".to_owned(),
                });
        }

        let kind = if is_primary {
            IndexKind::Primary
        } else if is_unique {
            IndexKind::Unique
        } else {
            IndexKind::Regular
        };

        indexes_by_oid
            .entry(rel_oid)
            .or_default()
            .push(IndexSchemaSpec {
                name,
                kind,
                method,
                key_parts,
                include_columns,
                comment: idx_comment,
                dialect_meta: DialectIndexMeta::Postgres {
                    is_valid,
                    partial_predicate,
                    tablespace: idx_tablespace,
                },
            });
    }

    // Query 4: batch pg_attribute + pg_attrdef + format_type() (routed by version feature flags)
    let attidentity_expr = if features.supports_identity_columns {
        "a.attidentity::text"
    } else {
        "''::text"
    };
    let attgenerated_expr = if features.supports_generated_columns {
        "a.attgenerated::text"
    } else {
        "''::text"
    };
    let col_sql = format!(
        "SELECT a.attrelid, a.attnum, a.attname,
                pg_catalog.format_type(a.atttypid, a.atttypmod) AS formatted_type,
                a.attnotnull,
                pg_catalog.pg_get_expr(d.adbin, d.adrelid) AS default_expr,
                {attidentity_expr},
                {attgenerated_expr},
                a.attstorage::text,
                co.collname,
                pg_catalog.col_description(a.attrelid, a.attnum) AS col_comment
         FROM pg_catalog.pg_attribute a
         LEFT JOIN pg_catalog.pg_attrdef d
           ON d.adrelid = a.attrelid AND d.adnum = a.attnum
         LEFT JOIN pg_catalog.pg_collation co
           ON co.oid = a.attcollation AND a.attcollation <> 0
         WHERE a.attrelid = ANY($1) AND a.attnum > 0 AND NOT a.attisdropped
         ORDER BY a.attrelid ASC, a.attnum ASC"
    );
    let col_rows = client
        .query(&col_sql, &[&table_oids])
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    let mut cols_by_oid: HashMap<u32, Vec<ColumnSchemaSpec>> = HashMap::new();
    for row in col_rows {
        let rel_oid: u32 = row.get(0);
        let attnum: i16 = row.get(1);
        let name: String = row.get(2);
        let data_type: String = row.get(3);
        let not_null: bool = row.get(4);
        let default_expr: Option<String> = row.get(5);
        let attidentity: String = row.get(6);
        let attgenerated: String = row.get(7);
        let attstorage: String = row.get(8);
        let collation: Option<String> = row.get::<_, Option<String>>(9).filter(|c| c != "default");
        let col_comment: Option<String> =
            row.get::<_, Option<String>>(10).filter(|c| !c.is_empty());

        let identity = match attidentity.as_str() {
            "a" => Some("ALWAYS".to_owned()),
            "d" => Some("BY DEFAULT".to_owned()),
            _ => None,
        };
        let generation_kind = parse_pg_generation_kind(&attgenerated);
        let is_generated = generation_kind.is_some();
        if generation_kind.as_deref() == Some("VIRTUAL") {
            idx_uncovered_by_oid
                .entry(rel_oid)
                .or_default()
                .push(UncoveredSchemaItem {
                    category: "virtual_generated_column".to_owned(),
                    name: name.clone(),
                    reason: "PostgreSQL 18+ 虚拟生成列（GENERATED VIRTUAL）在网格中强制只读且不纳入自动迁移 DDL。"
                        .to_owned(),
                });
        }
        let generation_expression = if is_generated {
            default_expr.clone()
        } else {
            None
        };
        let storage = match attstorage.as_str() {
            "p" => Some("plain".to_owned()),
            "e" => Some("external".to_owned()),
            "m" => Some("main".to_owned()),
            "x" => Some("extended".to_owned()),
            _ => None,
        };
        let default_value = if is_generated {
            ColumnDefaultKind::None
        } else {
            match default_expr {
                None => ColumnDefaultKind::None,
                Some(expr) => classify_pg_default(&expr),
            }
        };

        let is_primary_key = pk_attnums_by_oid
            .get(&rel_oid)
            .is_some_and(|set| set.contains(&attnum));
        let entry = cols_by_oid.entry(rel_oid).or_default();
        let ordinal = entry.len() as u32;
        entry.push(ColumnSchemaSpec {
            ordinal,
            name,
            data_type,
            nullable: !not_null,
            default_value,
            is_primary_key,
            comment: col_comment,
            dialect_meta: DialectColumnMeta::Postgres {
                collation,
                identity,
                generation_expression,
                storage,
            },
        });
    }

    // Query 5: batch foreign keys
    let fk_rows = handle_pg_optional_catalog_result(
        client
            .query(
                "SELECT con.conrelid, con.conname,
                        ARRAY(
                            SELECT a.attname
                            FROM unnest(con.conkey) WITH ORDINALITY AS u(attnum, ord)
                            JOIN pg_catalog.pg_attribute a
                              ON a.attrelid = con.conrelid AND a.attnum = u.attnum
                            ORDER BY u.ord
                        ) AS cols,
                        rn.nspname AS ref_schema,
                        rc.relname AS ref_table,
                        ARRAY(
                            SELECT ra.attname
                            FROM unnest(con.confkey) WITH ORDINALITY AS u(attnum, ord)
                            JOIN pg_catalog.pg_attribute ra
                              ON ra.attrelid = con.confrelid AND ra.attnum = u.attnum
                            ORDER BY u.ord
                        ) AS ref_cols,
                        con.confupdtype::text,
                        con.confdeltype::text
                 FROM pg_catalog.pg_constraint con
                 JOIN pg_catalog.pg_class rc ON rc.oid = con.confrelid
                 JOIN pg_catalog.pg_namespace rn ON rn.oid = rc.relnamespace
                 WHERE con.conrelid = ANY($1) AND con.contype = 'f'
                 ORDER BY con.conrelid ASC, con.conname ASC",
                &[&table_oids],
            )
            .await,
        "pg_catalog.pg_constraint(foreign_key)",
        &mut permission_gaps,
        &mut db_uncovered,
    )?;

    let mut fks_by_oid: HashMap<u32, Vec<ForeignKeySpec>> = HashMap::new();
    for row in fk_rows {
        let rel_oid: u32 = row.get(0);
        let name: String = row.get(1);
        let cols: Vec<String> = row.get(2);
        let ref_schema: String = row.get(3);
        let ref_table: String = row.get(4);
        let ref_cols: Vec<String> = row.get(5);
        let upd_code: String = row.get(6);
        let del_code: String = row.get(7);
        fks_by_oid.entry(rel_oid).or_default().push(ForeignKeySpec {
            name,
            columns: cols,
            referenced_schema: Some(ref_schema),
            referenced_table: ref_table,
            referenced_columns: ref_cols,
            on_update: pg_fk_action_name(&upd_code),
            on_delete: pg_fk_action_name(&del_code),
        });
    }

    // Query 6: batch CHECK constraints
    let chk_rows = handle_pg_optional_catalog_result(
        client
            .query(
                "SELECT con.conrelid, con.conname, pg_catalog.pg_get_constraintdef(con.oid)
                 FROM pg_catalog.pg_constraint con
                 WHERE con.conrelid = ANY($1) AND con.contype = 'c'
                 ORDER BY con.conrelid ASC, con.conname ASC",
                &[&table_oids],
            )
            .await,
        "pg_catalog.pg_constraint(check)",
        &mut permission_gaps,
        &mut db_uncovered,
    )?;
    let mut chks_by_oid: HashMap<u32, Vec<CheckConstraintSpec>> = HashMap::new();
    for row in chk_rows {
        let rel_oid: u32 = row.get(0);
        chks_by_oid
            .entry(rel_oid)
            .or_default()
            .push(CheckConstraintSpec {
                name: row.get(1),
                expression: row.get(2),
            });
    }

    // Query 7: batch triggers + RLS policies
    let trig_rows = handle_pg_optional_catalog_result(
        client
            .query(
                "SELECT tgrelid, tgname,
                        CASE
                            WHEN (tgtype::int & 2) <> 0 THEN 'BEFORE'
                            WHEN (tgtype::int & 64) <> 0 THEN 'INSTEAD OF'
                            ELSE 'AFTER'
                        END AS timing,
                        concat_ws(' OR ',
                            CASE WHEN (tgtype::int & 4) <> 0 THEN 'INSERT' END,
                            CASE WHEN (tgtype::int & 8) <> 0 THEN 'DELETE' END,
                            CASE WHEN (tgtype::int & 16) <> 0 THEN 'UPDATE' END,
                            CASE WHEN (tgtype::int & 32) <> 0 THEN 'TRUNCATE' END
                        ) AS event
                 FROM pg_catalog.pg_trigger
                 WHERE tgrelid = ANY($1) AND NOT tgisinternal
                 ORDER BY tgrelid ASC, tgname ASC",
                &[&table_oids],
            )
            .await,
        "pg_catalog.pg_trigger",
        &mut permission_gaps,
        &mut db_uncovered,
    )?;
    let mut trigs_by_oid: HashMap<u32, Vec<TriggerSummary>> = HashMap::new();
    for row in trig_rows {
        let rel_oid: u32 = row.get(0);
        trigs_by_oid
            .entry(rel_oid)
            .or_default()
            .push(TriggerSummary {
                name: row.get(1),
                timing: row.get(2),
                event: row.get(3),
            });
    }

    let policy_rows = handle_pg_optional_catalog_result(
        client
            .query(
                "SELECT polrelid, polname FROM pg_catalog.pg_policy WHERE polrelid = ANY($1) ORDER BY polrelid ASC, polname ASC",
                &[&table_oids],
            )
            .await,
        "pg_catalog.pg_policy",
        &mut permission_gaps,
        &mut db_uncovered,
    )?;
    let mut policies_by_oid: HashMap<u32, Vec<String>> = HashMap::new();
    for row in policy_rows {
        let rel_oid: u32 = row.get(0);
        policies_by_oid.entry(rel_oid).or_default().push(row.get(1));
    }

    // Assemble tables in deterministic BTreeMap `(schema, table_name)` order.
    let mut tables = Vec::with_capacity(tables_by_key.len());
    for ((_ns, _tbl), raw_tbl) in tables_by_key {
        let oid = raw_tbl.oid;
        let identity = ObjectIdentity {
            connection_id: effective_endpoint.connection_id.clone(),
            config_revision: effective_endpoint.config_revision,
            account_context: effective_endpoint.account_context.clone(),
            database: effective_endpoint.database.clone(),
            schema: Some(raw_tbl.schema.clone()),
            object_type: ObjectType::Table,
            object_name: raw_tbl.name.clone(),
        };

        let columns = cols_by_oid.remove(&oid).unwrap_or_default();
        let indexes = indexes_by_oid.remove(&oid).unwrap_or_default();
        let foreign_keys = fks_by_oid.remove(&oid).unwrap_or_default();
        let check_constraints = chks_by_oid.remove(&oid).unwrap_or_default();
        let triggers = trigs_by_oid.remove(&oid).unwrap_or_default();
        let mut uncovered_items = idx_uncovered_by_oid.remove(&oid).unwrap_or_default();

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
        if raw_tbl.has_rls {
            let pols = policies_by_oid.remove(&oid).unwrap_or_default();
            if pols.is_empty() {
                uncovered_items.push(UncoveredSchemaItem {
                    category: "rls".to_owned(),
                    name: format!("{}.{}", raw_tbl.schema, raw_tbl.name),
                    reason: "行级安全策略（RLS）在 1.0 仅只读单列于未覆盖清单。".to_owned(),
                });
            } else {
                for pol in pols {
                    uncovered_items.push(UncoveredSchemaItem {
                        category: "rls_policy".to_owned(),
                        name: format!("{}.{}:{pol}", raw_tbl.schema, raw_tbl.name),
                        reason: "行级安全策略（RLS）在 1.0 仅只读单列于未覆盖清单。".to_owned(),
                    });
                }
            }
        }

        let table_meta = DialectTableMeta::Postgres {
            tablespace: raw_tbl.tablespace,
            relkind: raw_tbl.relkind,
            has_rls: raw_tbl.has_rls,
            is_partitioned: false,
        };
        let schema_digest = compute_schema_snapshot_digest(
            &identity,
            &columns,
            &indexes,
            &foreign_keys,
            &check_constraints,
            raw_tbl.comment.as_deref(),
            &table_meta,
        );

        tables.push(TableSchemaSnapshot {
            identity,
            engine_kind: EngineKind::Postgres,
            server_version: version.clone(),
            snapshot_revision: now_secs,
            schema_digest,
            captured_at: captured_at.clone(),
            comment: raw_tbl.comment,
            columns,
            indexes,
            foreign_keys,
            check_constraints,
            triggers,
            table_meta,
            raw_ddl: String::new(),
            uncovered_items,
        });
    }

    let _ = oid_to_key;
    let schema_digest = compute_database_schema_digest(
        &effective_endpoint,
        &tables,
        &db_uncovered,
        &permission_gaps,
    );

    Ok(DatabaseSchemaSnapshot {
        schema_v: DATABASE_SCHEMA_SNAPSHOT_V1,
        snapshot_id: new_snapshot_id(),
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

pub(crate) async fn execute_ddl_step(client: &Client, sql: &str) -> Result<(), EngineError> {
    client.batch_execute(sql).await.map_err(|err| {
        if err.is_closed() || err.as_db_error().is_none() {
            EngineError::new(
                ErrorCategory::UnknownCommit,
                ExecutionPhase::Commit,
                KnownEffect::Unknown,
                false,
                format!("发送 DDL 后连接断开，结果待核实：{err}"),
                "请使用只读核验检查表结构是否已生效，严禁直接重复执行。",
            )
        } else {
            map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None)
        }
    })
}

fn handle_pg_optional_catalog_result<T>(
    result: Result<Vec<T>, tokio_postgres::Error>,
    scope_label: &str,
    permission_gaps: &mut Vec<SchemaPermissionGap>,
    uncovered: &mut Vec<UncoveredSchemaItem>,
) -> Result<Vec<T>, EngineError> {
    match result {
        Ok(rows) => Ok(rows),
        Err(err) => {
            let is_permission_denied = err.code().is_some_and(|code| {
                code == &tokio_postgres::error::SqlState::INSUFFICIENT_PRIVILEGE
            });
            if is_permission_denied {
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
                Ok(Vec::new())
            } else {
                Err(map_pg_error(
                    &err,
                    ExecutionPhase::Execute,
                    KnownEffect::None,
                ))
            }
        }
    }
}

fn classify_pg_default(expr: &str) -> ColumnDefaultKind {
    let trimmed = expr.trim();
    if trimmed.eq_ignore_ascii_case("null") || trimmed.to_ascii_uppercase().starts_with("NULL::") {
        return ColumnDefaultKind::Null;
    }
    if tableray_domain::is_safely_single_quoted(trimmed) {
        return ColumnDefaultKind::Literal(trimmed.to_owned());
    }
    if trimmed.eq_ignore_ascii_case("true")
        || trimmed.eq_ignore_ascii_case("false")
        || trimmed.parse::<f64>().is_ok()
    {
        return ColumnDefaultKind::Literal(trimmed.to_owned());
    }
    ColumnDefaultKind::Expression(trimmed.to_owned())
}

fn strip_pg_quotes(ident: &str) -> String {
    let trimmed = ident.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        trimmed[1..trimmed.len() - 1].replace("\"\"", "\"")
    } else {
        trimmed.to_owned()
    }
}

fn pg_fk_action_name(code: &str) -> String {
    match code {
        "a" => "NO ACTION".to_owned(),
        "r" => "RESTRICT".to_owned(),
        "c" => "CASCADE".to_owned(),
        "n" => "SET NULL".to_owned(),
        "d" => "SET DEFAULT".to_owned(),
        other => other.to_owned(),
    }
}

#[allow(clippy::too_many_arguments)]
fn build_pg_raw_ddl(
    schema_name: &str,
    table_name: &str,
    columns: &[ColumnSchemaSpec],
    indexes: &[IndexSchemaSpec],
    foreign_keys: &[ForeignKeySpec],
    check_constraints: &[CheckConstraintSpec],
    index_defs: &[String],
    table_comment: Option<&str>,
) -> String {
    let qualified = format!(
        "{}.{}",
        quote_pg_ident(schema_name),
        quote_pg_ident(table_name)
    );
    let mut lines = Vec::new();

    for col in columns {
        let mut def = format!("    {} {}", quote_pg_ident(&col.name), col.data_type);
        if let DialectColumnMeta::Postgres {
            identity,
            generation_expression,
            ..
        } = &col.dialect_meta
        {
            if let Some(id_kind) = identity {
                def.push_str(&format!(" GENERATED {id_kind} AS IDENTITY"));
            } else if let Some(gen_expr) = generation_expression {
                def.push_str(&format!(" GENERATED ALWAYS AS ({gen_expr}) STORED"));
            }
        }
        if !col.nullable {
            def.push_str(" NOT NULL");
        }
        match &col.default_value {
            ColumnDefaultKind::None => {}
            ColumnDefaultKind::Null => def.push_str(" DEFAULT NULL"),
            ColumnDefaultKind::Literal(v) | ColumnDefaultKind::Expression(v) => {
                def.push_str(&format!(" DEFAULT {v}"));
            }
        }
        lines.push(def);
    }

    if let Some(pk) = indexes.iter().find(|i| i.kind == IndexKind::Primary) {
        let pk_cols: Vec<String> = pk
            .key_parts
            .iter()
            .filter_map(|kp| kp.column_name.as_deref().map(quote_pg_ident))
            .collect();
        if !pk_cols.is_empty() {
            lines.push(format!(
                "    CONSTRAINT {} PRIMARY KEY ({})",
                quote_pg_ident(&pk.name),
                pk_cols.join(", ")
            ));
        }
    }

    for chk in check_constraints {
        lines.push(format!(
            "    CONSTRAINT {} {}",
            quote_pg_ident(&chk.name),
            chk.expression
        ));
    }

    for fk in foreign_keys {
        let cols: Vec<String> = fk.columns.iter().map(|c| quote_pg_ident(c)).collect();
        let ref_cols: Vec<String> = fk
            .referenced_columns
            .iter()
            .map(|c| quote_pg_ident(c))
            .collect();
        let ref_tbl = match &fk.referenced_schema {
            Some(s) => format!(
                "{}.{}",
                quote_pg_ident(s),
                quote_pg_ident(&fk.referenced_table)
            ),
            None => quote_pg_ident(&fk.referenced_table),
        };
        lines.push(format!(
            "    CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({}) ON UPDATE {} ON DELETE {}",
            quote_pg_ident(&fk.name),
            cols.join(", "),
            ref_tbl,
            ref_cols.join(", "),
            fk.on_update,
            fk.on_delete
        ));
    }

    let mut ddl = format!("CREATE TABLE {qualified} (\n{}\n);", lines.join(",\n"));
    for idx_def in index_defs {
        ddl.push_str("\n\n");
        ddl.push_str(idx_def);
        if !idx_def.ends_with(';') {
            ddl.push(';');
        }
    }
    if let Some(c) = table_comment {
        ddl.push_str(&format!(
            "\n\nCOMMENT ON TABLE {qualified} IS '{}';",
            c.replace('\'', "''")
        ));
    }
    for col in columns {
        if let Some(c) = &col.comment {
            ddl.push_str(&format!(
                "\nCOMMENT ON COLUMN {qualified}.{} IS '{}';",
                quote_pg_ident(&col.name),
                c.replace('\'', "''")
            ));
        }
    }
    ddl
}

fn format_unix_rfc3339(secs: u64) -> String {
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

#[cfg(test)]
mod tests {
    use super::parse_pg_generation_kind;

    #[test]
    fn recognizes_pg18_virtual_and_stored_generated_columns() {
        assert_eq!(parse_pg_generation_kind("s"), Some("STORED".to_owned()));
        assert_eq!(parse_pg_generation_kind("S"), Some("STORED".to_owned()));
        assert_eq!(parse_pg_generation_kind("v"), Some("VIRTUAL".to_owned()));
        assert_eq!(parse_pg_generation_kind("V"), Some("VIRTUAL".to_owned()));
        assert_eq!(parse_pg_generation_kind(""), None);
        assert_eq!(parse_pg_generation_kind(" "), None);
    }
}
