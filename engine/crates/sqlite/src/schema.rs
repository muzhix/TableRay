use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::Connection;
use tableray_domain::{
    CheckConstraintSpec, ColumnDefaultKind, ColumnEditInfo, ColumnEditMode, ColumnMeta,
    ColumnSchemaSpec, CompareEndpointDisplay, CompareEndpointIdentity, DATABASE_SCHEMA_SNAPSHOT_V1,
    DatabaseSchemaSnapshot, DialectColumnMeta, DialectIndexMeta, DialectTableMeta, EngineError,
    EngineKind, ErrorCategory, ExecutionPhase, ForeignKeySpec, IndexKeyPart, IndexKind,
    IndexSchemaSpec, IndexSortDirection, KnownEffect, ObjectIdentity, ObjectType,
    SnapshotScopeKind, TableEditCapability, TableKeyInfo, TableSchemaSnapshot, TriggerSummary,
    UncoveredSchemaItem, compute_database_schema_digest, compute_schema_snapshot_digest,
    compute_table_schema_digest, new_snapshot_id, quote_pg_ident, validate_sql_identifier,
};

use crate::decode::map_sqlite_error;

#[derive(Debug, Clone)]
pub(crate) struct RawTableXInfoRow {
    pub cid: u32,
    pub name: String,
    pub data_type: String,
    pub not_null: bool,
    pub dflt_value: Option<String>,
    pub pk_ordinal: u32,
    /// SQLite `table_xinfo.hidden`: 0 = normal, 1 = hidden (virtual table), 2 = virtual generated, 3 = stored generated.
    pub hidden: i64,
}

pub(crate) fn effective_db(db: &str) -> &str {
    let trimmed = db.trim();
    if trimmed.is_empty() { "main" } else { trimmed }
}

pub(crate) fn qualify_sqlite_table(target: &ObjectIdentity) -> Result<String, EngineError> {
    let db = effective_db(&target.database);
    validate_sql_identifier(db, "database")?;
    validate_sql_identifier(&target.object_name, "table")?;
    Ok(format!(
        "{}.{}",
        quote_pg_ident(db),
        quote_pg_ident(&target.object_name)
    ))
}

pub(crate) fn sqlite_master_table(db: &str) -> String {
    if db.eq_ignore_ascii_case("temp") {
        "sqlite_temp_master".to_owned()
    } else {
        format!("{}.sqlite_master", quote_pg_ident(db))
    }
}

pub(crate) fn load_table_xinfo(
    conn: &Connection,
    db: &str,
    table_name: &str,
) -> Result<Vec<RawTableXInfoRow>, EngineError> {
    validate_sql_identifier(db, "database")?;
    validate_sql_identifier(table_name, "table")?;
    let sql = format!(
        "PRAGMA {}.table_xinfo({})",
        quote_pg_ident(db),
        quote_pg_ident(table_name)
    );
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Prepare, KnownEffect::None))?;
    let mut rows = stmt
        .query([])
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Execute, KnownEffect::None))?;

    let mut out = Vec::new();
    while let Some(row) = rows
        .next()
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Stream, KnownEffect::None))?
    {
        let cid: i64 = row.get(0).unwrap_or(0);
        let name: String = row.get(1).unwrap_or_default();
        let data_type: String = row.get(2).unwrap_or_default();
        let not_null: i64 = row.get(3).unwrap_or(0);
        let dflt_value: Option<String> = row.get(4).unwrap_or(None);
        let pk: i64 = row.get(5).unwrap_or(0);
        let hidden: i64 = row.get(6).unwrap_or(0);
        // Skip internal hidden columns of virtual tables (hidden == 1), keep normal (0) & generated (2/3).
        if hidden == 1 {
            continue;
        }
        out.push(RawTableXInfoRow {
            cid: u32::try_from(cid).unwrap_or(0),
            name,
            data_type: if data_type.trim().is_empty() {
                "ANY".to_owned()
            } else {
                data_type
            },
            not_null: not_null != 0,
            dflt_value,
            pk_ordinal: u32::try_from(pk).unwrap_or(0),
            hidden,
        });
    }
    Ok(out)
}

pub(crate) fn inspect_table_keys(
    conn: &Connection,
    target: &ObjectIdentity,
) -> Result<TableKeyInfo, EngineError> {
    let db = effective_db(&target.database);
    let cols = load_table_xinfo(conn, db, &target.object_name)?;
    let mut pk_pairs: Vec<(u32, String)> = cols
        .iter()
        .filter(|c| c.pk_ordinal > 0)
        .map(|c| (c.pk_ordinal, c.name.clone()))
        .collect();
    pk_pairs.sort_by_key(|(ord, _)| *ord);
    let primary_key_columns = pk_pairs.into_iter().map(|(_, name)| name).collect();

    let columns = cols
        .iter()
        .enumerate()
        .map(|(idx, c)| ColumnMeta {
            ordinal: u32::try_from(idx).unwrap_or(u32::MAX),
            name: c.name.clone(),
            dialect_type: c.data_type.clone(),
            nullable: !c.not_null && c.pk_ordinal == 0,
        })
        .collect();

    Ok(TableKeyInfo {
        primary_key_columns,
        columns,
        is_partitioned_parent: false,
        is_foreign_table: false,
    })
}

pub(crate) fn inspect_table_edit_capability(
    conn: &Connection,
    target: &ObjectIdentity,
    read_only_enforced: bool,
) -> Result<TableEditCapability, EngineError> {
    let db = effective_db(&target.database);
    let master = sqlite_master_table(db);
    let object_info: Option<(String, Option<String>)> = conn
        .query_row(
            &format!("SELECT type, sql FROM {master} WHERE name = ?1 AND type IN ('table', 'view') LIMIT 1"),
            [target.object_name.as_str()],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
        )
        .ok();

    let (obj_type, raw_ddl) = object_info.ok_or_else(|| {
        EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!(
                "未在 SQLite 数据库 `{db}` 中找到对象 `{}`。",
                target.object_name
            ),
            "请刷新对象浏览器后确认表或视图名称。",
        )
    })?;
    let raw_ddl_upper = raw_ddl.as_deref().unwrap_or("").to_ascii_uppercase();
    let is_view = obj_type.eq_ignore_ascii_case("view") || target.object_type == ObjectType::View;
    let is_virtual_table = raw_ddl_upper.starts_with("CREATE VIRTUAL TABLE");

    let xinfo = load_table_xinfo(conn, db, &target.object_name)?;
    let mut pk_pairs: Vec<(u32, String)> = xinfo
        .iter()
        .filter(|c| c.pk_ordinal > 0)
        .map(|c| (c.pk_ordinal, c.name.clone()))
        .collect();
    pk_pairs.sort_by_key(|(ord, _)| *ord);
    let primary_key_columns: Vec<String> = pk_pairs.into_iter().map(|(_, n)| n).collect();

    let has_autoinc_kw = raw_ddl_upper.contains("AUTOINCREMENT");
    let single_int_pk = primary_key_columns.len() == 1
        && xinfo
            .iter()
            .any(|c| c.pk_ordinal == 1 && c.data_type.trim().eq_ignore_ascii_case("INTEGER"));

    let mut columns = Vec::with_capacity(xinfo.len());
    for (idx, col) in xinfo.iter().enumerate() {
        let is_pk = col.pk_ordinal > 0;
        let is_generated = col.hidden == 2 || col.hidden == 3;
        let is_blob = col.data_type.to_ascii_uppercase().contains("BLOB");
        let is_autoinc = is_pk
            && single_int_pk
            && (has_autoinc_kw || col.data_type.trim().eq_ignore_ascii_case("INTEGER"));
        let edit_mode = if read_only_enforced {
            ColumnEditMode::ReadOnly {
                reason: "当前 SQLite 连接处于只读模式。".to_owned(),
            }
        } else if is_view || is_virtual_table {
            ColumnEditMode::ReadOnly {
                reason: "视图与虚拟表不支持图形行编辑。".to_owned(),
            }
        } else if is_generated {
            ColumnEditMode::ReadOnly {
                reason: "SQLite 生成列（GENERATED ALWAYS AS）不可编辑。".to_owned(),
            }
        } else if is_pk {
            ColumnEditMode::ReadOnly {
                reason: "主键列在既有行上只读，不可直接修改。".to_owned(),
            }
        } else if is_blob {
            ColumnEditMode::NullOnlyWhenNullable {
                reason: "二进制 BLOB 列禁止内联文本编辑，仅允许设为 NULL。".to_owned(),
            }
        } else {
            ColumnEditMode::Editable
        };

        columns.push(ColumnEditInfo {
            meta: ColumnMeta {
                ordinal: u32::try_from(idx).unwrap_or(u32::MAX),
                name: col.name.clone(),
                dialect_type: col.data_type.clone(),
                nullable: !col.not_null && !is_pk,
            },
            is_primary_key: is_pk,
            is_generated,
            is_auto_increment_or_identity: is_autoinc,
            has_default: col.dflt_value.is_some() || is_autoinc,
            edit_mode,
        });
    }

    let (editable, read_only_reason) = if read_only_enforced {
        (
            false,
            Some("当前连接处于只读模式或只读护栏，已禁用图形行编辑。".to_owned()),
        )
    } else if is_view {
        (false, Some("视图对象仅支持只读浏览。".to_owned()))
    } else if is_virtual_table {
        (false, Some("SQLite 虚拟表仅支持只读浏览。".to_owned()))
    } else if primary_key_columns.is_empty() {
        (
            false,
            Some("当前表缺少显式主键，按安全契约禁用图形行编辑（请改用 SQL 编辑器）。".to_owned()),
        )
    } else {
        (true, None)
    };

    let schema_digest = compute_table_schema_digest(target, &primary_key_columns, &columns);
    Ok(TableEditCapability {
        target: target.clone(),
        schema_digest,
        editable,
        read_only_reason,
        primary_key_columns,
        columns,
    })
}

pub(crate) fn capture_table_schema_snapshot(
    conn: &Connection,
    target: &ObjectIdentity,
    server_version: &str,
) -> Result<TableSchemaSnapshot, EngineError> {
    let db = effective_db(&target.database);
    let master = sqlite_master_table(db);

    let (obj_type, raw_ddl_opt): (String, Option<String>) = conn
        .query_row(
            &format!("SELECT type, sql FROM {master} WHERE name = ?1 AND type IN ('table', 'view') LIMIT 1"),
            [target.object_name.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Execute, KnownEffect::None))?;
    let raw_ddl = raw_ddl_opt.unwrap_or_default();
    let raw_upper = raw_ddl.to_ascii_uppercase();

    let xinfo = load_table_xinfo(conn, db, &target.object_name)?;
    let mut columns = Vec::with_capacity(xinfo.len());
    let mut pk_pairs: Vec<(u32, String)> = Vec::new();
    for (idx, col) in xinfo.iter().enumerate() {
        let is_pk = col.pk_ordinal > 0;
        if is_pk {
            pk_pairs.push((col.pk_ordinal, col.name.clone()));
        }
        let gen_kind = match col.hidden {
            2 => Some("VIRTUAL".to_owned()),
            3 => Some("STORED".to_owned()),
            _ => None,
        };
        let extra = if is_pk
            && col.data_type.trim().eq_ignore_ascii_case("INTEGER")
            && raw_upper.contains("AUTOINCREMENT")
        {
            Some("AUTOINCREMENT".to_owned())
        } else {
            None
        };
        columns.push(ColumnSchemaSpec {
            ordinal: u32::try_from(idx).unwrap_or(col.cid),
            name: col.name.clone(),
            data_type: col.data_type.clone(),
            nullable: !col.not_null && !is_pk,
            default_value: parse_sqlite_default(col.dflt_value.as_deref()),
            is_primary_key: is_pk,
            comment: None,
            dialect_meta: DialectColumnMeta::Generic {
                extra,
                generation_expression: None,
                generation_kind: gen_kind,
            },
        });
    }

    let mut indexes = Vec::new();
    if !pk_pairs.is_empty() {
        pk_pairs.sort_by_key(|(o, _)| *o);
        indexes.push(IndexSchemaSpec {
            name: "PRIMARY".to_owned(),
            kind: IndexKind::Primary,
            method: "BTREE".to_owned(),
            key_parts: pk_pairs
                .into_iter()
                .enumerate()
                .map(|(i, (_, col_name))| IndexKeyPart {
                    ordinal: u32::try_from(i).unwrap_or(u32::MAX),
                    column_name: Some(col_name),
                    expression: None,
                    direction: IndexSortDirection::Asc,
                    prefix_length: None,
                    nulls_order: None,
                })
                .collect(),
            include_columns: Vec::new(),
            comment: None,
            dialect_meta: DialectIndexMeta::Generic {
                is_unique: true,
                partial_predicate: None,
            },
        });
    }

    // Secondary & unique indexes via PRAGMA index_list + index_xinfo
    let idx_list_sql = format!(
        "PRAGMA {}.index_list({})",
        quote_pg_ident(db),
        quote_pg_ident(&target.object_name)
    );
    let mut idx_stmt = conn
        .prepare(&idx_list_sql)
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Prepare, KnownEffect::None))?;
    let idx_rows: Vec<(String, bool, String, bool)> = idx_stmt
        .query_map([], |row| {
            let name: String = row.get(1)?;
            let unique: i64 = row.get(2)?;
            let origin: String = row.get(3)?;
            let partial: i64 = row.get(4)?;
            Ok((name, unique != 0, origin, partial != 0))
        })
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Execute, KnownEffect::None))?
        .filter_map(Result::ok)
        .collect();

    for (idx_name, is_unique, origin, is_partial) in idx_rows {
        if origin.eq_ignore_ascii_case("pk") {
            continue;
        }
        let xinfo_sql = format!(
            "PRAGMA {}.index_xinfo({})",
            quote_pg_ident(db),
            quote_pg_ident(&idx_name)
        );
        let mut key_parts = Vec::new();
        if let Ok(mut ks) = conn.prepare(&xinfo_sql)
            && let Ok(mapped) = ks.query_map([], |row| {
                let seqno: i64 = row.get(0)?;
                let cid: i64 = row.get(1)?;
                let col_name: Option<String> = row.get(2)?;
                let desc: i64 = row.get(3)?;
                let is_key: i64 = row.get(5)?;
                Ok((seqno, cid, col_name, desc != 0, is_key != 0))
            })
        {
            for item in mapped.flatten() {
                let (seqno, cid, col_name, desc, is_key) = item;
                if !is_key {
                    continue;
                }
                let (col, expr) = if cid == -2 {
                    (None, Some("<expression>".to_owned()))
                } else {
                    (col_name, None)
                };
                key_parts.push(IndexKeyPart {
                    ordinal: u32::try_from(seqno).unwrap_or(0),
                    column_name: col,
                    expression: expr,
                    direction: if desc {
                        IndexSortDirection::Desc
                    } else {
                        IndexSortDirection::Asc
                    },
                    prefix_length: None,
                    nulls_order: None,
                });
            }
        }
        let partial_predicate = if is_partial {
            conn.query_row(
                &format!("SELECT sql FROM {master} WHERE type = 'index' AND name = ?1 LIMIT 1"),
                [idx_name.as_str()],
                |row| row.get::<_, Option<String>>(0),
            )
            .ok()
            .flatten()
            .and_then(|s| {
                let upper = s.to_ascii_uppercase();
                upper
                    .find(" WHERE ")
                    .map(|pos| s[pos + 7..].trim().to_owned())
            })
        } else {
            None
        };

        indexes.push(IndexSchemaSpec {
            name: idx_name,
            kind: if is_unique {
                IndexKind::Unique
            } else {
                IndexKind::Regular
            },
            method: "BTREE".to_owned(),
            key_parts,
            include_columns: Vec::new(),
            comment: None,
            dialect_meta: DialectIndexMeta::Generic {
                is_unique,
                partial_predicate,
            },
        });
    }

    // Foreign keys via PRAGMA foreign_key_list
    let fk_sql = format!(
        "PRAGMA {}.foreign_key_list({})",
        quote_pg_ident(db),
        quote_pg_ident(&target.object_name)
    );
    let mut fk_groups: BTreeMap<i64, ForeignKeySpec> = BTreeMap::new();
    if let Ok(mut fk_stmt) = conn.prepare(&fk_sql)
        && let Ok(mapped) = fk_stmt.query_map([], |row| {
            let id: i64 = row.get(0)?;
            let ref_table: String = row.get(2)?;
            let from_col: String = row.get(3)?;
            let to_col: Option<String> = row.get(4)?;
            let on_update: String = row.get(5)?;
            let on_delete: String = row.get(6)?;
            Ok((id, ref_table, from_col, to_col, on_update, on_delete))
        })
    {
        for item in mapped.flatten() {
            let (id, ref_table, from_col, to_col, on_update, on_delete) = item;
            let entry = fk_groups.entry(id).or_insert_with(|| ForeignKeySpec {
                name: format!("fk_{}_{id}", target.object_name),
                columns: Vec::new(),
                referenced_schema: None,
                referenced_table: ref_table,
                referenced_columns: Vec::new(),
                on_update,
                on_delete,
            });
            entry.columns.push(from_col);
            if let Some(tc) = to_col {
                entry.referenced_columns.push(tc);
            }
        }
    }
    let foreign_keys: Vec<ForeignKeySpec> = fk_groups.into_values().collect();

    // Triggers
    let mut triggers = Vec::new();
    if let Ok(mut trig_stmt) = conn.prepare(&format!(
        "SELECT name, sql FROM {master} WHERE type = 'trigger' AND tbl_name = ?1 ORDER BY name"
    )) && let Ok(mapped) = trig_stmt.query_map([target.object_name.as_str()], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
    }) {
        for (name, sql_opt) in mapped.flatten() {
            let upper = sql_opt.unwrap_or_default().to_ascii_uppercase();
            let timing = if upper.contains("BEFORE") {
                "BEFORE"
            } else if upper.contains("INSTEAD OF") {
                "INSTEAD OF"
            } else {
                "AFTER"
            };
            let event = if upper.contains("INSERT") {
                "INSERT"
            } else if upper.contains("UPDATE") {
                "UPDATE"
            } else if upper.contains("DELETE") {
                "DELETE"
            } else {
                "UNKNOWN"
            };
            triggers.push(TriggerSummary {
                name,
                timing: timing.to_owned(),
                event: event.to_owned(),
            });
        }
    }

    let check_constraints: Vec<CheckConstraintSpec> = Vec::new();
    let mut flags = Vec::new();
    if raw_upper.contains("WITHOUT ROWID") {
        flags.push("WITHOUT ROWID");
    }
    if raw_upper.contains("STRICT") {
        flags.push("STRICT");
    }
    if obj_type.eq_ignore_ascii_case("view") {
        flags.push("VIEW");
    }
    let summary = if flags.is_empty() {
        None
    } else {
        Some(flags.join(" · "))
    };
    let table_meta = DialectTableMeta::Generic {
        storage_engine: Some("SQLite".to_owned()),
        summary,
    };

    let mut uncovered_items = Vec::new();
    if raw_upper.contains("CHECK") {
        uncovered_items.push(UncoveredSchemaItem {
            category: "check_constraint".to_owned(),
            name: target.object_name.clone(),
            reason: "SQLite CHECK 约束保存在原始 CREATE TABLE DDL 中，请审阅完整 DDL。".to_owned(),
        });
    }

    let schema_digest = compute_schema_snapshot_digest(
        target,
        &columns,
        &indexes,
        &foreign_keys,
        &check_constraints,
        None,
        &table_meta,
    );

    Ok(TableSchemaSnapshot {
        identity: target.clone(),
        engine_kind: EngineKind::Sqlite,
        server_version: server_version.to_owned(),
        snapshot_revision: 1,
        schema_digest,
        captured_at: utc_now_iso8601(),
        comment: None,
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

pub(crate) fn capture_database_schema_snapshot(
    conn: &Connection,
    endpoint: &CompareEndpointIdentity,
    display: &CompareEndpointDisplay,
    scope: &SnapshotScopeKind,
    server_version: &str,
) -> Result<DatabaseSchemaSnapshot, EngineError> {
    let db = effective_db(&endpoint.database);
    let master = sqlite_master_table(db);

    let table_names: Vec<String> = match scope {
        SnapshotScopeKind::SingleTable { table_name, .. } => vec![table_name.clone()],
        SnapshotScopeKind::WholeDatabase | SnapshotScopeKind::SingleSchema { .. } => {
            let mut stmt = conn
                .prepare(&format!(
                    "SELECT name FROM {master} WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name"
                ))
                .map_err(|e| map_sqlite_error(e, ExecutionPhase::Prepare, KnownEffect::None))?;
            stmt.query_map([], |row| row.get::<_, String>(0))
                .map_err(|e| map_sqlite_error(e, ExecutionPhase::Execute, KnownEffect::None))?
                .filter_map(Result::ok)
                .collect()
        }
    };

    let mut tables = Vec::with_capacity(table_names.len());
    for tbl_name in table_names {
        let identity = ObjectIdentity {
            connection_id: endpoint.connection_id.clone(),
            config_revision: endpoint.config_revision,
            account_context: endpoint.account_context.clone(),
            database: db.to_owned(),
            schema: None,
            object_type: ObjectType::Table,
            object_name: tbl_name,
        };
        tables.push(capture_table_schema_snapshot(
            conn,
            &identity,
            server_version,
        )?);
    }

    let mut uncovered_items = Vec::new();
    if let Ok(mut view_stmt) = conn.prepare(&format!(
        "SELECT name FROM {master} WHERE type = 'view' ORDER BY name"
    )) && let Ok(mapped) = view_stmt.query_map([], |r| r.get::<_, String>(0))
    {
        for view_name in mapped.flatten() {
            uncovered_items.push(UncoveredSchemaItem {
                category: "view".to_owned(),
                name: view_name,
                reason: "视图对象未纳入表结构自动迁移范围。".to_owned(),
            });
        }
    }

    let permission_gaps = Vec::new();
    let schema_digest =
        compute_database_schema_digest(endpoint, &tables, &uncovered_items, &permission_gaps);
    Ok(DatabaseSchemaSnapshot {
        schema_v: DATABASE_SCHEMA_SNAPSHOT_V1,
        snapshot_id: new_snapshot_id(),
        endpoint: endpoint.clone(),
        display: display.clone(),
        scope: scope.clone(),
        snapshot_revision: 1,
        schema_digest,
        captured_at: utc_now_iso8601(),
        tables,
        uncovered_items,
        permission_gaps,
    })
}

fn parse_sqlite_default(raw: Option<&str>) -> ColumnDefaultKind {
    let Some(text) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return ColumnDefaultKind::None;
    };
    if text.eq_ignore_ascii_case("NULL") {
        return ColumnDefaultKind::Null;
    }
    if text.starts_with('(') && text.ends_with(')') {
        return ColumnDefaultKind::Expression(text.to_owned());
    }
    let upper = text.to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "CURRENT_TIMESTAMP" | "CURRENT_DATE" | "CURRENT_TIME"
    ) {
        return ColumnDefaultKind::Expression(text.to_owned());
    }
    if text.len() >= 2 && text.starts_with('\'') && text.ends_with('\'') {
        let inner = text[1..text.len() - 1].replace("''", "'");
        return ColumnDefaultKind::Literal(inner);
    }
    ColumnDefaultKind::Literal(text.to_owned())
}

pub(crate) fn utc_now_iso8601() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Civil date conversion (Howard Hinnant algorithm)
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    let second = rem % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
}
