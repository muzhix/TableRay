use std::fmt::Write as _;

use tableray_domain::{
    ColumnDefaultKind, ColumnMeta, DialectColumnMeta, DialectIndexMeta, DialectSqlDumpEmitter,
    DialectTableMeta, EngineError, EngineKind, ErrorCategory, ExecutionPhase, IndexKind,
    IndexSortDirection, KnownEffect, ObjectIdentity, SqlDumpHeaderContext, SqlExportOptions,
    SqlInsertStyle, TableSchemaSnapshot, TypedValue, UncoveredSchemaItem, quote_pg_ident,
    quote_sql_string, validate_sql_identifier,
};

/// PostgreSQL SQL script export & Copy-As emitter (`ADR-0013`, `ADR-0014`).
#[derive(Debug, Default, Clone, Copy)]
pub struct PostgresSqlDumpEmitter;

impl DialectSqlDumpEmitter for PostgresSqlDumpEmitter {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::Postgres
    }

    fn wraps_table_data_in_tx(&self) -> bool {
        false
    }

    fn default_disable_foreign_key_checks(&self) -> bool {
        false
    }

    fn emit_file_header(&self, ctx: &SqlDumpHeaderContext, opts: &SqlExportOptions) -> String {
        let nl = opts.line_ending.as_str();
        let mut out = String::new();
        let _ = write!(out, "-- TableRay SQL Export ({}){nl}", ctx.dialect_label);
        let _ = write!(out, "-- Source: {}{nl}", ctx.source_summary);
        let _ = write!(out, "-- Generated At (UTC): {}{nl}", ctx.generated_at_utc);
        let _ = write!(
            out,
            "-- Consistent Snapshot: {}{nl}",
            if ctx.consistent_snapshot {
                "REPEATABLE READ (READ ONLY)"
            } else {
                "Off"
            }
        );
        if !ctx.uncovered_items.is_empty() {
            let _ = write!(
                out,
                "-- Uncovered Objects ({} — not included in this SQL script):{nl}",
                ctx.uncovered_items.len()
            );
            for item in &ctx.uncovered_items {
                let _ = write!(
                    out,
                    "--   [{}] {}: {}{nl}",
                    item.category, item.name, item.reason
                );
            }
        }
        out.push_str(nl);
        out
    }

    fn emit_session_prologue(&self, opts: &SqlExportOptions) -> String {
        let nl = opts.line_ending.as_str();
        let mut out = String::new();
        let _ = write!(out, "SET standard_conforming_strings = on;{nl}");
        let _ = write!(out, "SET check_function_bodies = false;{nl}");
        if opts.wrap_in_transaction {
            let _ = write!(out, "BEGIN;{nl}");
        }
        out.push_str(nl);
        out
    }

    fn emit_table_ddl(
        &self,
        snapshot: &TableSchemaSnapshot,
        opts: &SqlExportOptions,
    ) -> Result<(String, Vec<UncoveredSchemaItem>), EngineError> {
        let schema_name = snapshot.identity.schema.as_deref().unwrap_or("public");
        validate_sql_identifier(schema_name, "schema")?;
        validate_sql_identifier(&snapshot.identity.object_name, "table")?;

        let nl = opts.line_ending.as_str();
        let qualified = format!(
            "{}.{}",
            quote_pg_ident(schema_name),
            quote_pg_ident(&snapshot.identity.object_name)
        );
        let mut uncovered = snapshot.uncovered_items.clone();
        for trig in &snapshot.triggers {
            uncovered.push(UncoveredSchemaItem {
                category: "trigger".to_owned(),
                name: format!(
                    "{}.{}.{}",
                    schema_name, snapshot.identity.object_name, trig.name
                ),
                reason: "触发器定义未包含在表 SQL 导出脚本中。".to_owned(),
            });
        }
        if let DialectTableMeta::Postgres {
            has_rls,
            is_partitioned,
            ..
        } = &snapshot.table_meta
        {
            if *has_rls {
                uncovered.push(UncoveredSchemaItem {
                    category: "rls".to_owned(),
                    name: format!("{}.{}", schema_name, snapshot.identity.object_name),
                    reason: "行级安全策略（RLS）未包含在表 SQL 导出脚本中。".to_owned(),
                });
            }
            if *is_partitioned {
                uncovered.push(UncoveredSchemaItem {
                    category: "partition".to_owned(),
                    name: format!("{}.{}", schema_name, snapshot.identity.object_name),
                    reason: "分区子表定义未包含在表 SQL 导出脚本中。".to_owned(),
                });
            }
        }

        let mut ddl = String::new();
        if opts.include_drop_table {
            let cascade = if opts.drop_cascade { " CASCADE" } else { "" };
            let _ = write!(ddl, "DROP TABLE IF EXISTS {qualified}{cascade};{nl}");
        }

        let use_raw = opts.include_indexes_and_constraints && !snapshot.raw_ddl.trim().is_empty();
        if use_raw {
            let trimmed = snapshot.raw_ddl.trim();
            let normalized_nl = if nl == "\r\n" {
                trimmed.replace("\r\n", "\n").replace('\n', "\r\n")
            } else {
                trimmed.replace("\r\n", "\n")
            };
            ddl.push_str(&normalized_nl);
            if !trimmed.ends_with(';') {
                ddl.push(';');
            }
            ddl.push_str(nl);
        } else {
            let built = build_pg_create_table_ddl(schema_name, snapshot, opts)?;
            ddl.push_str(&built);
            ddl.push_str(nl);
        }

        Ok((ddl, uncovered))
    }

    fn format_typed_value_literal(
        &self,
        value: &TypedValue,
        column: &ColumnMeta,
    ) -> Result<String, EngineError> {
        match value {
            TypedValue::Null | TypedValue::DbDefault => Ok("NULL".to_owned()),
            TypedValue::EmptyString => Ok("''".to_owned()),
            TypedValue::Int64(v) => Ok(v.to_string()),
            TypedValue::UInt64(v) => Ok(v.to_string()),
            TypedValue::Decimal { raw, .. } => {
                if is_valid_pg_number_literal(raw) {
                    Ok(raw.clone())
                } else {
                    Ok(format!("{}::numeric", quote_sql_string(raw)))
                }
            }
            TypedValue::Text(s) => {
                if s.contains('\0') {
                    return Err(EngineError::new(
                        ErrorCategory::Constraint,
                        ExecutionPhase::Stream,
                        KnownEffect::None,
                        false,
                        format!(
                            "列 `{}` 包含 NUL (0x00) 字节，PostgreSQL 文本字面量不支持 NUL。",
                            column.name
                        ),
                        "请检查二进制列类型或改用 JSON/CSV 导出。",
                    ));
                }
                let ty = column.dialect_type.trim().to_ascii_lowercase();
                if ty == "bool" || ty == "boolean" {
                    if s.eq_ignore_ascii_case("true") || s == "t" {
                        return Ok("TRUE".to_owned());
                    }
                    if s.eq_ignore_ascii_case("false") || s == "f" {
                        return Ok("FALSE".to_owned());
                    }
                }
                Ok(quote_sql_string(s))
            }
            TypedValue::Temporal { raw, .. } => Ok(quote_sql_string(raw)),
            TypedValue::Blob { bytes, .. }
            | TypedValue::Unknown {
                raw_bytes: bytes, ..
            } => {
                let mut hex = String::with_capacity(11 + bytes.len() * 2);
                hex.push_str("'\\x");
                for b in bytes {
                    let _ = write!(&mut hex, "{b:02x}");
                }
                hex.push_str("'::bytea");
                Ok(hex)
            }
            TypedValue::Unloaded { byte_len, .. } => Err(EngineError::new(
                ErrorCategory::Constraint,
                ExecutionPhase::Stream,
                KnownEffect::None,
                false,
                format!("检测到未加载的超长字段（{byte_len} 字节），禁止将截断预览写入 SQL。"),
                "请通过完整表导出或允许引擎回读完整原始值后重试。",
            )),
        }
    }

    fn emit_insert_prefix(
        &self,
        target: &ObjectIdentity,
        columns: &[ColumnMeta],
        opts: &SqlExportOptions,
    ) -> Result<String, EngineError> {
        let table_ref = format_pg_table_ref(target, opts.override_target_table_name.as_deref())?;
        let mut out = format!("INSERT INTO {table_ref}");
        if opts.include_column_names {
            let mut quoted_cols = Vec::with_capacity(columns.len());
            for col in columns {
                validate_sql_identifier(&col.name, "column")?;
                quoted_cols.push(quote_pg_ident(&col.name));
            }
            out.push_str(" (");
            out.push_str(&quoted_cols.join(", "));
            out.push(')');
        }
        out.push_str(" VALUES ");
        Ok(out)
    }

    fn emit_insert_suffix(&self, opts: &SqlExportOptions) -> &'static str {
        match opts.insert_style {
            SqlInsertStyle::InsertIgnore { .. } => " ON CONFLICT DO NOTHING;",
            SqlInsertStyle::SingleRow | SqlInsertStyle::Extended { .. } => ";",
        }
    }

    fn emit_table_post_data(
        &self,
        snapshot: &TableSchemaSnapshot,
        opts: &SqlExportOptions,
    ) -> String {
        if !opts.sync_auto_increment_or_sequence {
            return String::new();
        }
        let nl = opts.line_ending.as_str();
        let schema_name = snapshot.identity.schema.as_deref().unwrap_or("public");
        let qualified = format!(
            "{}.{}",
            quote_pg_ident(schema_name),
            quote_pg_ident(&snapshot.identity.object_name)
        );
        let mut out = String::new();
        for col in &snapshot.columns {
            let is_identity = matches!(
                &col.dialect_meta,
                DialectColumnMeta::Postgres {
                    identity: Some(_),
                    ..
                }
            );
            let is_serial_default = matches!(
                &col.default_value,
                ColumnDefaultKind::Expression(expr) | ColumnDefaultKind::Literal(expr)
                    if expr.to_ascii_lowercase().contains("nextval(")
            );
            if is_identity || is_serial_default {
                let q_col = quote_pg_ident(&col.name);
                let _ = write!(
                    out,
                    "SELECT setval(pg_get_serial_sequence({}, {}), COALESCE((SELECT MAX({q_col}) FROM {qualified}), 1), (SELECT MAX({q_col}) FROM {qualified}) IS NOT NULL);{nl}",
                    quote_sql_string(&qualified),
                    quote_sql_string(&col.name),
                );
            }
        }
        out
    }

    fn emit_session_epilogue(&self, opts: &SqlExportOptions) -> String {
        let nl = opts.line_ending.as_str();
        if opts.wrap_in_transaction {
            format!("COMMIT;{nl}")
        } else {
            String::new()
        }
    }

    fn emit_copy_update_statement(
        &self,
        target: &ObjectIdentity,
        pk_columns: &[ColumnMeta],
        pk_values: &[TypedValue],
        columns: &[ColumnMeta],
        values: &[TypedValue],
    ) -> Result<String, EngineError> {
        if pk_columns.is_empty() || pk_columns.len() != pk_values.len() {
            return Err(EngineError::new(
                ErrorCategory::Constraint,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                "生成 SQL UPDATE 语句需要完整的主键列与主键值。",
                "该表缺少主键或当前为查询结果，请改用 SQL INSERT 或其他复制格式。",
            ));
        }
        let table_ref = format_pg_table_ref(target, None)?;

        let mut set_parts = Vec::new();
        for (col, val) in columns.iter().zip(values.iter()) {
            let is_pk = pk_columns.iter().any(|pk| pk.name == col.name);
            if is_pk && columns.len() > pk_columns.len() {
                continue;
            }
            validate_sql_identifier(&col.name, "column")?;
            let lit = self.format_typed_value_literal(val, col)?;
            set_parts.push(format!("{} = {lit}", quote_pg_ident(&col.name)));
        }

        let mut where_parts = Vec::with_capacity(pk_columns.len());
        for (pk_col, pk_val) in pk_columns.iter().zip(pk_values.iter()) {
            validate_sql_identifier(&pk_col.name, "primary key column")?;
            if matches!(pk_val, TypedValue::Null) {
                where_parts.push(format!("{} IS NULL", quote_pg_ident(&pk_col.name)));
            } else {
                let lit = self.format_typed_value_literal(pk_val, pk_col)?;
                where_parts.push(format!("{} = {lit}", quote_pg_ident(&pk_col.name)));
            }
        }

        Ok(format!(
            "UPDATE {table_ref} SET {} WHERE {};",
            set_parts.join(", "),
            where_parts.join(" AND ")
        ))
    }

    fn consistent_snapshot_begin_sql(&self) -> &'static [&'static str] {
        &["BEGIN TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY"]
    }

    fn consistent_snapshot_end_sql(&self) -> &'static str {
        "COMMIT"
    }
}

fn format_pg_table_ref(
    target: &ObjectIdentity,
    override_name: Option<&str>,
) -> Result<String, EngineError> {
    if let Some(name) = override_name.filter(|s| !s.trim().is_empty()) {
        validate_sql_identifier(name, "table")?;
        return Ok(quote_pg_ident(name));
    }
    validate_sql_identifier(&target.object_name, "table")?;
    let schema = target.schema.as_deref().unwrap_or("public");
    validate_sql_identifier(schema, "schema")?;
    Ok(format!(
        "{}.{}",
        quote_pg_ident(schema),
        quote_pg_ident(&target.object_name)
    ))
}

fn build_pg_create_table_ddl(
    schema_name: &str,
    snapshot: &TableSchemaSnapshot,
    opts: &SqlExportOptions,
) -> Result<String, EngineError> {
    let nl = opts.line_ending.as_str();
    let qualified = format!(
        "{}.{}",
        quote_pg_ident(schema_name),
        quote_pg_ident(&snapshot.identity.object_name)
    );
    let mut lines = Vec::new();
    for col in &snapshot.columns {
        validate_sql_identifier(&col.name, "column")?;
        let mut def = format!("    {} {}", quote_pg_ident(&col.name), col.data_type);
        if let DialectColumnMeta::Postgres {
            collation,
            identity,
            generation_expression,
            ..
        } = &col.dialect_meta
        {
            if let Some(co) = collation
                .as_deref()
                .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("default"))
            {
                let _ = write!(def, " COLLATE {}", quote_pg_ident(co));
            }
            if let Some(id_kind) = identity {
                let _ = write!(def, " GENERATED {id_kind} AS IDENTITY");
            } else if let Some(gen_expr) = generation_expression {
                let _ = write!(def, " GENERATED ALWAYS AS ({gen_expr}) STORED");
            }
        }
        if !col.nullable {
            def.push_str(" NOT NULL");
        }
        match &col.default_value {
            ColumnDefaultKind::None => {}
            ColumnDefaultKind::Null => def.push_str(" DEFAULT NULL"),
            ColumnDefaultKind::Literal(v) | ColumnDefaultKind::Expression(v) => {
                let _ = write!(def, " DEFAULT {v}");
            }
        }
        lines.push(def);
    }

    if let Some(pk) = snapshot
        .indexes
        .iter()
        .find(|i| i.kind == IndexKind::Primary)
    {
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

    if opts.include_indexes_and_constraints {
        for chk in &snapshot.check_constraints {
            lines.push(format!(
                "    CONSTRAINT {} {}",
                quote_pg_ident(&chk.name),
                chk.expression
            ));
        }
        for fk in &snapshot.foreign_keys {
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
    }

    let join_sep = format!(",{nl}");
    let mut ddl = format!(
        "CREATE TABLE {qualified} ({nl}{}{nl});",
        lines.join(&join_sep)
    );

    if opts.include_indexes_and_constraints {
        for idx in &snapshot.indexes {
            if idx.kind == IndexKind::Primary {
                continue;
            }
            let unique = if idx.kind == IndexKind::Unique {
                "UNIQUE "
            } else {
                ""
            };
            let method = if idx.method.trim().is_empty() {
                "btree"
            } else {
                idx.method.trim()
            };
            let parts: Vec<String> = idx
                .key_parts
                .iter()
                .filter_map(|kp| {
                    let base = if let Some(c) = &kp.column_name {
                        quote_pg_ident(c)
                    } else if let Some(expr) = &kp.expression {
                        format!("({expr})")
                    } else {
                        return None;
                    };
                    let mut s = base;
                    if kp.direction == IndexSortDirection::Desc {
                        s.push_str(" DESC");
                    }
                    if let Some(nulls) = &kp.nulls_order {
                        let _ = write!(s, " NULLS {nulls}");
                    }
                    Some(s)
                })
                .collect();
            if !parts.is_empty() {
                let _ = write!(
                    ddl,
                    "{nl}CREATE {unique}INDEX {} ON {qualified} USING {method} ({})",
                    quote_pg_ident(&idx.name),
                    parts.join(", ")
                );
                if !idx.include_columns.is_empty() {
                    let inc: Vec<String> = idx
                        .include_columns
                        .iter()
                        .map(|c| quote_pg_ident(c))
                        .collect();
                    let _ = write!(ddl, " INCLUDE ({})", inc.join(", "));
                }
                if let DialectIndexMeta::Postgres {
                    partial_predicate: Some(pred),
                    ..
                } = &idx.dialect_meta
                {
                    let _ = write!(ddl, " WHERE ({pred})");
                }
                ddl.push(';');
            }
        }
        if let Some(comment) = snapshot.comment.as_deref().filter(|s| !s.is_empty()) {
            let _ = write!(
                ddl,
                "{nl}COMMENT ON TABLE {qualified} IS {};",
                quote_sql_string(comment)
            );
        }
        for col in &snapshot.columns {
            if let Some(comment) = col.comment.as_deref().filter(|s| !s.is_empty()) {
                let _ = write!(
                    ddl,
                    "{nl}COMMENT ON COLUMN {qualified}.{} IS {};",
                    quote_pg_ident(&col.name),
                    quote_sql_string(comment)
                );
            }
        }
    }

    Ok(ddl)
}

fn is_valid_pg_number_literal(raw: &str) -> bool {
    let s = raw.trim();
    if s.is_empty() {
        return false;
    }
    let bytes = s.as_bytes();
    let mut i = 0;
    if matches!(bytes[i], b'+' | b'-') {
        i += 1;
    }
    let mut digits = 0_usize;
    let mut dot_seen = false;
    while i < bytes.len() {
        match bytes[i] {
            b'0'..=b'9' => {
                digits += 1;
                i += 1;
            }
            b'.' if !dot_seen => {
                dot_seen = true;
                i += 1;
            }
            b'e' | b'E' if digits > 0 => {
                i += 1;
                if i < bytes.len() && matches!(bytes[i], b'+' | b'-') {
                    i += 1;
                }
                let exp_start = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                return i == bytes.len() && i > exp_start;
            }
            _ => return false,
        }
    }
    digits > 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use tableray_domain::{ConnectionId, ObjectType};

    fn sample_target() -> ObjectIdentity {
        ObjectIdentity {
            connection_id: ConnectionId("conn_pg".to_owned()),
            config_revision: 1,
            account_context: "postgres@localhost".to_owned(),
            database: "sales".to_owned(),
            schema: Some("public".to_owned()),
            object_type: ObjectType::Table,
            object_name: "orders".to_owned(),
        }
    }

    #[test]
    fn formats_pg_literals_including_backslash_bytea_bool_and_nan() {
        let emitter = PostgresSqlDumpEmitter;
        let text_col = ColumnMeta {
            ordinal: 0,
            name: "note".to_owned(),
            dialect_type: "text".to_owned(),
            nullable: true,
        };
        let bool_col = ColumnMeta {
            ordinal: 1,
            name: "active".to_owned(),
            dialect_type: "boolean".to_owned(),
            nullable: false,
        };
        assert_eq!(
            emitter
                .format_typed_value_literal(&TypedValue::Text("a'b\\c".to_owned()), &text_col)
                .unwrap(),
            "'a''b\\c'"
        );
        assert_eq!(
            emitter
                .format_typed_value_literal(&TypedValue::Text("true".to_owned()), &bool_col)
                .unwrap(),
            "TRUE"
        );
        assert_eq!(
            emitter
                .format_typed_value_literal(
                    &TypedValue::Decimal {
                        raw: "NaN".to_owned(),
                        scale: 0
                    },
                    &text_col
                )
                .unwrap(),
            "'NaN'::numeric"
        );
        assert_eq!(
            emitter
                .format_typed_value_literal(
                    &TypedValue::Blob {
                        bytes: vec![0xca, 0xfe],
                        total_len: 2
                    },
                    &text_col
                )
                .unwrap(),
            "'\\xcafe'::bytea"
        );
        assert!(
            emitter
                .format_typed_value_literal(&TypedValue::Text("bad\0nul".to_owned()), &text_col)
                .is_err()
        );
    }

    #[test]
    fn emits_pg_insert_ignore_and_update() {
        let emitter = PostgresSqlDumpEmitter;
        let opts = SqlExportOptions {
            insert_style: SqlInsertStyle::InsertIgnore {
                max_rows_per_stmt: 100,
                max_bytes_per_stmt: 65536,
            },
            ..SqlExportOptions::quick_dump(
                EngineKind::Postgres,
                tableray_domain::SqlDumpContent::DataOnly,
            )
        };
        let pk_col = ColumnMeta {
            ordinal: 0,
            name: "id".to_owned(),
            dialect_type: "bigint".to_owned(),
            nullable: false,
        };
        let note_col = ColumnMeta {
            ordinal: 1,
            name: "note".to_owned(),
            dialect_type: "text".to_owned(),
            nullable: true,
        };
        assert_eq!(
            emitter
                .emit_insert_prefix(&sample_target(), &[pk_col.clone(), note_col.clone()], &opts)
                .unwrap(),
            "INSERT INTO \"public\".\"orders\" (\"id\", \"note\") VALUES "
        );
        assert_eq!(
            emitter.emit_insert_suffix(&opts),
            " ON CONFLICT DO NOTHING;"
        );

        let upd = emitter
            .emit_copy_update_statement(
                &sample_target(),
                std::slice::from_ref(&pk_col),
                &[TypedValue::Int64(7)],
                &[pk_col.clone(), note_col],
                &[TypedValue::Int64(7), TypedValue::EmptyString],
            )
            .unwrap();
        assert_eq!(
            upd,
            "UPDATE \"public\".\"orders\" SET \"note\" = '' WHERE \"id\" = 7;"
        );
    }
}
