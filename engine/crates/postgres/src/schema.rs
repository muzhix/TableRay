use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use tableray_domain::{
    CheckConstraintSpec, ColumnDefaultKind, ColumnSchemaSpec, Dialect, DialectColumnMeta,
    DialectIndexMeta, DialectTableMeta, EngineError, ErrorCategory, ExecutionPhase, ForeignKeySpec,
    IndexKeyPart, IndexKind, IndexSchemaSpec, IndexSortDirection, KnownEffect, ObjectIdentity,
    TableSchemaSnapshot, TriggerSummary, UncoveredSchemaItem, compute_schema_snapshot_digest,
    validate_sql_identifier,
};
use tokio_postgres::Client;

use crate::session::{map_pg_error, quote_pg_ident};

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
) -> Result<TableSchemaSnapshot, EngineError> {
    let schema_name = target.schema.as_deref().unwrap_or("public");
    validate_sql_identifier(schema_name, "schema")?;
    validate_sql_identifier(&target.object_name, "table")?;

    let version: String = client
        .query_one("SELECT current_setting('server_version')", &[])
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?
        .get(0);

    // 1. Table-level metadata
    let table_row = client
        .query_opt(
            "SELECT c.oid, c.relkind::text, c.relrowsecurity,
                    COALESCE(ts.spcname, '') AS tablespace_name,
                    pg_catalog.obj_description(c.oid, 'pg_class') AS table_comment
             FROM pg_catalog.pg_class c
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
             LEFT JOIN pg_catalog.pg_tablespace ts ON ts.oid = c.reltablespace
             WHERE n.nspname = $1 AND c.relname = $2
               AND c.relkind IN ('r', 'p', 'f', 'v', 'm')
             LIMIT 1",
            &[&schema_name, &target.object_name],
        )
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

    // 2. Column definitions
    let col_rows = client
        .query(
            "SELECT a.attnum, a.attname,
                    pg_catalog.format_type(a.atttypid, a.atttypmod) AS formatted_type,
                    a.attnotnull,
                    pg_catalog.pg_get_expr(d.adbin, d.adrelid) AS default_expr,
                    a.attidentity::text,
                    a.attgenerated::text,
                    a.attstorage::text,
                    co.collname,
                    pg_catalog.col_description(a.attrelid, a.attnum) AS col_comment
             FROM pg_catalog.pg_attribute a
             LEFT JOIN pg_catalog.pg_attrdef d
               ON d.adrelid = a.attrelid AND d.adnum = a.attnum
             LEFT JOIN pg_catalog.pg_collation co
               ON co.oid = a.attcollation AND a.attcollation <> 0
             WHERE a.attrelid = $1 AND a.attnum > 0 AND NOT a.attisdropped
             ORDER BY a.attnum ASC",
            &[&table_oid],
        )
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    let mut columns = Vec::with_capacity(col_rows.len());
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
        let is_generated = attgenerated == "s";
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

    // 3. Indexes
    let idx_rows = client
        .query(
            "SELECT ix.indexrelid, ic.relname, ix.indisprimary, ix.indisunique, ix.indisvalid,
                    am.amname, ix.indnatts, ix.indnkeyatts,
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
             ORDER BY ix.indisprimary DESC, ic.relname ASC",
            &[&table_oid],
        )
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    let mut indexes = Vec::with_capacity(idx_rows.len());
    let mut index_defs_for_ddl: Vec<String> = Vec::new();
    let mut uncovered_items: Vec<UncoveredSchemaItem> = Vec::new();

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
            let nulls_order = if (opt & 2) != 0 {
                Some("FIRST".to_owned())
            } else {
                None
            };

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
        dialect: Dialect::Postgres17,
        dialect_version: version,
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

fn classify_pg_default(expr: &str) -> ColumnDefaultKind {
    let trimmed = expr.trim();
    if trimmed.eq_ignore_ascii_case("null") || trimmed.to_ascii_uppercase().starts_with("NULL::") {
        return ColumnDefaultKind::Null;
    }
    if trimmed.starts_with('\'') && !trimmed.contains('(') {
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
