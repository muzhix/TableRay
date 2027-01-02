use std::fmt::Write as _;

use tableray_domain::{
    DialectSyntax, DialectTableMeta, EngineKind, ObjectIdentity, SqlLexerProfile, TypedValue,
    quote_pg_ident, quote_sql_string,
};

/// Pure, I/O-free PostgreSQL static syntax primitive SPI (`ADR-0014`).
#[derive(Debug, Default, Clone, Copy)]
pub struct PostgresSyntax;

impl DialectSyntax for PostgresSyntax {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::Postgres
    }

    fn default_port(&self) -> u16 {
        5432
    }

    fn uses_schema_namespace(&self) -> bool {
        true
    }

    fn default_schema_name(&self) -> Option<&'static str> {
        Some("public")
    }

    fn requires_reconnect_on_database_switch(&self) -> bool {
        true
    }

    fn quote_identifier(&self, ident: &str) -> String {
        quote_pg_ident(ident)
    }

    fn qualify_object(&self, target: &ObjectIdentity) -> String {
        let schema = target
            .schema
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("public");
        format!(
            "{}.{}",
            quote_pg_ident(schema),
            quote_pg_ident(&target.object_name)
        )
    }

    fn bind_placeholder(&self, one_based_index: usize) -> String {
        format!("${one_based_index}")
    }

    fn case_insensitive_like_op(&self) -> &'static str {
        "ILIKE"
    }

    fn supports_drop_table_cascade(&self) -> bool {
        true
    }

    fn emit_empty_insert_sql(&self, qualified_table: &str) -> String {
        format!("INSERT INTO {qualified_table} DEFAULT VALUES;")
    }

    fn empty_table_meta_fallback(&self) -> DialectTableMeta {
        DialectTableMeta::Postgres {
            tablespace: None,
            relkind: "r".to_owned(),
            has_rls: false,
            is_partitioned: false,
        }
    }

    fn lexer_profile(&self) -> SqlLexerProfile {
        SqlLexerProfile::postgres_default()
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
            TypedValue::Blob { bytes, .. } => format!("'\\x{}'::bytea", encode_hex_lower(bytes)),
            TypedValue::Unknown { raw_bytes, .. } => {
                format!("/* unknown 0x{} */", encode_hex_lower(raw_bytes))
            }
            TypedValue::Unloaded { byte_len, .. } => format!("/* unloaded {byte_len} B */"),
        }
    }

    fn create_schema_if_not_exists_sql(&self, schema_name: &str) -> Option<String> {
        Some(format!(
            "CREATE SCHEMA IF NOT EXISTS {}",
            quote_pg_ident(schema_name)
        ))
    }

    fn sample_preview_create_table_sql(&self) -> &'static str {
        "CREATE TABLE \"public\".\"orders\" (\"id\" bigint NOT NULL, \"note\" text, \"amount\" numeric(18,2) NOT NULL, PRIMARY KEY (\"id\"));"
    }
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}
