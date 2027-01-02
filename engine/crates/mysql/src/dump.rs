use std::fmt::Write as _;

use tableray_domain::{
    ColumnDefaultKind, ColumnMeta, DialectColumnMeta, DialectIndexMeta, DialectSqlDumpEmitter,
    DialectTableMeta, EngineError, EngineKind, ErrorCategory, ExecutionPhase, IndexKind,
    IndexSortDirection, KnownEffect, ObjectIdentity, SqlDumpContent, SqlDumpHeaderContext,
    SqlExportOptions, SqlInsertStyle, TableSchemaSnapshot, TypedValue, UncoveredSchemaItem,
    format_column_default_clause, quote_mysql_ident, quote_sql_string, validate_sql_identifier,
};

/// MySQL SQL script export & Copy-As emitter (`ADR-0013`, `ADR-0014`).
#[derive(Debug, Default, Clone, Copy)]
pub struct MySqlSqlDumpEmitter;

impl DialectSqlDumpEmitter for MySqlSqlDumpEmitter {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::MySql
    }

    fn wraps_table_data_in_tx(&self) -> bool {
        true
    }

    fn default_disable_foreign_key_checks(&self) -> bool {
        true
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
        let _ = write!(out, "SET NAMES utf8mb4;{nl}");
        if opts.disable_foreign_key_checks {
            let _ = write!(
                out,
                "SET @OLD_FOREIGN_KEY_CHECKS=@@FOREIGN_KEY_CHECKS, FOREIGN_KEY_CHECKS=0;{nl}"
            );
        }
        if opts.wrap_in_transaction && opts.content == SqlDumpContent::DataOnly {
            let _ = write!(out, "START TRANSACTION;{nl}");
        }
        out.push_str(nl);
        out
    }

    fn emit_table_ddl(
        &self,
        snapshot: &TableSchemaSnapshot,
        opts: &SqlExportOptions,
    ) -> Result<(String, Vec<UncoveredSchemaItem>), EngineError> {
        validate_sql_identifier(&snapshot.identity.object_name, "table")?;
        let nl = opts.line_ending.as_str();
        let mut uncovered = snapshot.uncovered_items.clone();
        for trig in &snapshot.triggers {
            uncovered.push(UncoveredSchemaItem {
                category: "trigger".to_owned(),
                name: format!("{}.{}", snapshot.identity.object_name, trig.name),
                reason: "触发器定义未包含在表 SQL 导出脚本中。".to_owned(),
            });
        }

        let mut ddl = String::new();
        let tbl_ident = quote_mysql_ident(&snapshot.identity.object_name);
        if opts.include_drop_table {
            let _ = write!(ddl, "DROP TABLE IF EXISTS {tbl_ident};{nl}");
        }

        // Prefer MySQL's authoritative SHOW CREATE TABLE when full DDL + AUTO_INCREMENT are requested.
        let use_raw = opts.include_indexes_and_constraints
            && opts.sync_auto_increment_or_sequence
            && !snapshot.raw_ddl.trim().is_empty();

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
            let built = build_mysql_create_table_ddl(snapshot, opts, &mut uncovered)?;
            ddl.push_str(&built);
            ddl.push_str(nl);
        }

        Ok((ddl, uncovered))
    }

    fn format_typed_value_literal(
        &self,
        value: &TypedValue,
        _column: &ColumnMeta,
    ) -> Result<String, EngineError> {
        match value {
            TypedValue::Null | TypedValue::DbDefault => Ok("NULL".to_owned()),
            TypedValue::EmptyString => Ok("''".to_owned()),
            TypedValue::Int64(v) => Ok(v.to_string()),
            TypedValue::UInt64(v) => Ok(v.to_string()),
            TypedValue::Decimal { raw, .. } => {
                if is_valid_sql_number_literal(raw) {
                    Ok(raw.clone())
                } else {
                    Ok(quote_mysql_string(raw))
                }
            }
            TypedValue::Text(s) | TypedValue::Temporal { raw: s, .. } => Ok(quote_mysql_string(s)),
            TypedValue::Blob { bytes, .. }
            | TypedValue::Unknown {
                raw_bytes: bytes, ..
            } => {
                let mut hex = String::with_capacity(3 + bytes.len() * 2);
                hex.push_str("X'");
                for b in bytes {
                    let _ = write!(&mut hex, "{b:02X}");
                }
                hex.push('\'');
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
        let table_name = opts
            .override_target_table_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&target.object_name);
        validate_sql_identifier(table_name, "table")?;

        let verb = match opts.insert_style {
            SqlInsertStyle::InsertIgnore { .. } => "INSERT IGNORE INTO",
            SqlInsertStyle::SingleRow | SqlInsertStyle::Extended { .. } => "INSERT INTO",
        };
        let mut out = format!("{verb} {}", quote_mysql_ident(table_name));
        if opts.include_column_names {
            let mut quoted_cols = Vec::with_capacity(columns.len());
            for col in columns {
                validate_sql_identifier(&col.name, "column")?;
                quoted_cols.push(quote_mysql_ident(&col.name));
            }
            out.push_str(" (");
            out.push_str(&quoted_cols.join(", "));
            out.push(')');
        }
        out.push_str(" VALUES ");
        Ok(out)
    }

    fn emit_insert_suffix(&self, _opts: &SqlExportOptions) -> &'static str {
        ";"
    }

    fn emit_table_post_data(
        &self,
        _snapshot: &TableSchemaSnapshot,
        _opts: &SqlExportOptions,
    ) -> String {
        String::new()
    }

    fn emit_session_epilogue(&self, opts: &SqlExportOptions) -> String {
        let nl = opts.line_ending.as_str();
        let mut out = String::new();
        if opts.wrap_in_transaction && opts.content == SqlDumpContent::DataOnly {
            let _ = write!(out, "COMMIT;{nl}");
        }
        if opts.disable_foreign_key_checks {
            let _ = write!(out, "SET FOREIGN_KEY_CHECKS=@OLD_FOREIGN_KEY_CHECKS;{nl}");
        }
        out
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
        validate_sql_identifier(&target.object_name, "table")?;

        let mut set_parts = Vec::new();
        for (col, val) in columns.iter().zip(values.iter()) {
            let is_pk = pk_columns.iter().any(|pk| pk.name == col.name);
            if is_pk && columns.len() > pk_columns.len() {
                continue;
            }
            validate_sql_identifier(&col.name, "column")?;
            let lit = self.format_typed_value_literal(val, col)?;
            set_parts.push(format!("{} = {lit}", quote_mysql_ident(&col.name)));
        }

        let mut where_parts = Vec::with_capacity(pk_columns.len());
        for (pk_col, pk_val) in pk_columns.iter().zip(pk_values.iter()) {
            validate_sql_identifier(&pk_col.name, "primary key column")?;
            if matches!(pk_val, TypedValue::Null) {
                where_parts.push(format!("{} IS NULL", quote_mysql_ident(&pk_col.name)));
            } else {
                let lit = self.format_typed_value_literal(pk_val, pk_col)?;
                where_parts.push(format!("{} = {lit}", quote_mysql_ident(&pk_col.name)));
            }
        }

        Ok(format!(
            "UPDATE {} SET {} WHERE {};",
            quote_mysql_ident(&target.object_name),
            set_parts.join(", "),
            where_parts.join(" AND ")
        ))
    }

    fn consistent_snapshot_begin_sql(&self) -> &'static [&'static str] {
        &[
            "SET SESSION TRANSACTION ISOLATION LEVEL REPEATABLE READ",
            "START TRANSACTION WITH CONSISTENT SNAPSHOT, READ ONLY",
        ]
    }

    fn consistent_snapshot_end_sql(&self) -> &'static str {
        "COMMIT"
    }
}

fn build_mysql_create_table_ddl(
    snapshot: &TableSchemaSnapshot,
    opts: &SqlExportOptions,
    uncovered: &mut Vec<UncoveredSchemaItem>,
) -> Result<String, EngineError> {
    let nl = opts.line_ending.as_str();
    let tbl_ident = quote_mysql_ident(&snapshot.identity.object_name);
    let mut lines = Vec::new();

    for col in &snapshot.columns {
        validate_sql_identifier(&col.name, "column")?;
        let mut def = format!("  {} {}", quote_mysql_ident(&col.name), col.data_type);
        if let DialectColumnMeta::MySql {
            charset,
            collation,
            auto_increment,
            on_update_expression,
            generation_expression,
            generation_kind,
            ..
        } = &col.dialect_meta
        {
            if let Some(cs) = charset.as_deref().filter(|s| !s.is_empty()) {
                let _ = write!(def, " CHARACTER SET {cs}");
            }
            if let Some(co) = collation.as_deref().filter(|s| !s.is_empty()) {
                let _ = write!(def, " COLLATE {co}");
            }
            if let Some(expr) = generation_expression {
                let kind = generation_kind.as_deref().unwrap_or("VIRTUAL");
                let _ = write!(def, " GENERATED ALWAYS AS ({expr}) {kind}");
            } else {
                if !col.nullable {
                    def.push_str(" NOT NULL");
                }
                let clause = format_column_default_clause(
                    EngineKind::MySql,
                    &col.data_type,
                    &col.default_value,
                );
                if !clause.is_empty() {
                    let _ = write!(def, " {clause}");
                }
                if *auto_increment {
                    def.push_str(" AUTO_INCREMENT");
                }
                if let Some(on_upd) = on_update_expression.as_deref().filter(|s| !s.is_empty()) {
                    let _ = write!(def, " ON UPDATE {on_upd}");
                }
            }
        } else {
            if !col.nullable {
                def.push_str(" NOT NULL");
            }
            if !matches!(col.default_value, ColumnDefaultKind::None) {
                let clause = format_column_default_clause(
                    EngineKind::MySql,
                    &col.data_type,
                    &col.default_value,
                );
                if !clause.is_empty() {
                    let _ = write!(def, " {clause}");
                }
            }
        }
        if opts.include_indexes_and_constraints
            && let Some(comment) = col.comment.as_deref().filter(|s| !s.is_empty())
        {
            let _ = write!(def, " COMMENT {}", quote_sql_string(comment));
        }
        lines.push(def);
    }

    if let Some(pk) = snapshot
        .indexes
        .iter()
        .find(|i| i.kind == IndexKind::Primary)
    {
        let pk_parts: Vec<String> = pk
            .key_parts
            .iter()
            .filter_map(|kp| kp.column_name.as_deref().map(quote_mysql_ident))
            .collect();
        if !pk_parts.is_empty() {
            lines.push(format!("  PRIMARY KEY ({})", pk_parts.join(", ")));
        }
    }

    if opts.include_indexes_and_constraints {
        for idx in &snapshot.indexes {
            if idx.kind == IndexKind::Primary {
                continue;
            }
            let prefix = match idx.kind {
                IndexKind::Unique => "UNIQUE KEY",
                IndexKind::Fulltext => "FULLTEXT KEY",
                IndexKind::Spatial => "SPATIAL KEY",
                IndexKind::Regular | IndexKind::Primary => "KEY",
            };
            let parts: Vec<String> = idx
                .key_parts
                .iter()
                .filter_map(|kp| {
                    let base = if let Some(col_name) = &kp.column_name {
                        let mut s = quote_mysql_ident(col_name);
                        if let Some(len) = kp.prefix_length {
                            let _ = write!(s, "({len})");
                        }
                        s
                    } else if let Some(expr) = &kp.expression {
                        format!("({expr})")
                    } else {
                        return None;
                    };
                    if kp.direction == IndexSortDirection::Desc {
                        Some(format!("{base} DESC"))
                    } else {
                        Some(base)
                    }
                })
                .collect();
            if !parts.is_empty() {
                let mut line = format!(
                    "  {prefix} {} ({})",
                    quote_mysql_ident(&idx.name),
                    parts.join(", ")
                );
                if let DialectIndexMeta::MySql { is_visible: false } = idx.dialect_meta {
                    line.push_str(" /*!80000 INVISIBLE */");
                }
                lines.push(line);
            }
        }

        for fk in &snapshot.foreign_keys {
            let cols: Vec<String> = fk.columns.iter().map(|c| quote_mysql_ident(c)).collect();
            let ref_cols: Vec<String> = fk
                .referenced_columns
                .iter()
                .map(|c| quote_mysql_ident(c))
                .collect();
            lines.push(format!(
                "  CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({}) ON DELETE {} ON UPDATE {}",
                quote_mysql_ident(&fk.name),
                cols.join(", "),
                quote_mysql_ident(&fk.referenced_table),
                ref_cols.join(", "),
                fk.on_delete,
                fk.on_update
            ));
        }

        for chk in &snapshot.check_constraints {
            lines.push(format!(
                "  CONSTRAINT {} CHECK ({})",
                quote_mysql_ident(&chk.name),
                chk.expression
            ));
        }
    }

    let mut table_opts = Vec::new();
    if let DialectTableMeta::MySql {
        engine,
        charset,
        collation,
        row_format,
        auto_increment,
        is_partitioned,
    } = &snapshot.table_meta
    {
        if *is_partitioned {
            uncovered.push(UncoveredSchemaItem {
                category: "partition".to_owned(),
                name: snapshot.identity.object_name.clone(),
                reason: "精简结构重建未包含分区子句，请保留默认索引与约束选项以输出完整 SHOW CREATE TABLE。".to_owned(),
            });
        }
        if let Some(eng) = engine.as_deref().filter(|s| !s.is_empty()) {
            table_opts.push(format!("ENGINE={eng}"));
        }
        if opts.sync_auto_increment_or_sequence
            && let Some(ai) = auto_increment
        {
            table_opts.push(format!("AUTO_INCREMENT={ai}"));
        }
        if let Some(cs) = charset.as_deref().filter(|s| !s.is_empty()) {
            table_opts.push(format!("DEFAULT CHARSET={cs}"));
        }
        if let Some(co) = collation.as_deref().filter(|s| !s.is_empty()) {
            table_opts.push(format!("COLLATE={co}"));
        }
        if let Some(rf) = row_format.as_deref().filter(|s| !s.is_empty()) {
            table_opts.push(format!("ROW_FORMAT={rf}"));
        }
    }
    if opts.include_indexes_and_constraints
        && let Some(comment) = snapshot.comment.as_deref().filter(|s| !s.is_empty())
    {
        table_opts.push(format!("COMMENT={}", quote_sql_string(comment)));
    }

    let suffix = if table_opts.is_empty() {
        String::new()
    } else {
        format!(" {}", table_opts.join(" "))
    };
    let join_sep = format!(",{nl}");
    Ok(format!(
        "CREATE TABLE {tbl_ident} ({nl}{}{nl}){suffix};",
        lines.join(&join_sep)
    ))
}

/// Escapes a string literal for MySQL standard SQL (`'` / `\` / `\0` / `\n` / `\r` / `\x1a`).
fn quote_mysql_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
        match ch {
            '\'' => out.push_str("\\'"),
            '\\' => out.push_str("\\\\"),
            '\0' => out.push_str("\\0"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\x1a' => out.push_str("\\Z"),
            other => out.push(other),
        }
    }
    out.push('\'');
    out
}

fn is_valid_sql_number_literal(raw: &str) -> bool {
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
            connection_id: ConnectionId("conn_1".to_owned()),
            config_revision: 1,
            account_context: "root@localhost".to_owned(),
            database: "sales".to_owned(),
            schema: None,
            object_type: ObjectType::Table,
            object_name: "orders".to_owned(),
        }
    }

    #[test]
    fn formats_mysql_literals_losslessly() {
        let emitter = MySqlSqlDumpEmitter;
        let col = ColumnMeta {
            ordinal: 0,
            name: "v".to_owned(),
            dialect_type: "text".to_owned(),
            nullable: true,
        };
        assert_eq!(
            emitter
                .format_typed_value_literal(&TypedValue::Null, &col)
                .unwrap(),
            "NULL"
        );
        assert_eq!(
            emitter
                .format_typed_value_literal(&TypedValue::EmptyString, &col)
                .unwrap(),
            "''"
        );
        assert_eq!(
            emitter
                .format_typed_value_literal(&TypedValue::UInt64(u64::MAX), &col)
                .unwrap(),
            u64::MAX.to_string()
        );
        assert_eq!(
            emitter
                .format_typed_value_literal(&TypedValue::Text("a'b\\c\nd\0e".to_owned()), &col)
                .unwrap(),
            "'a\\'b\\\\c\\nd\\0e'"
        );
        assert_eq!(
            emitter
                .format_typed_value_literal(
                    &TypedValue::Blob {
                        bytes: vec![0xDE, 0xAD, 0xBE, 0xEF],
                        total_len: 4
                    },
                    &col
                )
                .unwrap(),
            "X'DEADBEEF'"
        );
        assert!(
            emitter
                .format_typed_value_literal(
                    &TypedValue::Unloaded {
                        byte_len: 9000,
                        preview: Some("abc".to_owned())
                    },
                    &col
                )
                .is_err()
        );
    }

    #[test]
    fn emits_copy_update_statement_with_pk() {
        let emitter = MySqlSqlDumpEmitter;
        let pk_col = ColumnMeta {
            ordinal: 0,
            name: "id".to_owned(),
            dialect_type: "bigint".to_owned(),
            nullable: false,
        };
        let note_col = ColumnMeta {
            ordinal: 1,
            name: "note".to_owned(),
            dialect_type: "varchar(64)".to_owned(),
            nullable: true,
        };
        let sql = emitter
            .emit_copy_update_statement(
                &sample_target(),
                std::slice::from_ref(&pk_col),
                &[TypedValue::Int64(42)],
                &[pk_col.clone(), note_col],
                &[
                    TypedValue::Int64(42),
                    TypedValue::Text("hello 'world'".to_owned()),
                ],
            )
            .unwrap();
        assert_eq!(
            sql,
            "UPDATE `orders` SET `note` = 'hello \\'world\\'' WHERE `id` = 42;"
        );
    }
}
