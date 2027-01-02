//! MariaDB catalog & dialect adapter sharing the MySQL wire protocol stack (`ME2-06`).

use std::sync::Arc;

use tableray_domain::{
    BoxFuture, ColumnMeta, CompareEndpointIdentity, CompiledDdlSteps, CreateTableDraft,
    DatabaseDriver, DialectDdlPlanner, DialectNormalizer, DialectSqlDumpEmitter, DialectSqlEmitter,
    DialectSyntax, DialectTableMeta, DriverDescriptor, DriverSession, EmittedMigrationSql,
    EngineError, EngineFeatureFlags, EngineKind, EngineRegistration, ErrorCategory, ExecutionPhase,
    KnownEffect, NormalizedColumnSpec, NormalizedTableSpec, ObjectIdentity, PrecheckItem,
    SchemaDiffItem, ServerFlavor, ServerVersion, SessionConnectRequest, SessionGeneration,
    SqlDumpHeaderContext, SqlExportOptions, SqlLexerProfile, TableSchemaDraft, TableSchemaSnapshot,
    TypedValue, UncoveredSchemaItem,
};

use crate::ddl_planner::MySqlDdlPlanner;
use crate::dump::MySqlSqlDumpEmitter;
use crate::normalizer::{MySqlMigrationEmitter, MySqlNormalizer};
use crate::session::{MySqlConnectParams, MySqlSession};
use crate::syntax::MySqlSyntax;

/// Returns true when the active session operates against MariaDB (either via dedicated
/// `EngineKind::MariaDb` entry or when detected via `ServerFlavor::MariaDb` on `MySql`).
#[must_use]
pub(crate) fn is_mariadb_context(
    engine_kind: EngineKind,
    parsed_version: Option<&ServerVersion>,
) -> bool {
    engine_kind == EngineKind::MariaDb
        || parsed_version.is_some_and(|v| v.flavor == ServerFlavor::MariaDb)
}

/// Detects MariaDB's implicit `json_valid(...)` CHECK constraint created automatically for `JSON`
/// column aliases (`LONGTEXT CHECK (json_valid(col))`), so schema snapshots & diffs omit noise.
#[must_use]
pub(crate) fn is_mariadb_implicit_json_check(check_clause: &str) -> bool {
    let mut trimmed = check_clause.trim();
    while trimmed.starts_with('(') && trimmed.ends_with(')') && trimmed.len() >= 2 {
        let inner = &trimmed[1..trimmed.len() - 1];
        if inner.chars().filter(|&c| c == '(').count()
            == inner.chars().filter(|&c| c == ')').count()
        {
            trimmed = inner.trim();
        } else {
            break;
        }
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("json_valid(") && lower.ends_with(')')
}

/// Detects MariaDB-specific structural objects (`WITH SYSTEM VERSIONING`, `SEQUENCE`) that are
/// surfaced explicitly in `UncoveredSchemaItem` rather than silently dropped.
#[must_use]
pub(crate) fn detect_mariadb_uncovered_objects(
    raw_ddl: &str,
    table_name: &str,
    table_type: Option<&str>,
) -> Vec<UncoveredSchemaItem> {
    let mut items = Vec::new();
    if table_type.is_some_and(|t| t.eq_ignore_ascii_case("SEQUENCE")) {
        items.push(UncoveredSchemaItem {
            category: "mariadb_sequence".to_owned(),
            name: table_name.to_owned(),
            reason: "MariaDB SEQUENCE 对象在阶段二仅记入未覆盖清单，不纳入普通表结构迁移。"
                .to_owned(),
        });
    }
    let upper = raw_ddl.to_ascii_uppercase();
    if upper.contains("WITH SYSTEM VERSIONING") || upper.contains("SYSTEM VERSIONING") {
        items.push(UncoveredSchemaItem {
            category: "mariadb_system_versioned".to_owned(),
            name: table_name.to_owned(),
            reason: "MariaDB 系统版本表（WITH SYSTEM VERSIONING）在阶段二仅支持只读展示与原始 DDL 预览。"
                .to_owned(),
        });
    }
    items
}

/// Returns true for MariaDB native text-encoded special types (`UUID`, `INET4`, `INET6`).
#[must_use]
pub(crate) fn is_mariadb_special_string_type(column_type: &str) -> bool {
    let lower = column_type.trim().to_ascii_lowercase();
    matches!(lower.as_str(), "uuid" | "inet4" | "inet6")
}

/// Static descriptor for the dedicated `EngineKind::MariaDb` registration.
#[must_use]
pub fn mariadb_descriptor() -> DriverDescriptor {
    DriverDescriptor {
        engine_kind: EngineKind::MariaDb,
        driver_crate: "tableray-mysql".to_owned(),
        target_server_baseline: "mariadb:11.4".to_owned(),
        default_port: 3306,
        uses_schema_namespace: false,
        default_schema_name: None,
        requires_reconnect_on_database_switch: false,
    }
}

/// Dedicated MariaDB driver sharing the `mysql_async` wire stack (`ME2-06`).
#[derive(Debug, Default)]
pub struct MariaDbDriver;

impl DatabaseDriver for MariaDbDriver {
    fn descriptor(&self) -> DriverDescriptor {
        mariadb_descriptor()
    }

    fn connect<'a>(
        &'a self,
        req: SessionConnectRequest,
        session_gen: SessionGeneration,
    ) -> BoxFuture<'a, Result<Box<dyn DriverSession>, EngineError>> {
        Box::pin(async move {
            let purpose = req.purpose;
            let tableray_domain::ConnectionEndpoint::Tcp {
                host,
                port,
                username,
                tls_policy,
                ssh_policy,
                ..
            } = req.endpoint
            else {
                return Err(EngineError::new(
                    ErrorCategory::Protocol,
                    ExecutionPhase::Connect,
                    KnownEffect::None,
                    false,
                    "MariaDB 驱动仅支持 TCP 网络连接端点。",
                    "请检查连接配置端点类型是否为 TCP。",
                ));
            };
            let params = MySqlConnectParams {
                connection_id: req.connection_id,
                config_revision: req.config_revision,
                host,
                port,
                user: username,
                password: req.credential,
                database: req.database,
                tls_policy,
                ssh_policy,
                ssh_credential: req.ssh_credential,
                safety_profile: req.safety_profile,
            };
            let session = MySqlSession::connect_with_engine_kind(
                params,
                session_gen,
                purpose,
                EngineKind::MariaDb,
            )
            .await?;
            Ok(Box::new(session) as Box<dyn DriverSession>)
        })
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct MariaDbSyntax;

impl DialectSyntax for MariaDbSyntax {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::MariaDb
    }

    fn default_port(&self) -> u16 {
        MySqlSyntax.default_port()
    }

    fn uses_schema_namespace(&self) -> bool {
        MySqlSyntax.uses_schema_namespace()
    }

    fn default_schema_name(&self) -> Option<&'static str> {
        MySqlSyntax.default_schema_name()
    }

    fn requires_reconnect_on_database_switch(&self) -> bool {
        MySqlSyntax.requires_reconnect_on_database_switch()
    }

    fn quote_identifier(&self, ident: &str) -> String {
        MySqlSyntax.quote_identifier(ident)
    }

    fn qualify_object(&self, target: &ObjectIdentity) -> String {
        MySqlSyntax.qualify_object(target)
    }

    fn bind_placeholder(&self, one_based_index: usize) -> String {
        MySqlSyntax.bind_placeholder(one_based_index)
    }

    fn case_insensitive_like_op(&self) -> &'static str {
        MySqlSyntax.case_insensitive_like_op()
    }

    fn supports_drop_table_cascade(&self) -> bool {
        MySqlSyntax.supports_drop_table_cascade()
    }

    fn emit_empty_insert_sql(&self, qualified_table: &str) -> String {
        MySqlSyntax.emit_empty_insert_sql(qualified_table)
    }

    fn empty_table_meta_fallback(&self) -> DialectTableMeta {
        MySqlSyntax.empty_table_meta_fallback()
    }

    fn lexer_profile(&self) -> SqlLexerProfile {
        MySqlSyntax.lexer_profile()
    }

    fn format_preview_literal(&self, value: &TypedValue) -> String {
        MySqlSyntax.format_preview_literal(value)
    }

    fn migration_target_db_hint(&self, database: &str) -> Option<String> {
        MySqlSyntax.migration_target_db_hint(database)
    }

    fn sample_preview_create_table_sql(&self) -> &'static str {
        MySqlSyntax.sample_preview_create_table_sql()
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct MariaDbDdlPlanner;

impl DialectDdlPlanner for MariaDbDdlPlanner {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::MariaDb
    }

    fn supports_transactional_ddl(&self) -> bool {
        MySqlDdlPlanner.supports_transactional_ddl()
    }

    fn compile_alter_table_steps(
        &self,
        snapshot: Option<&TableSchemaSnapshot>,
        draft: &TableSchemaDraft,
        server_version: Option<&ServerVersion>,
        features: Option<&EngineFeatureFlags>,
    ) -> Result<CompiledDdlSteps, EngineError> {
        MySqlDdlPlanner.compile_alter_table_steps(snapshot, draft, server_version, features)
    }

    fn compile_create_table_steps(
        &self,
        draft: &CreateTableDraft,
        server_version: Option<&ServerVersion>,
        features: Option<&EngineFeatureFlags>,
    ) -> Result<CompiledDdlSteps, EngineError> {
        MySqlDdlPlanner.compile_create_table_steps(draft, server_version, features)
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct MariaDbNormalizer;

impl DialectNormalizer for MariaDbNormalizer {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::MariaDb
    }

    fn normalize_table(&self, snapshot: &TableSchemaSnapshot) -> NormalizedTableSpec {
        MySqlNormalizer.normalize_table(snapshot)
    }

    fn are_columns_rename_compatible(
        &self,
        dropped: &NormalizedColumnSpec,
        added: &NormalizedColumnSpec,
    ) -> bool {
        MySqlNormalizer.are_columns_rename_compatible(dropped, added)
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct MariaDbMigrationEmitter;

impl DialectSqlEmitter for MariaDbMigrationEmitter {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::MariaDb
    }

    fn emit_step_sql(
        &self,
        target_endpoint: &CompareEndpointIdentity,
        target_schema_override: Option<&str>,
        item: &SchemaDiffItem,
        pg_index_concurrently: bool,
    ) -> Result<Vec<EmittedMigrationSql>, EngineError> {
        MySqlMigrationEmitter.emit_step_sql(
            target_endpoint,
            target_schema_override,
            item,
            pg_index_concurrently,
        )
    }

    fn emit_prechecks(
        &self,
        target_endpoint: &CompareEndpointIdentity,
        target_schema_override: Option<&str>,
        item: &SchemaDiffItem,
    ) -> Vec<PrecheckItem> {
        MySqlMigrationEmitter.emit_prechecks(target_endpoint, target_schema_override, item)
    }

    fn transaction_notice(&self, has_non_tx_steps: bool) -> String {
        MySqlMigrationEmitter.transaction_notice(has_non_tx_steps)
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct MariaDbSqlDumpEmitter;

impl DialectSqlDumpEmitter for MariaDbSqlDumpEmitter {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::MariaDb
    }

    fn wraps_table_data_in_tx(&self) -> bool {
        MySqlSqlDumpEmitter.wraps_table_data_in_tx()
    }

    fn default_disable_foreign_key_checks(&self) -> bool {
        MySqlSqlDumpEmitter.default_disable_foreign_key_checks()
    }

    fn emit_file_header(&self, ctx: &SqlDumpHeaderContext, opts: &SqlExportOptions) -> String {
        MySqlSqlDumpEmitter.emit_file_header(ctx, opts)
    }

    fn emit_session_prologue(&self, opts: &SqlExportOptions) -> String {
        MySqlSqlDumpEmitter.emit_session_prologue(opts)
    }

    fn emit_table_ddl(
        &self,
        snapshot: &TableSchemaSnapshot,
        opts: &SqlExportOptions,
    ) -> Result<(String, Vec<UncoveredSchemaItem>), EngineError> {
        MySqlSqlDumpEmitter.emit_table_ddl(snapshot, opts)
    }

    fn format_typed_value_literal(
        &self,
        value: &TypedValue,
        column: &ColumnMeta,
    ) -> Result<String, EngineError> {
        MySqlSqlDumpEmitter.format_typed_value_literal(value, column)
    }

    fn emit_insert_prefix(
        &self,
        target: &ObjectIdentity,
        columns: &[ColumnMeta],
        opts: &SqlExportOptions,
    ) -> Result<String, EngineError> {
        MySqlSqlDumpEmitter.emit_insert_prefix(target, columns, opts)
    }

    fn emit_insert_suffix(&self, opts: &SqlExportOptions) -> &'static str {
        MySqlSqlDumpEmitter.emit_insert_suffix(opts)
    }

    fn emit_table_post_data(
        &self,
        snapshot: &TableSchemaSnapshot,
        opts: &SqlExportOptions,
    ) -> String {
        MySqlSqlDumpEmitter.emit_table_post_data(snapshot, opts)
    }

    fn emit_session_epilogue(&self, opts: &SqlExportOptions) -> String {
        MySqlSqlDumpEmitter.emit_session_epilogue(opts)
    }

    fn emit_copy_update_statement(
        &self,
        target: &ObjectIdentity,
        pk_columns: &[ColumnMeta],
        pk_values: &[TypedValue],
        columns: &[ColumnMeta],
        values: &[TypedValue],
    ) -> Result<String, EngineError> {
        MySqlSqlDumpEmitter
            .emit_copy_update_statement(target, pk_columns, pk_values, columns, values)
    }

    fn consistent_snapshot_begin_sql(&self) -> &'static [&'static str] {
        MySqlSqlDumpEmitter.consistent_snapshot_begin_sql()
    }

    fn consistent_snapshot_end_sql(&self) -> &'static str {
        MySqlSqlDumpEmitter.consistent_snapshot_end_sql()
    }
}

/// Complete `EngineRegistration` bundle for MariaDB (`ME2-06`).
#[must_use]
pub fn mariadb_registration() -> EngineRegistration {
    EngineRegistration {
        driver: Arc::new(MariaDbDriver),
        syntax: Arc::new(MariaDbSyntax),
        ddl_planner: Arc::new(MariaDbDdlPlanner),
        normalizer: Arc::new(MariaDbNormalizer),
        migration_emitter: Arc::new(MariaDbMigrationEmitter),
        sql_dump_emitter: Arc::new(MariaDbSqlDumpEmitter),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tableray_domain::{
        CapabilityLevel, CapabilityMatrix, SafetyProfile, SupportTier, parse_server_version,
    };

    #[test]
    fn mariadb_registration_is_internally_consistent() {
        let reg = mariadb_registration();
        assert_eq!(
            reg.validate_consistency().expect("valid"),
            EngineKind::MariaDb
        );
    }

    #[test]
    fn filters_mariadb_implicit_json_valid_check_constraints_only() {
        assert!(is_mariadb_implicit_json_check("json_valid(`payload`)"));
        assert!(is_mariadb_implicit_json_check("(JSON_VALID(`meta`))"));
        assert!(!is_mariadb_implicit_json_check("`amount` >= 0"));
        assert!(!is_mariadb_implicit_json_check(
            "json_valid(`payload`) AND `active` = 1"
        ));
    }

    #[test]
    fn detects_mariadb_system_versioned_tables_and_sequences() {
        let ddl = "CREATE TABLE `audit_log` (`id` bigint primary key) ENGINE=InnoDB WITH SYSTEM VERSIONING";
        let items = detect_mariadb_uncovered_objects(ddl, "audit_log", Some("BASE TABLE"));
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].category, "mariadb_system_versioned");

        let seq_items = detect_mariadb_uncovered_objects(
            "CREATE SEQUENCE `seq_order_id`",
            "seq_order_id",
            Some("SEQUENCE"),
        );
        assert_eq!(seq_items.len(), 1);
        assert_eq!(seq_items[0].category, "mariadb_sequence");
        assert!(is_mariadb_special_string_type("uuid"));
        assert!(is_mariadb_special_string_type("INET6"));
        assert!(!is_mariadb_special_string_type("varchar(64)"));
    }

    #[test]
    fn mariadb_tier_derivation_classifies_lts_vs_compat_vs_legacy() {
        let v114 =
            parse_server_version(EngineKind::MariaDb, "11.4.4-MariaDB-ubu2404").expect("11.4");
        let m114 = CapabilityMatrix::derive_from_probe(
            EngineKind::MariaDb,
            "11.4.4-MariaDB-ubu2404".to_owned(),
            Some(v114),
            "root@127.0.0.1".to_owned(),
            SafetyProfile::Standard,
            false,
            Vec::new(),
        );
        assert_eq!(m114.support_tier, SupportTier::Tier1Verified);
        assert_eq!(m114.single_table_ddl, CapabilityLevel::Executable);

        let v106 =
            parse_server_version(EngineKind::MariaDb, "5.5.5-10.6.18-MariaDB").expect("10.6");
        let m106 = CapabilityMatrix::derive_from_probe(
            EngineKind::MariaDb,
            "5.5.5-10.6.18-MariaDB".to_owned(),
            Some(v106),
            "root@127.0.0.1".to_owned(),
            SafetyProfile::Standard,
            false,
            Vec::new(),
        );
        assert_eq!(m106.support_tier, SupportTier::Tier2CompatibleDegraded);
        assert_eq!(m106.single_table_ddl, CapabilityLevel::PlanOnly);
    }
}
