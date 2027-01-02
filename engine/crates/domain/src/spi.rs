use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::{
    BrowsePageResult, BrowseSpec, CapabilityMatrix, ColumnMeta, CompareEndpointDisplay,
    CompareEndpointIdentity, ConnectionEndpoint, ConnectionId, CreateTableDraft,
    DEFAULT_PREVIEW_THRESHOLD_BYTES, DatabaseEntry, DatabaseSchemaSnapshot, DdlPlanStep,
    DialectNormalizer, DialectSqlEmitter, DialectTableMeta, DriverDescriptor, EngineError,
    EngineFeatureFlags, EngineKind, EphemeralCredential, ErrorCategory, ExecutionPhase,
    ImportConflictStrategy, KnownEffect, MultiResultExecutionReport, ObjectIdentity, ObjectSummary,
    SafetyProfile, SchemaNamespaceEntry, ServerVersion, SessionGeneration, SessionPurpose,
    SnapshotScopeKind, SqlDumpHeaderContext, SqlExportOptions, SqlLexerProfile, SqlStatementSpan,
    SshPolicy, TableEditCapability, TableKeyInfo, TableSchemaDraft, TableSchemaSnapshot, TlsPolicy,
    TransactionState, TypedBatch, TypedValue, UncoveredSchemaItem,
};

/// Object-safe boxed future using only `core::future::Future` (keeps `tableray-domain` 100% `tokio`-free).
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Default safety ceiling when fetching a single `Unloaded` cell on demand (`16 MiB`).
pub const DEFAULT_MAX_LARGE_CELL_BYTES: usize = 16 * 1024 * 1024;

/// Named strongly-typed value used for primary-key row identification (`RowIdentity`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedTypedValue {
    pub column_name: String,
    pub value: TypedValue,
}

/// Unique primary-key row locator bound to an `ObjectIdentity`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowIdentity {
    pub target: ObjectIdentity,
    pub pk_values: Vec<NamedTypedValue>,
}

/// Parameters for acquiring an SSH local port-forwarding tunnel lease (`dev-landing.md §8.7`, `S5`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SshTunnelSpec {
    pub connection_id: ConnectionId,
    pub config_revision: u64,
    pub bastion_host: String,
    pub bastion_port: u16,
    pub bastion_user: String,
    pub identity_file: Option<String>,
    pub target_host: String,
    pub target_port: u16,
    /// Optional override for `UserKnownHostsFile` (used by isolated `S5` tests).
    pub known_hosts_path: Option<String>,
}

/// Active local loopback endpoint bound to a reference-counted SSH tunnel lease.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunnelEndpoint {
    pub local_host: String,
    pub local_port: u16,
    pub lease_id: String,
}

/// SPI for managing local loopback SSH tunnel leases (allows swapping OpenSSH with `russh` if needed).
pub trait TunnelProvider: Send + Sync {
    fn acquire_lease<'a>(
        &'a self,
        spec: SshTunnelSpec,
        credential: Option<EphemeralCredential>,
    ) -> BoxFuture<'a, Result<TunnelEndpoint, EngineError>>;

    fn release_lease<'a>(&'a self, lease_id: &'a str) -> BoxFuture<'a, Result<(), EngineError>>;
}

/// Single-handshake physical session connection parameters (`ADR-0015`).
#[derive(Debug, Clone)]
pub struct SessionConnectRequest {
    pub connection_id: ConnectionId,
    pub config_revision: u64,
    pub engine_kind: EngineKind,
    pub endpoint: ConnectionEndpoint,
    pub credential: EphemeralCredential,
    pub database: Option<String>,
    pub schema: Option<String>,
    pub ssh_credential: Option<EphemeralCredential>,
    pub safety_profile: SafetyProfile,
    pub purpose: SessionPurpose,
    pub timezone_policy: Option<String>,
}

impl SessionConnectRequest {
    /// Convenience constructor for TCP endpoints (used by MySQL, PostgreSQL, MariaDB, CRDB, Redshift, MSSQL).
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn tcp(
        connection_id: ConnectionId,
        config_revision: u64,
        engine_kind: EngineKind,
        host: impl Into<String>,
        port: u16,
        username: impl Into<String>,
        credential: EphemeralCredential,
        database: Option<String>,
        schema: Option<String>,
        tls_policy: TlsPolicy,
        ssh_policy: SshPolicy,
        ssh_credential: Option<EphemeralCredential>,
        safety_profile: SafetyProfile,
        purpose: SessionPurpose,
        timezone_policy: Option<String>,
    ) -> Self {
        Self {
            connection_id,
            config_revision,
            engine_kind,
            endpoint: ConnectionEndpoint::Tcp {
                host: host.into(),
                port,
                username: username.into(),
                tls_policy,
                ssh_policy,
                credential_ref: None,
            },
            credential,
            database,
            schema,
            ssh_credential,
            safety_profile,
            purpose,
            timezone_policy,
        }
    }
}

/// Streaming batch and preview limits enforced uniformly across drivers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatchLimits {
    pub max_rows: usize,
    pub max_bytes: usize,
    pub max_total_rows: Option<u64>,
    pub preview_threshold_bytes: usize,
}

impl Default for BatchLimits {
    fn default() -> Self {
        Self {
            max_rows: 512,
            max_bytes: 1024 * 1024,
            max_total_rows: Some(10_000),
            preview_threshold_bytes: DEFAULT_PREVIEW_THRESHOLD_BYTES,
        }
    }
}

/// Backpressure control signal returned by `BatchSink::send_batch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchFlow {
    Continue,
    StopTruncated,
    StopCancelled,
}

/// Terminal summary produced by `DriverSession::execute_streaming`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamFinishSummary {
    pub total_rows: u64,
    pub truncated: bool,
    pub cancelled: bool,
    pub protocol_dirty: bool,
}

/// Outcome of dispatching an out-of-band server cancel command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CancelDispatchOutcome {
    Dispatched,
    AlreadyFinished,
    BlockedByPolicy { reason: String },
}

/// Backpressure-aware batch receiver implemented by `tableray-runtime` (bounded `mpsc(2)`).
pub trait BatchSink: Send {
    fn send_batch<'a>(
        &'a mut self,
        batch: TypedBatch,
    ) -> BoxFuture<'a, Result<BatchFlow, EngineError>>;
}

/// Generation-bound cancellation handle for an active physical database session.
pub trait DriverCancelHandle: Send + Sync {
    fn session_gen(&self) -> SessionGeneration;
    fn backend_id(&self) -> String;
    fn cancel_in_flight<'a>(&'a self) -> BoxFuture<'a, Result<CancelDispatchOutcome, EngineError>>;
}

/// Single isolated physical database session managed exclusively by `tableray-runtime`.
pub trait DriverSession: Send {
    fn engine_kind(&self) -> EngineKind;
    fn session_gen(&self) -> SessionGeneration;
    fn purpose(&self) -> SessionPurpose;
    fn session_tz(&self) -> &str;
    fn backend_id(&self) -> String;
    fn transaction_state(&self) -> TransactionState;
    fn current_database(&self) -> Option<String>;
    fn current_search_path(&self) -> Option<String>;
    fn cancel_handle(&self) -> Arc<dyn DriverCancelHandle>;

    /// Handshake-cached `CapabilityMatrix` for zero-roundtrip engine write hard-gating (`ADR-0014`).
    fn cached_capability_matrix(&self) -> Option<CapabilityMatrix> {
        None
    }

    /// Probes server version, account context, and five-state `CapabilityMatrix`.
    fn inspect_capabilities<'a>(
        &'a mut self,
    ) -> BoxFuture<'a, Result<CapabilityMatrix, EngineError>>;

    /// Lazily lists visible databases / catalogs without traversing tables.
    fn list_databases<'a>(&'a mut self) -> BoxFuture<'a, Result<Vec<DatabaseEntry>, EngineError>>;

    /// Lazily lists schema namespaces inside a database (PostgreSQL only; MySQL returns empty).
    fn list_schemas<'a>(
        &'a mut self,
        database: &'a str,
    ) -> BoxFuture<'a, Result<Vec<SchemaNamespaceEntry>, EngineError>>;

    /// Lazily lists tables and views within a single database (+ optional schema namespace).
    fn list_objects<'a>(
        &'a mut self,
        connection_id: &'a ConnectionId,
        config_revision: u64,
        database: &'a str,
        schema: Option<&'a str>,
    ) -> BoxFuture<'a, Result<Vec<ObjectSummary>, EngineError>>;

    /// Inspects primary key columns, column metadata, and read-only structural flags for a table.
    fn describe_table_keys<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
    ) -> BoxFuture<'a, Result<TableKeyInfo, EngineError>>;

    /// Probes table- and column-level GUI editability capability (`blueprint.md §6.1`, `M3-01`).
    fn describe_table_edit_capability<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
    ) -> BoxFuture<'a, Result<TableEditCapability, EngineError>>;

    /// Lightweight existence check for a table/view (`Ok(true)` if visible in catalog, `Ok(false)` if absent).
    /// Network, authentication, permission, or cancellation errors MUST be returned as `Err(EngineError)`.
    fn table_exists<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
    ) -> BoxFuture<'a, Result<bool, EngineError>>;

    /// Captures a complete single-table `TableSchemaSnapshot` (exact dialect DDL types, indexes,
    /// foreign keys, check constraints, triggers, and raw DDL; `blueprint.md §7.1`).
    fn capture_table_schema_snapshot<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
    ) -> BoxFuture<'a, Result<TableSchemaSnapshot, EngineError>>;

    /// Captures a whole-database, single-schema, or single-table `DatabaseSchemaSnapshot`
    /// using bounded batch catalog queries with zero N+1 round-trips (`plan-m5.md §3.1.2`).
    fn capture_database_schema_snapshot<'a>(
        &'a mut self,
        _endpoint: &'a CompareEndpointIdentity,
        _display: &'a CompareEndpointDisplay,
        _scope: &'a SnapshotScopeKind,
    ) -> BoxFuture<'a, Result<DatabaseSchemaSnapshot, EngineError>> {
        Box::pin(async {
            Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                "当前驱动会话未实现批量结构快照采集。",
                "请使用支持跨环境结构比较的 MySQL 或 PostgreSQL 驱动。",
            ))
        })
    }

    /// Executes a single approved whitelist DDL statement on an `Apply` session.
    /// Transport disconnect before explicit acknowledgement MUST return `ErrorCategory::UnknownCommit`.
    fn execute_ddl_step<'a>(&'a mut self, sql: &'a str) -> BoxFuture<'a, Result<(), EngineError>>;

    /// Executes a parameterized, stable-key paginated table browse query (`BrowseSpec`).
    fn browse_table<'a>(
        &'a mut self,
        spec: &'a BrowseSpec,
        key_info: &'a TableKeyInfo,
        preview_threshold: usize,
    ) -> BoxFuture<'a, Result<BrowsePageResult, EngineError>>;

    /// Executes one or more deterministically split SQL statements returning all result sets,
    /// preserving earlier completed result sets on partial failure and tracking `TransactionState`.
    fn execute_statements_multi<'a>(
        &'a mut self,
        statements: &'a [SqlStatementSpan],
        row_cap: Option<u64>,
        preview_threshold: usize,
    ) -> BoxFuture<'a, Result<MultiResultExecutionReport, EngineError>>;

    /// Explicitly commits the active transaction on this `Query` session.
    fn commit_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<TransactionState, EngineError>>;

    /// Explicitly rolls back the active (or PG-aborted) transaction on this `Query` session.
    fn rollback_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<TransactionState, EngineError>>;

    /// Executes a read-only SQL query streaming bounded `TypedBatch` chunks into `sink`.
    fn execute_streaming<'a>(
        &'a mut self,
        sql: &'a str,
        limits: BatchLimits,
        sink: &'a mut dyn BatchSink,
    ) -> BoxFuture<'a, Result<StreamFinishSummary, EngineError>>;

    /// Fetches the complete raw `TypedValue` for an `Unloaded` cell by exact `RowIdentity`.
    fn fetch_cell_full_value<'a>(
        &'a mut self,
        row_id: &'a RowIdentity,
        column_name: &'a str,
        max_bytes: usize,
    ) -> BoxFuture<'a, Result<TypedValue, EngineError>>;

    /// Starts a short write transaction on a dedicated `SessionPurpose::Apply` session (`ADR-0001`).
    fn begin_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>>;

    /// Locks the target row via `SELECT <cols> FROM <qualified_table> WHERE <pk> FOR UPDATE`
    /// and returns all requested columns decoded without truncation (`Ok(None)` = `RowAlreadyDeleted`).
    fn lock_and_read_row_for_update<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
        row_identity: &'a RowIdentity,
        columns_to_read: &'a [String],
    ) -> BoxFuture<'a, Result<Option<Vec<NamedTypedValue>>, EngineError>>;

    /// Reads the target row without holding write locks (used by `probe_verification`, `ADR-0002`).
    fn read_row_by_pk_readonly<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
        row_identity: &'a RowIdentity,
        columns_to_read: &'a [String],
    ) -> BoxFuture<'a, Result<Option<Vec<NamedTypedValue>>, EngineError>>;

    /// Updates ONLY `changed_cells` for the locked target row.
    fn execute_row_update<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
        row_identity: &'a RowIdentity,
        changed_cells: &'a [NamedTypedValue],
    ) -> BoxFuture<'a, Result<u64, EngineError>>;

    /// Deletes the locked target row by primary key.
    fn execute_row_delete<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
        row_identity: &'a RowIdentity,
    ) -> BoxFuture<'a, Result<u64, EngineError>>;

    /// Inserts a new row (omitting `TypedValue::DbDefault` columns so database defaults apply).
    fn execute_row_insert<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
        cells: &'a [NamedTypedValue],
    ) -> BoxFuture<'a, Result<u64, EngineError>>;

    /// Parameterized multi-row batch insert for CSV import (`M4-04`, strictly no server-side local file reads).
    fn execute_batch_insert<'a>(
        &'a mut self,
        _target: &'a ObjectIdentity,
        _column_names: &'a [String],
        _rows: &'a [Vec<TypedValue>],
        _conflict_strategy: ImportConflictStrategy,
    ) -> BoxFuture<'a, Result<u64, EngineError>> {
        Box::pin(async {
            Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Execute,
                KnownEffect::None,
                false,
                "当前驱动会话未实现批量参数化导入。",
                "请使用支持批量导入的 MySQL 或 PostgreSQL 驱动。",
            ))
        })
    }

    /// Sends `COMMIT` and awaits explicit acknowledgement; transport drop MUST return `UnknownCommit`.
    fn commit_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>>;

    /// Rolls back the active short `Apply` transaction.
    fn rollback_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>>;

    /// Verifies the underlying protocol stream is clean and ready for the next query.
    fn probe_reusable<'a>(&'a mut self) -> BoxFuture<'a, bool>;

    /// Gracefully closes the physical session and releases server resources.
    fn close(self: Box<Self>) -> BoxFuture<'static, Result<(), EngineError>>;
}

/// Compile-time registered database driver factory injected by `tableray-ffi` / `tableray-acceptance`.
pub trait DatabaseDriver: Send + Sync {
    fn descriptor(&self) -> DriverDescriptor;
    fn connect<'a>(
        &'a self,
        req: SessionConnectRequest,
        session_gen: SessionGeneration,
    ) -> BoxFuture<'a, Result<Box<dyn DriverSession>, EngineError>>;
}

/// Pure, I/O-free static dialect syntax primitive SPI (`ADR-0014`).
pub trait DialectSyntax: Send + Sync {
    fn engine_kind(&self) -> EngineKind;
    fn default_port(&self) -> u16;
    fn uses_schema_namespace(&self) -> bool;
    fn default_schema_name(&self) -> Option<&'static str>;
    fn requires_reconnect_on_database_switch(&self) -> bool;
    fn quote_identifier(&self, ident: &str) -> String;
    fn qualify_object(&self, target: &ObjectIdentity) -> String;
    /// 1-based parameter placeholder: MySQL returns `"?"`, PostgreSQL returns `"$1"`, `"$2"`, ...
    fn bind_placeholder(&self, one_based_index: usize) -> String;
    /// Case-insensitive LIKE operator: MySQL `"LIKE"`, PostgreSQL `"ILIKE"`.
    fn case_insensitive_like_op(&self) -> &'static str;
    fn supports_drop_table_cascade(&self) -> bool;
    /// Empty INSERT statement when all columns rely on database defaults.
    fn emit_empty_insert_sql(&self, qualified_table: &str) -> String;
    /// Empty dialect table metadata fallback used when post-DDL readback fails.
    fn empty_table_meta_fallback(&self) -> DialectTableMeta;
    /// Pure lexical profile for statement splitting.
    fn lexer_profile(&self) -> SqlLexerProfile;
    /// Formats a single `TypedValue` literal for human-readable grid draft preview SQL (no column meta).
    fn format_preview_literal(&self, value: &TypedValue) -> String;
    /// Optional `CREATE SCHEMA IF NOT EXISTS ...` statement for schema-namespaced engines (PG: Some, MySQL: None).
    fn create_schema_if_not_exists_sql(&self, _schema_name: &str) -> Option<String> {
        None
    }
    /// Optional target-database confirmation comment for exported migration scripts (MySQL: `USE ...`, PG: None).
    fn migration_target_db_hint(&self, _database: &str) -> Option<String> {
        None
    }
    /// Sample `CREATE TABLE` SQL used in the live Export Preview sheet.
    fn sample_preview_create_table_sql(&self) -> &'static str;
}

/// Pure dialect steps compiled by `DialectDdlPlanner` and assembled into `SingleTableDdlPlan` by `tableray-runtime`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledDdlSteps {
    pub steps: Vec<DdlPlanStep>,
    pub post_apply_target: ObjectIdentity,
    pub transaction_notice: String,
    pub warnings: Vec<String>,
}

/// Pure, I/O-free single-table DDL compiler SPI (`ADR-0014`).
pub trait DialectDdlPlanner: Send + Sync {
    fn engine_kind(&self) -> EngineKind;

    /// Whether DDL steps can be wrapped inside an explicit rollbackable transaction (PG: true, MySQL: false).
    fn supports_transactional_ddl(&self) -> bool;

    /// Compiles a `TableSchemaDraft` against its optional baseline `TableSchemaSnapshot` into ordered DDL steps.
    fn compile_alter_table_steps(
        &self,
        snapshot: Option<&TableSchemaSnapshot>,
        draft: &TableSchemaDraft,
        server_version: Option<&ServerVersion>,
        features: Option<&EngineFeatureFlags>,
    ) -> Result<CompiledDdlSteps, EngineError>;

    /// Compiles a `CreateTableDraft` into ordered DDL steps.
    fn compile_create_table_steps(
        &self,
        draft: &CreateTableDraft,
        server_version: Option<&ServerVersion>,
        features: Option<&EngineFeatureFlags>,
    ) -> Result<CompiledDdlSteps, EngineError>;
}

/// Pure, I/O-free dialect SQL dump & Copy-As emitter SPI (`ADR-0013`, `ADR-0014`).
///
/// Implemented by `tableray-mysql` and `tableray-postgres`, injected into `CoreEngineFacade`
/// by `tableray-ffi` and `tableray-acceptance` so `tableray-runtime` stays driver-free.
pub trait DialectSqlDumpEmitter: Send + Sync {
    fn engine_kind(&self) -> EngineKind;

    /// Whether table data rows are wrapped in explicit `BEGIN`/`COMMIT` blocks during SQL dump.
    fn wraps_table_data_in_tx(&self) -> bool;

    /// Default setting for `disable_foreign_key_checks` in quick SQL dumps.
    fn default_disable_foreign_key_checks(&self) -> bool;

    /// File header comment documenting dialect, source scope, timestamp, snapshot mode, and uncovered objects.
    fn emit_file_header(&self, ctx: &SqlDumpHeaderContext, opts: &SqlExportOptions) -> String;

    /// Session prologue (e.g., MySQL `SET NAMES` / `FOREIGN_KEY_CHECKS=0`; PG `standard_conforming_strings`).
    fn emit_session_prologue(&self, opts: &SqlExportOptions) -> String;

    /// Single-table DDL statements plus any `UncoveredSchemaItem`s not represented in the dump.
    fn emit_table_ddl(
        &self,
        snapshot: &TableSchemaSnapshot,
        opts: &SqlExportOptions,
    ) -> Result<(String, Vec<UncoveredSchemaItem>), EngineError>;

    /// Exact dialect SQL literal derived strictly from `TypedValue` and column metadata.
    fn format_typed_value_literal(
        &self,
        value: &TypedValue,
        column: &ColumnMeta,
    ) -> Result<String, EngineError>;

    /// Prefix of an `INSERT` statement (up to and including `VALUES `).
    fn emit_insert_prefix(
        &self,
        target: &ObjectIdentity,
        columns: &[ColumnMeta],
        opts: &SqlExportOptions,
    ) -> Result<String, EngineError>;

    /// Suffix terminating an `INSERT` statement (e.g., `;` or ` ON CONFLICT DO NOTHING;`).
    fn emit_insert_suffix(&self, opts: &SqlExportOptions) -> &'static str;

    /// Post-data statements for a single table (e.g., PostgreSQL `SELECT setval(...)`).
    fn emit_table_post_data(
        &self,
        snapshot: &TableSchemaSnapshot,
        opts: &SqlExportOptions,
    ) -> String;

    /// Session epilogue (e.g., restore `FOREIGN_KEY_CHECKS` and `COMMIT;`).
    fn emit_session_epilogue(&self, opts: &SqlExportOptions) -> String;

    /// Generates a single-row `UPDATE` statement for grid `Copy As -> SQL UPDATE` using PK values.
    fn emit_copy_update_statement(
        &self,
        target: &ObjectIdentity,
        pk_columns: &[ColumnMeta],
        pk_values: &[TypedValue],
        columns: &[ColumnMeta],
        values: &[TypedValue],
    ) -> Result<String, EngineError>;

    /// Statements executed on a dedicated `Browse` session to enter a read-only consistent snapshot.
    fn consistent_snapshot_begin_sql(&self) -> &'static [&'static str];

    /// Statement executed on the `Browse` session to close the consistent snapshot transaction.
    fn consistent_snapshot_end_sql(&self) -> &'static str;
}

/// Complete adapter bundle submitted by a single database engine crate to `CoreEngineFacade` (`ADR-0014`).
#[derive(Clone)]
pub struct EngineRegistration {
    pub driver: Arc<dyn DatabaseDriver>,
    pub syntax: Arc<dyn DialectSyntax>,
    pub ddl_planner: Arc<dyn DialectDdlPlanner>,
    pub normalizer: Arc<dyn DialectNormalizer>,
    pub migration_emitter: Arc<dyn DialectSqlEmitter>,
    pub sql_dump_emitter: Arc<dyn DialectSqlDumpEmitter>,
}

impl EngineRegistration {
    /// Verifies that all 6 adapters in this registration declare the exact same `EngineKind`.
    pub fn validate_consistency(&self) -> Result<EngineKind, EngineError> {
        let kind = self.driver.descriptor().engine_kind;
        let all_match = self.syntax.engine_kind() == kind
            && self.ddl_planner.engine_kind() == kind
            && self.normalizer.engine_kind() == kind
            && self.migration_emitter.engine_kind() == kind
            && self.sql_dump_emitter.engine_kind() == kind;
        if !all_match {
            return Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!(
                    "引擎注册包 `{}` 内部 SPI 的 EngineKind 不一致。",
                    kind.as_slug()
                ),
                "请检查驱动 crate 的 registration() 装配，确保 6 个适配器绑定同一 EngineKind。",
            ));
        }
        Ok(kind)
    }
}

/// Validates a SQL identifier before dialect quoting (rejects empty names and NUL bytes).
pub fn validate_sql_identifier(identifier: &str, label: &str) -> Result<(), EngineError> {
    if identifier.is_empty() || identifier.contains('\0') {
        return Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!("Invalid SQL {label} identifier."),
            "Select a valid table or column object before retrying.",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_sql_identifiers_against_empty_and_nul() {
        assert!(validate_sql_identifier("orders", "table").is_ok());
        assert!(validate_sql_identifier("order`item", "column").is_ok());
        assert!(validate_sql_identifier("", "table").is_err());
        assert!(validate_sql_identifier("bad\0name", "column").is_err());
    }
}
