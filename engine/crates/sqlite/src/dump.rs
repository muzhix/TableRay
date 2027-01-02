use std::fmt::Write as _;

use tableray_domain::{
    ColumnMeta, DialectSqlDumpEmitter, EngineError, EngineKind, ErrorCategory, ExecutionPhase,
    KnownEffect, ObjectIdentity, SqlDumpContent, SqlDumpHeaderContext, SqlExportOptions,
    SqlInsertStyle, TableSchemaSnapshot, TypedValue, UncoveredSchemaItem,
    format_column_default_clause, quote_pg_ident, quote_sql_string, validate_sql_identifier,
};

use crate::syntax::encode_hex_lower;

/// SQLite SQL script export & Copy-As emitter (`ADR-0013`, `ADR-0014`, `ME2-03`).
#[derive(Debug, Default, Clone, Copy)]
pub struct SqliteSqlDumpEmitter;

impl DialectSqlDumpEmitter for SqliteSqlDumpEmitter {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::Sqlite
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
                "BEGIN DEFERRED (Read Snapshot)"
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
        if opts.disable_foreign_key_checks {
            let _ = write!(out, "PRAGMA foreign_keys = OFF;{nl}");
        }
        if opts.wrap_in_transaction && opts.content != SqlDumpContent::StructureOnly {
            let _ = write!(out, "BEGIN TRANSACTION;{nl}");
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
        let tbl_ident = quote_pg_ident(&snapshot.identity.object_name);
        if opts.include_drop_table {
            let _ = write!(ddl, "DROP TABLE IF EXISTS {tbl_ident};{nl}");
        }

        if opts.include_indexes_and_constraints && !snapshot.raw_ddl.trim().is_empty() {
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
            let mut defs = Vec::with_capacity(snapshot.columns.len() + 1);
            let mut pk_cols = Vec::new();
            for col in &snapshot.columns {
                if col.is_primary_key {
                    pk_cols.push(quote_pg_ident(&col.name));
                }
                let mut line = format!("  {} {}", quote_pg_ident(&col.name), col.data_type);
                if !col.nullable {
                    line.push_str(" NOT NULL");
                }
                line.push_str(&format_column_default_clause(
                    EngineKind::Sqlite,
                    &col.data_type,
                    &col.default_value,
                ));
                defs.push(line);
            }
            if !pk_cols.is_empty() {
                defs.push(format!("  PRIMARY KEY ({})", pk_cols.join(", ")));
            }
            let _ = write!(
                ddl,
                "CREATE TABLE {tbl_ident} ({nl}{}{nl});{nl}",
                defs.join(&format!(",{nl}"))
            );
        }
        ddl.push_str(nl);
        Ok((ddl, uncovered))
    }

    fn format_typed_value_literal(
        &self,
        value: &TypedValue,
        _column: &ColumnMeta,
    ) -> Result<String, EngineError> {
        match value {
            TypedValue::Null => Ok("NULL".to_owned()),
            TypedValue::EmptyString => Ok("''".to_owned()),
            TypedValue::DbDefault => Ok("NULL".to_owned()),
            TypedValue::Int64(v) => Ok(v.to_string()),
            TypedValue::UInt64(v) => Ok(v.to_string()),
            TypedValue::Decimal { raw, .. } => Ok(raw.clone()),
            TypedValue::Text(s) => Ok(quote_sql_string(s)),
            TypedValue::Temporal { raw, .. } => Ok(quote_sql_string(raw)),
            TypedValue::Blob { bytes, .. } => Ok(format!("X'{}'", encode_hex_lower(bytes))),
            TypedValue::Unknown { raw_bytes, .. } => {
                Ok(format!("X'{}'", encode_hex_lower(raw_bytes)))
            }
            TypedValue::Unloaded { .. } => Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Stream,
                KnownEffect::None,
                false,
                "导出 SQL 时遇到未加载的大字段（Unloaded）。",
                "请关闭预览截断阈值或重新执行完整导出。",
            )),
        }
    }

    fn emit_insert_prefix(
        &self,
        target: &ObjectIdentity,
        columns: &[ColumnMeta],
        opts: &SqlExportOptions,
    ) -> Result<String, EngineError> {
        validate_sql_identifier(&target.object_name, "table")?;
        let verb = match opts.insert_style {
            SqlInsertStyle::InsertIgnore { .. } => "INSERT OR IGNORE INTO",
            SqlInsertStyle::SingleRow | SqlInsertStyle::Extended { .. } => "INSERT INTO",
        };
        let tbl = quote_pg_ident(&target.object_name);
        if opts.include_column_names {
            let mut cols = Vec::with_capacity(columns.len());
            for col in columns {
                validate_sql_identifier(&col.name, "column")?;
                cols.push(quote_pg_ident(&col.name));
            }
            Ok(format!("{verb} {tbl} ({}) VALUES ", cols.join(", ")))
        } else {
            Ok(format!("{verb} {tbl} VALUES "))
        }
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
        if opts.wrap_in_transaction && opts.content != SqlDumpContent::StructureOnly {
            let _ = write!(out, "COMMIT;{nl}");
        }
        if opts.disable_foreign_key_checks {
            let _ = write!(out, "PRAGMA foreign_keys = ON;{nl}");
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
        validate_sql_identifier(&target.object_name, "table")?;
        if pk_columns.is_empty() || pk_columns.len() != pk_values.len() {
            return Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                "生成 SQL UPDATE 需要完整的主键列与主键值。",
                "请选择包含显式主键的表行后重试。",
            ));
        }
        let tbl = quote_pg_ident(&target.object_name);
        let mut set_parts = Vec::new();
        for (col, val) in columns.iter().zip(values.iter()) {
            if pk_columns.iter().any(|pk| pk.name == col.name) {
                continue;
            }
            let lit = self.format_typed_value_literal(val, col)?;
            set_parts.push(format!("{} = {lit}", quote_pg_ident(&col.name)));
        }
        if set_parts.is_empty() {
            return Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                "当前行没有非主键列可生成 UPDATE 语句。",
                "请使用 Copy As SQL INSERT 或选择含非主键列的表。",
            ));
        }
        let mut where_parts = Vec::with_capacity(pk_columns.len());
        for (pk_col, pk_val) in pk_columns.iter().zip(pk_values.iter()) {
            let lit = self.format_typed_value_literal(pk_val, pk_col)?;
            where_parts.push(format!("{} = {lit}", quote_pg_ident(&pk_col.name)));
        }
        Ok(format!(
            "UPDATE {tbl} SET {} WHERE {};",
            set_parts.join(", "),
            where_parts.join(" AND ")
        ))
    }

    fn consistent_snapshot_begin_sql(&self) -> &'static [&'static str] {
        &["BEGIN DEFERRED"]
    }

    fn consistent_snapshot_end_sql(&self) -> &'static str {
        "COMMIT"
    }
}
