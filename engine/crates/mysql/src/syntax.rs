use std::fmt::Write as _;

use tableray_domain::{
    DialectSyntax, DialectTableMeta, EngineKind, ObjectIdentity, SqlLexerProfile, TypedValue,
    quote_mysql_ident, quote_sql_string,
};

/// Pure, I/O-free MySQL static syntax primitive SPI (`ADR-0014`).
#[derive(Debug, Default, Clone, Copy)]
pub struct MySqlSyntax;

impl DialectSyntax for MySqlSyntax {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::MySql
    }

    fn default_port(&self) -> u16 {
        3306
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
        quote_mysql_ident(ident)
    }

    fn qualify_object(&self, target: &ObjectIdentity) -> String {
        format!(
            "{}.{}",
            quote_mysql_ident(&target.database),
            quote_mysql_ident(&target.object_name)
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
        format!("INSERT INTO {qualified_table} () VALUES ();")
    }

    fn empty_table_meta_fallback(&self) -> DialectTableMeta {
        DialectTableMeta::MySql {
            engine: None,
            charset: None,
            collation: None,
            row_format: None,
            auto_increment: None,
            is_partitioned: false,
        }
    }

    fn lexer_profile(&self) -> SqlLexerProfile {
        SqlLexerProfile::mysql_default()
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

    fn migration_target_db_hint(&self, database: &str) -> Option<String> {
        Some(format!(
            "-- 建议先确认目标库：USE {};",
            quote_mysql_ident(database)
        ))
    }

    fn sample_preview_create_table_sql(&self) -> &'static str {
        "CREATE TABLE `orders` (`id` bigint unsigned NOT NULL, `note` text, `amount` decimal(18,2) NOT NULL, PRIMARY KEY (`id`));"
    }
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}
