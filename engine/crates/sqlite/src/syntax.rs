use std::fmt::Write as _;

use tableray_domain::{
    DialectSyntax, DialectTableMeta, EngineKind, ObjectIdentity, SqlLexerProfile, TypedValue,
    quote_pg_ident, quote_sql_string,
};

/// Pure, I/O-free SQLite static syntax primitive SPI (`ADR-0014`, `ADR-0015`).
#[derive(Debug, Default, Clone, Copy)]
pub struct SqliteSyntax;

impl DialectSyntax for SqliteSyntax {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::Sqlite
    }

    fn default_port(&self) -> u16 {
        0
    }

    fn uses_schema_namespace(&self) -> bool {
        false
    }

    fn default_schema_name(&self) -> Option<&'static str> {
        None
    }

    fn requires_reconnect_on_database_switch(&self) -> bool {
        false
    }

    fn quote_identifier(&self, ident: &str) -> String {
        quote_pg_ident(ident)
    }

    fn qualify_object(&self, target: &ObjectIdentity) -> String {
        let db = if target.database.trim().is_empty() {
            "main"
        } else {
            target.database.as_str()
        };
        format!(
            "{}.{}",
            quote_pg_ident(db),
            quote_pg_ident(&target.object_name)
        )
    }

    fn bind_placeholder(&self, _one_based_index: usize) -> String {
        "?".to_owned()
    }

    fn case_insensitive_like_op(&self) -> &'static str {
        "LIKE"
    }

    fn supports_drop_table_cascade(&self) -> bool {
        false
    }

    fn emit_empty_insert_sql(&self, qualified_table: &str) -> String {
        format!("INSERT INTO {qualified_table} DEFAULT VALUES;")
    }

    fn empty_table_meta_fallback(&self) -> DialectTableMeta {
        DialectTableMeta::Generic {
            storage_engine: Some("SQLite".to_owned()),
            summary: None,
        }
    }

    fn lexer_profile(&self) -> SqlLexerProfile {
        SqlLexerProfile::sqlite_default()
    }

    fn format_preview_literal(&self, value: &TypedValue) -> String {
        match value {
            TypedValue::Null => "NULL".to_owned(),
            TypedValue::EmptyString => "''".to_owned(),
            TypedValue::DbDefault => "DEFAULT".to_owned(),
            TypedValue::Int64(v) => v.to_string(),
            TypedValue::UInt64(v) => v.to_string(),
            TypedValue::Decimal { raw, .. } => raw.clone(),
            TypedValue::Text(s) => quote_sql_string(s),
            TypedValue::Temporal { raw, .. } => quote_sql_string(raw),
            TypedValue::Blob { bytes, .. } => format!("X'{}'", encode_hex_lower(bytes)),
            TypedValue::Unknown { raw_bytes, .. } => {
                format!("/* unknown 0x{} */", encode_hex_lower(raw_bytes))
            }
            TypedValue::Unloaded { byte_len, .. } => format!("/* unloaded {byte_len} B */"),
        }
    }

    fn sample_preview_create_table_sql(&self) -> &'static str {
        "CREATE TABLE \"orders\" (\"id\" INTEGER PRIMARY KEY AUTOINCREMENT, \"note\" TEXT, \"amount\" REAL NOT NULL);"
    }
}

pub(crate) fn encode_hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}
