//! CockroachDB & Amazon Redshift adapters sharing the PostgreSQL v3 wire stack (`ME2-07`).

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

use crate::ddl_planner::PostgresDdlPlanner;
use crate::dump::PostgresSqlDumpEmitter;
use crate::normalizer::{PostgresMigrationEmitter, PostgresNormalizer};
use crate::session::{PostgresConnectParams, PostgresSession};
use crate::syntax::PostgresSyntax;

/// Routes catalog object listing SQL by detected `ServerFlavor` (`ME2-07`).
#[must_use]
pub(crate) fn catalog_list_objects_sql(flavor: &ServerFlavor) -> &'static str {
    match flavor {
        ServerFlavor::AmazonRedshift => {
            "SELECT table_name, table_type
             FROM svv_tables
             WHERE table_schema = $1
             ORDER BY table_type ASC, table_name ASC"
        }
        _ => {
            "SELECT table_name, table_type
             FROM information_schema.tables
             WHERE table_schema = $1
             ORDER BY table_type ASC, table_name ASC"
        }
    }
}

/// Routes column catalog introspection SQL by detected `ServerFlavor` (`ME2-07`).
#[must_use]
pub(crate) fn catalog_list_columns_sql(flavor: &ServerFlavor) -> &'static str {
    match flavor {
        ServerFlavor::AmazonRedshift => {
            "SELECT ordinal_position::int, column_name, data_type, is_nullable, column_default
             FROM svv_columns
             WHERE table_schema = $1 AND table_name = $2
             ORDER BY ordinal_position ASC"
        }
        _ => {
            "SELECT ordinal_position::int, column_name, data_type, is_nullable, column_default
             FROM information_schema.columns
             WHERE table_schema = $1 AND table_name = $2
             ORDER BY ordinal_position ASC"
        }
    }
}

/// Returns Amazon Redshift's native query cancel SQL (`CANCEL <pid>`).
#[must_use]
pub(crate) fn redshift_cancel_sql(backend_pid: i32) -> String {
    format!("CANCEL {backend_pid}")
}

/// Classifies PostgreSQL / CockroachDB / Redshift SQLSTATE codes into `EngineError`.
///
/// Explicitly classifies `SQLSTATE 40001` (`serialization_failure` / CockroachDB `restart transaction`)
/// as `ErrorCategory::Conflict` with `safe_to_retry = false` so `tableray-runtime` NEVER auto-replays
/// mutated transactions (`ADR-0002`).
#[must_use]
pub(crate) fn classify_pg_sqlstate(
    code: &str,
    message: &str,
    phase: ExecutionPhase,
    known_effect: KnownEffect,
    raw_diagnostic: String,
) -> EngineError {
    if code == "40001" {
        return EngineError::new(
            ErrorCategory::Conflict,
            phase,
            known_effect,
            false,
            format!("串行化事务冲突（SQLSTATE 40001 / restart transaction）：{message}"),
            "该事务已被服务端中止；按安全契约绝不自动重放，请重新刷新并核对最新行状态后手动重新提交。",
        )
        .with_server_meta(None, Some(code.to_owned()), raw_diagnostic);
    }

    let category = match code {
        "28P01" | "28000" => ErrorCategory::Auth,
        "42501" | "25006" => ErrorCategory::Permission,
        "42601" => ErrorCategory::Syntax,
        c if c.starts_with("23") => ErrorCategory::Constraint,
        "57014" => ErrorCategory::Cancelled,
        _ => ErrorCategory::Protocol,
    };

    EngineError::new(
        category,
        phase,
        known_effect,
        false,
        format!("PostgreSQL error ({code}): {message}"),
        "Inspect the PostgreSQL SQLSTATE and statement context.",
    )
    .with_server_meta(None, Some(code.to_owned()), raw_diagnostic)
}

#[must_use]
pub fn cockroach_descriptor() -> DriverDescriptor {
    DriverDescriptor {
        engine_kind: EngineKind::CockroachDb,
        driver_crate: "tableray-postgres".to_owned(),
        target_server_baseline: "cockroach:v24.1".to_owned(),
        default_port: 26257,
        uses_schema_namespace: true,
        default_schema_name: Some("public".to_owned()),
        requires_reconnect_on_database_switch: true,
    }
}

#[must_use]
pub fn redshift_descriptor() -> DriverDescriptor {
    DriverDescriptor {
        engine_kind: EngineKind::Redshift,
        driver_crate: "tableray-postgres".to_owned(),
        target_server_baseline: "Amazon Redshift".to_owned(),
        default_port: 5439,
        uses_schema_namespace: true,
        default_schema_name: Some("public".to_owned()),
        requires_reconnect_on_database_switch: true,
    }
}

#[derive(Debug, Default)]
pub struct CockroachDriver;

impl DatabaseDriver for CockroachDriver {
    fn descriptor(&self) -> DriverDescriptor {
        cockroach_descriptor()
    }

    fn connect<'a>(
        &'a self,
        req: SessionConnectRequest,
        session_gen: SessionGeneration,
    ) -> BoxFuture<'a, Result<Box<dyn DriverSession>, EngineError>> {
        connect_pg_derivative(req, session_gen, EngineKind::CockroachDb, "defaultdb")
    }
}

#[derive(Debug, Default)]
pub struct RedshiftDriver;

impl DatabaseDriver for RedshiftDriver {
    fn descriptor(&self) -> DriverDescriptor {
        redshift_descriptor()
    }

    fn connect<'a>(
        &'a self,
        req: SessionConnectRequest,
        session_gen: SessionGeneration,
    ) -> BoxFuture<'a, Result<Box<dyn DriverSession>, EngineError>> {
        connect_pg_derivative(req, session_gen, EngineKind::Redshift, "dev")
    }
}

fn connect_pg_derivative<'a>(
    req: SessionConnectRequest,
    session_gen: SessionGeneration,
    engine_kind: EngineKind,
    default_db: &'static str,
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
                format!(
                    "{} 驱动仅支持 TCP 网络连接端点。",
                    engine_kind.display_name()
                ),
                "请检查连接配置端点类型是否为 TCP。",
            ));
        };
        let params = PostgresConnectParams {
            connection_id: req.connection_id,
            config_revision: req.config_revision,
            host,
            port,
            user: username,
            password: req.credential,
            database: req
                .database
                .filter(|db| !db.trim().is_empty())
                .unwrap_or_else(|| default_db.to_owned()),
            tls_policy,
            ssh_policy,
            ssh_credential: req.ssh_credential,
            safety_profile: req.safety_profile,
        };
        let session =
            PostgresSession::connect_with_engine_kind(params, session_gen, purpose, engine_kind)
                .await?;
        Ok(Box::new(session) as Box<dyn DriverSession>)
    })
}

/// Shared wrapper delegating all 5 pure dialect SPI traits to `Postgres*` while binding `engine_kind`.
#[derive(Debug, Clone, Copy)]
pub struct PgDerivativeAdapter {
    engine_kind: EngineKind,
    default_port: u16,
}

impl PgDerivativeAdapter {
    #[must_use]
    pub const fn new(engine_kind: EngineKind, default_port: u16) -> Self {
        Self {
            engine_kind,
            default_port,
        }
    }
}

impl DialectSyntax for PgDerivativeAdapter {
    fn engine_kind(&self) -> EngineKind {
        self.engine_kind
    }

    fn default_port(&self) -> u16 {
        self.default_port
    }

    fn uses_schema_namespace(&self) -> bool {
        PostgresSyntax.uses_schema_namespace()
    }

    fn default_schema_name(&self) -> Option<&'static str> {
        PostgresSyntax.default_schema_name()
    }

    fn requires_reconnect_on_database_switch(&self) -> bool {
        PostgresSyntax.requires_reconnect_on_database_switch()
    }

    fn quote_identifier(&self, ident: &str) -> String {
        PostgresSyntax.quote_identifier(ident)
    }

    fn qualify_object(&self, target: &ObjectIdentity) -> String {
        PostgresSyntax.qualify_object(target)
    }

    fn bind_placeholder(&self, one_based_index: usize) -> String {
        PostgresSyntax.bind_placeholder(one_based_index)
    }

    fn case_insensitive_like_op(&self) -> &'static str {
        PostgresSyntax.case_insensitive_like_op()
    }

    fn supports_drop_table_cascade(&self) -> bool {
        PostgresSyntax.supports_drop_table_cascade()
    }

    fn emit_empty_insert_sql(&self, qualified_table: &str) -> String {
        PostgresSyntax.emit_empty_insert_sql(qualified_table)
    }

    fn empty_table_meta_fallback(&self) -> DialectTableMeta {
        PostgresSyntax.empty_table_meta_fallback()
    }

    fn lexer_profile(&self) -> SqlLexerProfile {
        PostgresSyntax.lexer_profile()
    }

    fn format_preview_literal(&self, value: &TypedValue) -> String {
        PostgresSyntax.format_preview_literal(value)
    }

    fn create_schema_if_not_exists_sql(&self, schema_name: &str) -> Option<String> {
        PostgresSyntax.create_schema_if_not_exists_sql(schema_name)
    }

    fn sample_preview_create_table_sql(&self) -> &'static str {
        PostgresSyntax.sample_preview_create_table_sql()
    }
}

impl DialectDdlPlanner for PgDerivativeAdapter {
    fn engine_kind(&self) -> EngineKind {
        self.engine_kind
    }

    fn supports_transactional_ddl(&self) -> bool {
        self.engine_kind != EngineKind::CockroachDb
    }

    fn compile_alter_table_steps(
        &self,
        snapshot: Option<&TableSchemaSnapshot>,
        draft: &TableSchemaDraft,
        server_version: Option<&ServerVersion>,
        features: Option<&EngineFeatureFlags>,
    ) -> Result<CompiledDdlSteps, EngineError> {
        PostgresDdlPlanner.compile_alter_table_steps(snapshot, draft, server_version, features)
    }

    fn compile_create_table_steps(
        &self,
        draft: &CreateTableDraft,
        server_version: Option<&ServerVersion>,
        features: Option<&EngineFeatureFlags>,
    ) -> Result<CompiledDdlSteps, EngineError> {
        PostgresDdlPlanner.compile_create_table_steps(draft, server_version, features)
    }
}

impl DialectNormalizer for PgDerivativeAdapter {
    fn engine_kind(&self) -> EngineKind {
        self.engine_kind
    }

    fn normalize_table(&self, snapshot: &TableSchemaSnapshot) -> NormalizedTableSpec {
        PostgresNormalizer.normalize_table(snapshot)
    }

    fn are_columns_rename_compatible(
        &self,
        dropped: &NormalizedColumnSpec,
        added: &NormalizedColumnSpec,
    ) -> bool {
        PostgresNormalizer.are_columns_rename_compatible(dropped, added)
    }
}

impl DialectSqlEmitter for PgDerivativeAdapter {
    fn engine_kind(&self) -> EngineKind {
        self.engine_kind
    }

    fn emit_step_sql(
        &self,
        target_endpoint: &CompareEndpointIdentity,
        target_schema_override: Option<&str>,
        item: &SchemaDiffItem,
        pg_index_concurrently: bool,
    ) -> Result<Vec<EmittedMigrationSql>, EngineError> {
        PostgresMigrationEmitter.emit_step_sql(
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
        PostgresMigrationEmitter.emit_prechecks(target_endpoint, target_schema_override, item)
    }

    fn transaction_notice(&self, has_non_tx_steps: bool) -> String {
        if self.engine_kind == EngineKind::CockroachDb {
            "CockroachDB 在线模式变更不支持跨语句原子回滚，单表 DDL 在阶段二封顶为 PlanOnly。"
                .to_owned()
        } else {
            PostgresMigrationEmitter.transaction_notice(has_non_tx_steps)
        }
    }
}

impl DialectSqlDumpEmitter for PgDerivativeAdapter {
    fn engine_kind(&self) -> EngineKind {
        self.engine_kind
    }

    fn wraps_table_data_in_tx(&self) -> bool {
        PostgresSqlDumpEmitter.wraps_table_data_in_tx()
    }

    fn default_disable_foreign_key_checks(&self) -> bool {
        PostgresSqlDumpEmitter.default_disable_foreign_key_checks()
    }

    fn emit_file_header(&self, ctx: &SqlDumpHeaderContext, opts: &SqlExportOptions) -> String {
        PostgresSqlDumpEmitter.emit_file_header(ctx, opts)
    }

    fn emit_session_prologue(&self, opts: &SqlExportOptions) -> String {
        PostgresSqlDumpEmitter.emit_session_prologue(opts)
    }

    fn emit_table_ddl(
        &self,
        snapshot: &TableSchemaSnapshot,
        opts: &SqlExportOptions,
    ) -> Result<(String, Vec<UncoveredSchemaItem>), EngineError> {
        PostgresSqlDumpEmitter.emit_table_ddl(snapshot, opts)
    }

    fn format_typed_value_literal(
        &self,
        value: &TypedValue,
        column: &ColumnMeta,
    ) -> Result<String, EngineError> {
        PostgresSqlDumpEmitter.format_typed_value_literal(value, column)
    }

    fn emit_insert_prefix(
        &self,
        target: &ObjectIdentity,
        columns: &[ColumnMeta],
        opts: &SqlExportOptions,
    ) -> Result<String, EngineError> {
        PostgresSqlDumpEmitter.emit_insert_prefix(target, columns, opts)
    }

    fn emit_insert_suffix(&self, opts: &SqlExportOptions) -> &'static str {
        PostgresSqlDumpEmitter.emit_insert_suffix(opts)
    }

    fn emit_table_post_data(
        &self,
        snapshot: &TableSchemaSnapshot,
        opts: &SqlExportOptions,
    ) -> String {
        PostgresSqlDumpEmitter.emit_table_post_data(snapshot, opts)
    }

    fn emit_session_epilogue(&self, opts: &SqlExportOptions) -> String {
        PostgresSqlDumpEmitter.emit_session_epilogue(opts)
    }

    fn emit_copy_update_statement(
        &self,
        target: &ObjectIdentity,
        pk_columns: &[ColumnMeta],
        pk_values: &[TypedValue],
        columns: &[ColumnMeta],
        values: &[TypedValue],
    ) -> Result<String, EngineError> {
        PostgresSqlDumpEmitter
            .emit_copy_update_statement(target, pk_columns, pk_values, columns, values)
    }

    fn consistent_snapshot_begin_sql(&self) -> &'static [&'static str] {
        PostgresSqlDumpEmitter.consistent_snapshot_begin_sql()
    }

    fn consistent_snapshot_end_sql(&self) -> &'static str {
        PostgresSqlDumpEmitter.consistent_snapshot_end_sql()
    }
}

/// Complete `EngineRegistration` bundle for CockroachDB (`ME2-07`).
#[must_use]
pub fn cockroach_registration() -> EngineRegistration {
    let adapter = Arc::new(PgDerivativeAdapter::new(EngineKind::CockroachDb, 26257));
    EngineRegistration {
        driver: Arc::new(CockroachDriver),
        syntax: Arc::clone(&adapter) as Arc<dyn DialectSyntax>,
        ddl_planner: Arc::clone(&adapter) as Arc<dyn DialectDdlPlanner>,
        normalizer: Arc::clone(&adapter) as Arc<dyn DialectNormalizer>,
        migration_emitter: Arc::clone(&adapter) as Arc<dyn DialectSqlEmitter>,
        sql_dump_emitter: adapter as Arc<dyn DialectSqlDumpEmitter>,
    }
}

/// Complete `EngineRegistration` bundle for Amazon Redshift (`ME2-07`).
#[must_use]
pub fn redshift_registration() -> EngineRegistration {
    let adapter = Arc::new(PgDerivativeAdapter::new(EngineKind::Redshift, 5439));
    EngineRegistration {
        driver: Arc::new(RedshiftDriver),
        syntax: Arc::clone(&adapter) as Arc<dyn DialectSyntax>,
        ddl_planner: Arc::clone(&adapter) as Arc<dyn DialectDdlPlanner>,
        normalizer: Arc::clone(&adapter) as Arc<dyn DialectNormalizer>,
        migration_emitter: Arc::clone(&adapter) as Arc<dyn DialectSqlEmitter>,
        sql_dump_emitter: adapter as Arc<dyn DialectSqlDumpEmitter>,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tableray_domain::{
        CapabilityLevel, CapabilityMatrix, SafetyProfile, SupportTier, parse_server_version,
    };

    #[test]
    fn cockroach_and_redshift_registrations_are_internally_consistent() {
        assert_eq!(
            cockroach_registration()
                .validate_consistency()
                .expect("crdb"),
            EngineKind::CockroachDb
        );
        assert_eq!(
            redshift_registration()
                .validate_consistency()
                .expect("redshift"),
            EngineKind::Redshift
        );
    }

    #[test]
    fn classifies_cockroach_sqlstate_40001_as_non_auto_retry_conflict() {
        let err = classify_pg_sqlstate(
            "40001",
            "restart transaction: TransactionRetryWithProtoRefreshError",
            ExecutionPhase::Commit,
            KnownEffect::None,
            "raw".to_owned(),
        );
        assert_eq!(err.category, ErrorCategory::Conflict);
        assert!(!err.safe_to_retry, "ADR-0002 forbids automatic replay");
        assert_eq!(err.sqlstate.as_deref(), Some("40001"));
        assert!(err.next_action.contains("绝不自动重放"));
    }

    #[test]
    fn routes_redshift_catalog_queries_and_cancel_sql() {
        assert!(catalog_list_objects_sql(&ServerFlavor::AmazonRedshift).contains("svv_tables"));
        assert!(catalog_list_columns_sql(&ServerFlavor::AmazonRedshift).contains("svv_columns"));
        assert!(
            catalog_list_objects_sql(&ServerFlavor::CockroachDb)
                .contains("information_schema.tables")
        );
        assert_eq!(redshift_cancel_sql(4242), "CANCEL 4242");
    }

    #[test]
    fn derives_expected_tier2_capabilities_for_cockroach_and_redshift() {
        let crdb_ver = parse_server_version(
            EngineKind::CockroachDb,
            "CockroachDB CCL v24.1.3 (aarch64-unknown-linux-gnu)",
        )
        .expect("crdb version");
        assert_eq!(crdb_ver.flavor, ServerFlavor::CockroachDb);
        let crdb_mat = CapabilityMatrix::derive_from_probe(
            EngineKind::CockroachDb,
            crdb_ver.short_version(),
            Some(crdb_ver),
            "root@127.0.0.1:26257".to_owned(),
            SafetyProfile::Standard,
            false,
            Vec::new(),
        );
        assert_eq!(crdb_mat.support_tier, SupportTier::Tier2CompatibleDegraded);
        assert_eq!(crdb_mat.row_edit, CapabilityLevel::Executable);
        assert_eq!(crdb_mat.single_table_ddl, CapabilityLevel::PlanOnly);

        let rs_ver = parse_server_version(
            EngineKind::Redshift,
            "PostgreSQL 8.0.2 on i686-pc-linux-gnu, Redshift 1.0.65249",
        )
        .expect("redshift version");
        assert_eq!(rs_ver.flavor, ServerFlavor::AmazonRedshift);
        let rs_mat = CapabilityMatrix::derive_from_probe(
            EngineKind::Redshift,
            rs_ver.short_version(),
            Some(rs_ver),
            "analyst@cluster.redshift:5439".to_owned(),
            SafetyProfile::Standard,
            false,
            Vec::new(),
        );
        assert_eq!(rs_mat.support_tier, SupportTier::Tier2CompatibleDegraded);
        assert_eq!(rs_mat.row_edit, CapabilityLevel::ReadOnly);
        assert_eq!(rs_mat.single_table_ddl, CapabilityLevel::PlanOnly);
        assert!(matches!(
            rs_mat.cross_env_compare,
            CapabilityLevel::Unavailable { .. }
        ));
        assert!(matches!(
            rs_mat.import_data,
            CapabilityLevel::Unavailable { .. }
        ));
    }
}
