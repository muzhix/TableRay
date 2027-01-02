//! Compile-time driver assembly and UniFFI bridge boundary (`tableray_ffi_v1`).
//!
//! All Swift callers consume this boundary exclusively via `Services/EngineClient` (ADR-0003).

mod m2_types;
mod m3_types;
mod m4_types;
mod m5_types;
mod schema_types;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;

pub use m2_types::*;
pub use m3_types::*;
pub use m4_types::*;
pub use m5_types::*;
pub use schema_types::*;

use tableray_domain::{
    CancelDispatchOutcome, ColumnMeta, ConnectionEndpoint, ConnectionId, DriverDescriptor,
    EndpointKind, EngineCatalogEntry, EngineCategory, EngineError, EngineKind, EphemeralCredential,
    ErrorCategory, ExecutionPhase, KnownEffect, NamedTypedValue, ObjectIdentity, ObjectType,
    ParsedConnectionUri, RowIdentity, RunEvent, RunState, SafetyProfile, SessionConnectRequest,
    SessionPurpose, TlsPolicy, TypedBatch, TypedRow, TypedValue,
};
use tableray_runtime::{
    CancelReceipt, CloseOutcome, CoreEngineConfig, CoreEngineFacade, EngineInfo, RunHandle,
    SessionHandle,
};

uniffi::setup_scaffolding!();

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiEngineKind {
    MySql,
    Postgres,
    MariaDb,
    Sqlite,
    DuckDb,
    LibSql,
    CockroachDb,
    Redshift,
    ClickHouse,
    Mssql,
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiEndpointKind {
    Tcp,
    LocalFile,
    CloudHttp,
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiEngineCategory {
    Relational,
    Embedded,
    Analytical,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiConnectionEndpoint {
    Tcp {
        host: String,
        port: u16,
        username: String,
        tls_policy: FfiTlsPolicy,
        ssh_policy: FfiSshPolicy,
        credential_ref: Option<String>,
    },
    LocalFile {
        file_path: String,
        open_read_only: bool,
        create_if_missing: bool,
        enable_foreign_keys: bool,
        busy_timeout_ms: u32,
    },
    CloudHttp {
        endpoint_url: String,
        username: Option<String>,
        tls_policy: FfiTlsPolicy,
        credential_ref: Option<String>,
        extra_params: HashMap<String, String>,
    },
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiEngineCatalogEntry {
    pub engine_kind: FfiEngineKind,
    pub display_name: String,
    pub short_label: String,
    pub category: FfiEngineCategory,
    pub supported_endpoints: Vec<FfiEndpointKind>,
    pub default_endpoint: FfiEndpointKind,
    pub default_port: Option<u16>,
    pub uses_schema_namespace: bool,
    pub default_schema_name: Option<String>,
    pub requires_reconnect_on_database_switch: bool,
    pub supports_timezone_policy: bool,
    pub is_analytical_read_only_first: bool,
    pub target_server_baseline: String,
    pub capability_summary: String,
    pub search_aliases: Vec<String>,
    pub uri_schemes: Vec<String>,
    pub is_compiled_enabled: bool,
    pub unavailable_hint: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiParsedConnectionUri {
    pub engine_kind: FfiEngineKind,
    pub endpoint: FfiConnectionEndpoint,
    pub suggested_name: String,
    pub default_database: Option<String>,
    pub password: Option<String>,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiSessionPurpose {
    Browse,
    Query,
    Metadata,
    Apply,
    Control,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiSafetyProfile {
    Standard,
    Protected,
    ReadOnlyGuard,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiTlsPolicy {
    VerifyFull { custom_ca_pem: Option<String> },
    VerifyCa { custom_ca_pem: Option<String> },
    RequiredNoVerify,
    Disabled,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiObjectType {
    Table,
    View,
    Index,
    Routine,
    Schema,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiObjectIdentity {
    pub connection_id: String,
    pub config_revision: u64,
    pub account_context: String,
    pub database: String,
    pub schema: Option<String>,
    pub object_type: FfiObjectType,
    pub object_name: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiNamedTypedValue {
    pub column_name: String,
    pub value: FfiTypedValue,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiRowIdentity {
    pub target: FfiObjectIdentity,
    pub pk_values: Vec<FfiNamedTypedValue>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSessionConnectRequest {
    pub connection_id: String,
    pub config_revision: u64,
    pub engine_kind: FfiEngineKind,
    pub endpoint: FfiConnectionEndpoint,
    pub password: String,
    pub database: Option<String>,
    pub schema: Option<String>,
    pub ssh_password: Option<String>,
    pub safety_profile: FfiSafetyProfile,
    pub purpose: FfiSessionPurpose,
    pub timezone_policy: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSessionHandle {
    pub session_id: u64,
    pub session_gen: u64,
    pub engine_kind: FfiEngineKind,
    pub purpose: FfiSessionPurpose,
    pub session_tz: String,
    pub backend_id: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiRunHandle {
    pub run_id: u64,
    pub session_id: u64,
    pub session_gen: u64,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiCancelDispatchOutcome {
    Dispatched,
    AlreadyFinished,
    BlockedByPolicy { reason: String },
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiCancelReceipt {
    pub run_id: u64,
    pub session_gen: u64,
    pub state: FfiRunState,
    pub outcome: FfiCancelDispatchOutcome,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiCloseOutcome {
    pub session_id: u64,
    pub closed: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDriverDescriptor {
    pub engine_kind: FfiEngineKind,
    pub driver_crate: String,
    pub target_server_baseline: String,
    pub default_port: u16,
    pub uses_schema_namespace: bool,
    pub default_schema_name: Option<String>,
    pub requires_reconnect_on_database_switch: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiEngineInfo {
    pub engine_version: String,
    pub contract_namespace: String,
    pub data_dir: String,
    pub drivers: Vec<FfiDriverDescriptor>,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiErrorCategory {
    Network,
    Auth,
    Permission,
    Syntax,
    Constraint,
    Conflict,
    Cancelled,
    Protocol,
    UnknownCommit,
    Internal,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiExecutionPhase {
    Connect,
    Prepare,
    Execute,
    Stream,
    Commit,
    Readback,
    Cancel,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiKnownEffect {
    None,
    Partial,
    Committed,
    Unknown,
}

#[derive(Debug, Clone, thiserror::Error, uniffi::Error)]
pub enum FfiError {
    #[error("[{category:?}/{phase:?}] {ui_detail}")]
    Engine {
        category: FfiErrorCategory,
        server_code: Option<u32>,
        sqlstate: Option<String>,
        phase: FfiExecutionPhase,
        known_effect: FfiKnownEffect,
        safe_to_retry: bool,
        next_action: String,
        ui_detail: String,
        diagnostic_detail: String,
    },
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiTypedValue {
    Null,
    EmptyString,
    Unloaded {
        byte_len: u64,
        preview: Option<String>,
    },
    DbDefault,
    Int64 {
        value: i64,
    },
    UInt64 {
        value: u64,
    },
    Decimal {
        raw: String,
        scale: u8,
    },
    Text {
        value: String,
    },
    Temporal {
        raw: String,
        precision: u8,
        tz_context: String,
    },
    Blob {
        bytes: Vec<u8>,
        total_len: u64,
    },
    Unknown {
        raw_bytes: Vec<u8>,
        dialect_type: String,
    },
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiColumnMeta {
    pub ordinal: u32,
    pub name: String,
    pub dialect_type: String,
    pub nullable: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiTypedRow {
    pub values: Vec<FfiTypedValue>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiTypedBatch {
    pub batch_seq: u64,
    pub columns: Vec<FfiColumnMeta>,
    pub rows: Vec<FfiTypedRow>,
    pub approx_bytes: u64,
    pub is_last: bool,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiRunState {
    Queued,
    Running,
    Streaming,
    Completed,
    Truncated,
    Failed,
    CancelRequested,
    Cancelled,
    UnknownAfterDisconnect,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiRunEvent {
    pub session_gen: u64,
    pub run_id: u64,
    pub seq: u64,
    pub state: FfiRunState,
    pub rows_read: u64,
    pub message: Option<String>,
}

/// Top-level UniFFI object owned by Swift `Services/EngineClient`.
#[derive(uniffi::Object)]
pub struct CoreEngineHandle {
    facade: CoreEngineFacade,
}

#[uniffi::export(async_runtime = "tokio")]
impl CoreEngineHandle {
    #[uniffi::constructor]
    pub fn new(data_dir: String) -> Result<Arc<Self>, FfiError> {
        let registrations = vec![
            #[cfg(feature = "engine-mysql")]
            tableray_mysql::registration(),
            #[cfg(feature = "engine-mysql")]
            tableray_mysql::mariadb_registration(),
            #[cfg(feature = "engine-postgres")]
            tableray_postgres::registration(),
            #[cfg(feature = "engine-postgres")]
            tableray_postgres::cockroach_registration(),
            #[cfg(feature = "engine-postgres")]
            tableray_postgres::redshift_registration(),
            #[cfg(feature = "engine-sqlite")]
            tableray_sqlite::registration(),
            #[cfg(feature = "engine-libsql")]
            tableray_libsql::registration(),
            #[cfg(feature = "engine-clickhouse")]
            tableray_clickhouse::registration(),
        ];

        let facade = CoreEngineFacade::initialize_with_engines(
            CoreEngineConfig::with_data_dir(data_dir),
            registrations,
        )
        .map_err(FfiError::from)?;
        Ok(Arc::new(Self { facade }))
    }

    pub fn engine_info(&self) -> FfiEngineInfo {
        self.facade.info().into()
    }

    pub fn ping(&self) -> String {
        format!("tableray_ffi_v1:{}", self.facade.info().engine_version)
    }

    // --- Live Dual-Engine Session & Query Streaming API ---

    pub async fn open_session(
        &self,
        req: FfiSessionConnectRequest,
    ) -> Result<FfiSessionHandle, FfiError> {
        let handle = self
            .facade
            .open_session(req.into())
            .await
            .map_err(FfiError::from)?;
        Ok(handle.into())
    }

    pub async fn close_session(&self, session_id: u64) -> Result<FfiCloseOutcome, FfiError> {
        let outcome = self
            .facade
            .close_session(session_id)
            .await
            .map_err(FfiError::from)?;
        Ok(outcome.into())
    }

    pub fn start_query(
        &self,
        session_id: u64,
        sql: String,
        row_cap: Option<u64>,
    ) -> Result<FfiRunHandle, FfiError> {
        let handle = self
            .facade
            .start_query(session_id, sql, row_cap)
            .map_err(FfiError::from)?;
        Ok(handle.into())
    }

    pub async fn cancel_run(&self, run_id: u64) -> Result<FfiCancelReceipt, FfiError> {
        let receipt = self
            .facade
            .cancel_run(run_id)
            .await
            .map_err(FfiError::from)?;
        Ok(receipt.into())
    }

    /// Pull-based long-poll event stream (ADR-0003) supporting both live & synthetic runs.
    pub async fn next_events(
        &self,
        run_id: u64,
        last_seq: u64,
    ) -> Result<Vec<FfiRunEvent>, FfiError> {
        let events = self
            .facade
            .next_synthetic_events(run_id, last_seq)
            .await
            .map_err(FfiError::from)?;
        Ok(events.into_iter().map(FfiRunEvent::from).collect())
    }

    /// Backpressure-aware next batch pull for live dual-engine `QueryRun`s (`None` on EOF).
    pub async fn read_next_live_batch(
        &self,
        run_id: u64,
    ) -> Result<Option<FfiTypedBatch>, FfiError> {
        let batch = self
            .facade
            .read_next_live_batch(run_id)
            .await
            .map_err(FfiError::from)?;
        Ok(batch.map(FfiTypedBatch::from))
    }

    pub fn live_run_error(&self, run_id: u64) -> Option<FfiError> {
        self.facade.live_run_error(run_id).map(FfiError::from)
    }

    /// On-demand full cell value reload by `RowIdentity` (bypasses 4 KiB preview truncation).
    pub async fn fetch_cell_full_value(
        &self,
        session_id: u64,
        row_id: FfiRowIdentity,
        column_name: String,
    ) -> Result<FfiTypedValue, FfiError> {
        let val = self
            .facade
            .fetch_cell_full_value(session_id, row_id.into(), column_name)
            .await
            .map_err(FfiError::from)?;
        Ok(val.into())
    }

    pub fn close_result(&self, run_id: u64) -> bool {
        self.facade.close_result(run_id)
    }

    // --- Synthetic S2 Stream API ---

    pub fn start_synthetic_stream(
        &self,
        total_rows: u64,
        column_count: u32,
    ) -> Result<u64, FfiError> {
        self.facade
            .start_synthetic_stream(total_rows, column_count)
            .map_err(FfiError::from)
    }

    /// Bounded batch transfer (`<= 512 rows` or `<= 1 MiB` whichever comes first) for synthetic streams.
    pub fn read_batch(
        &self,
        run_id: u64,
        cursor: u64,
        max_rows: u32,
        max_bytes: u64,
    ) -> Result<FfiTypedBatch, FfiError> {
        let batch = self
            .facade
            .read_synthetic_batch(run_id, cursor, max_rows as usize, max_bytes as usize)
            .map_err(FfiError::from)?;
        Ok(batch.into())
    }

    pub fn close_stream(&self, run_id: u64) -> bool {
        self.facade.close_synthetic_stream(run_id)
    }

    pub fn list_engine_catalog(&self) -> Vec<FfiEngineCatalogEntry> {
        self.facade
            .list_engine_catalog()
            .into_iter()
            .map(Into::into)
            .collect()
    }

    pub fn parse_connection_uri(&self, uri: String) -> Result<FfiParsedConnectionUri, FfiError> {
        CoreEngineFacade::parse_connection_uri(&uri)
            .map(Into::into)
            .map_err(FfiError::from)
    }

    // --- M2 Connection Profiles, Layout, History & Verification API ---

    pub fn list_profiles(&self) -> Result<Vec<FfiConnectionProfile>, FfiError> {
        let profiles = self.facade.list_profiles().map_err(FfiError::from)?;
        Ok(profiles.into_iter().map(Into::into).collect())
    }

    pub fn save_profile(&self, draft: FfiProfileDraft) -> Result<FfiSaveProfileResult, FfiError> {
        let res = self
            .facade
            .save_profile(draft.into())
            .map_err(FfiError::from)?;
        Ok(res.into())
    }

    pub fn delete_profile(&self, connection_id: String) -> Result<bool, FfiError> {
        self.facade
            .delete_profile(&connection_id)
            .map_err(FfiError::from)
    }

    pub async fn test_connection(&self, req: FfiSessionConnectRequest) -> FfiConnectionTestResult {
        self.facade.test_connection(req.into()).await.into()
    }

    pub fn export_profiles_sanitized(&self, selected_ids: Vec<String>) -> Result<String, FfiError> {
        let ids: Vec<ConnectionId> = selected_ids.into_iter().map(ConnectionId).collect();
        self.facade
            .export_profiles_sanitized(&ids)
            .map_err(FfiError::from)
    }

    pub fn import_profiles_sanitized(
        &self,
        json_payload: String,
    ) -> Result<Vec<FfiConnectionProfile>, FfiError> {
        let imported = self
            .facade
            .import_profiles_sanitized(&json_payload)
            .map_err(FfiError::from)?;
        Ok(imported.into_iter().map(Into::into).collect())
    }

    pub fn load_workspace_layout(
        &self,
        connection_id: String,
    ) -> Result<Option<FfiWorkspaceLayoutRecord>, FfiError> {
        let layout = self
            .facade
            .load_workspace_layout(&connection_id)
            .map_err(FfiError::from)?;
        Ok(layout.map(Into::into))
    }

    pub fn save_workspace_layout(
        &self,
        connection_id: String,
        open_documents_json: String,
        table_view_prefs_json: String,
        panel_geometry_json: String,
    ) -> Result<FfiWorkspaceLayoutRecord, FfiError> {
        let saved = self
            .facade
            .save_workspace_layout(
                ConnectionId(connection_id),
                open_documents_json,
                table_view_prefs_json,
                panel_geometry_json,
            )
            .map_err(FfiError::from)?;
        Ok(saved.into())
    }

    pub fn list_query_history(
        &self,
        connection_id: Option<String>,
        limit: u32,
    ) -> Result<Vec<FfiQueryHistoryEntry>, FfiError> {
        let entries = self
            .facade
            .list_query_history(connection_id, limit)
            .map_err(FfiError::from)?;
        Ok(entries.into_iter().map(Into::into).collect())
    }

    pub fn search_query_history(
        &self,
        connection_id: String,
        database_filter: Option<String>,
        status_filter: Option<String>,
        search_text: Option<String>,
        limit: u32,
        offset: u32,
    ) -> Result<FfiQueryHistoryPage, FfiError> {
        let page = self
            .facade
            .search_query_history(
                connection_id,
                database_filter,
                status_filter,
                search_text,
                limit,
                offset,
            )
            .map_err(FfiError::from)?;
        Ok(page.into())
    }

    pub fn delete_query_history_entry(&self, history_id: String) -> Result<(), FfiError> {
        self.facade
            .delete_query_history_entry(history_id)
            .map_err(FfiError::from)
    }

    pub fn clear_query_history(&self, connection_id: String) -> Result<u64, FfiError> {
        self.facade
            .clear_query_history(connection_id)
            .map_err(FfiError::from)
    }

    pub fn list_saved_queries(
        &self,
        connection_id: String,
        engine_kind: FfiEngineKind,
        search_text: Option<String>,
        database_filter: Option<String>,
    ) -> Result<Vec<FfiSavedQueryEntry>, FfiError> {
        let items = self
            .facade
            .list_saved_queries(
                connection_id,
                engine_kind.into(),
                search_text,
                database_filter,
            )
            .map_err(FfiError::from)?;
        Ok(items.into_iter().map(Into::into).collect())
    }

    pub fn upsert_saved_query(
        &self,
        draft: FfiSavedQueryDraft,
    ) -> Result<FfiSavedQueryEntry, FfiError> {
        let saved = self
            .facade
            .upsert_saved_query(draft.into())
            .map_err(FfiError::from)?;
        Ok(saved.into())
    }

    pub fn touch_saved_query_opened(&self, saved_query_id: String) -> Result<(), FfiError> {
        self.facade
            .touch_saved_query_opened(saved_query_id)
            .map_err(FfiError::from)
    }

    pub fn delete_saved_query(&self, saved_query_id: String) -> Result<(), FfiError> {
        self.facade
            .delete_saved_query(saved_query_id)
            .map_err(FfiError::from)
    }

    pub fn list_recent_sql_files(
        &self,
        connection_id: String,
        limit: u32,
    ) -> Result<Vec<FfiRecentSqlFileEntry>, FfiError> {
        let items = self
            .facade
            .list_recent_sql_files(connection_id, limit)
            .map_err(FfiError::from)?;
        Ok(items.into_iter().map(Into::into).collect())
    }

    pub fn record_recent_sql_file(
        &self,
        connection_id: String,
        file_path: String,
        display_name: String,
    ) -> Result<FfiRecentSqlFileEntry, FfiError> {
        let saved = self
            .facade
            .record_recent_sql_file(ConnectionId(connection_id), file_path, display_name)
            .map_err(FfiError::from)?;
        Ok(saved.into())
    }

    pub fn remove_recent_sql_file(&self, recent_file_id: String) -> Result<(), FfiError> {
        self.facade
            .remove_recent_sql_file(recent_file_id)
            .map_err(FfiError::from)
    }

    pub fn clear_recent_sql_files(&self, connection_id: String) -> Result<(), FfiError> {
        self.facade
            .clear_recent_sql_files(connection_id)
            .map_err(FfiError::from)
    }

    pub fn list_open_verifications(&self) -> Result<Vec<FfiVerificationItem>, FfiError> {
        let items = self
            .facade
            .list_open_verifications()
            .map_err(FfiError::from)?;
        Ok(items.into_iter().map(Into::into).collect())
    }

    pub fn clear_verification_manually(
        &self,
        verification_id: String,
        reason: String,
    ) -> Result<FfiVerificationItem, FfiError> {
        let cleared = self
            .facade
            .clear_verification_manually(&verification_id, &reason)
            .map_err(FfiError::from)?;
        Ok(cleared.into())
    }

    // --- M2 Lazy Metadata & Stable-Key Pagination API ---

    pub async fn inspect_capabilities(
        &self,
        session_id: u64,
    ) -> Result<FfiCapabilityMatrix, FfiError> {
        let caps = self
            .facade
            .inspect_capabilities(session_id)
            .await
            .map_err(FfiError::from)?;
        Ok(caps.into())
    }

    pub async fn list_databases(&self, session_id: u64) -> Result<Vec<FfiDatabaseEntry>, FfiError> {
        let dbs = self
            .facade
            .list_databases(session_id)
            .await
            .map_err(FfiError::from)?;
        Ok(dbs.into_iter().map(Into::into).collect())
    }

    pub async fn list_schemas(
        &self,
        session_id: u64,
        database: String,
    ) -> Result<Vec<FfiSchemaNamespaceEntry>, FfiError> {
        let schemas = self
            .facade
            .list_schemas(session_id, database)
            .await
            .map_err(FfiError::from)?;
        Ok(schemas.into_iter().map(Into::into).collect())
    }

    pub async fn list_objects(
        &self,
        session_id: u64,
        connection_id: String,
        config_revision: u64,
        database: String,
        schema: Option<String>,
    ) -> Result<Vec<FfiObjectSummary>, FfiError> {
        let objs = self
            .facade
            .list_objects(
                session_id,
                ConnectionId(connection_id),
                config_revision,
                database,
                schema,
            )
            .await
            .map_err(FfiError::from)?;
        Ok(objs.into_iter().map(Into::into).collect())
    }

    pub async fn describe_table_keys(
        &self,
        session_id: u64,
        target: FfiObjectIdentity,
    ) -> Result<FfiTableKeyInfo, FfiError> {
        let info = self
            .facade
            .describe_table_keys(session_id, target.into())
            .await
            .map_err(FfiError::from)?;
        Ok(info.into())
    }

    pub async fn browse_table(
        &self,
        session_id: u64,
        spec: FfiBrowseSpec,
    ) -> Result<FfiBrowsePageResult, FfiError> {
        let page = self
            .facade
            .browse_table(session_id, spec.into())
            .await
            .map_err(FfiError::from)?;
        Ok(page.into())
    }

    // --- M2 Multi-Resultset SQL Execution & Explicit Transaction Control ---

    pub async fn execute_sql_multi(
        &self,
        session_id: u64,
        engine_kind: FfiEngineKind,
        full_sql: String,
        scope: FfiExecScope,
        row_cap: Option<u64>,
    ) -> Result<FfiMultiResultExecutionReport, FfiError> {
        let report = self
            .facade
            .execute_sql_multi(
                session_id,
                engine_kind.into(),
                &full_sql,
                scope.into(),
                row_cap,
            )
            .await
            .map_err(FfiError::from)?;
        Ok(report.into())
    }

    pub async fn commit_tx(&self, session_id: u64) -> Result<FfiTransactionState, FfiError> {
        let state = self
            .facade
            .commit_tx(session_id)
            .await
            .map_err(FfiError::from)?;
        Ok(state.into())
    }

    pub async fn rollback_tx(&self, session_id: u64) -> Result<FfiTransactionState, FfiError> {
        let state = self
            .facade
            .rollback_tx(session_id)
            .await
            .map_err(FfiError::from)?;
        Ok(state.into())
    }

    pub async fn session_status(
        &self,
        session_id: u64,
    ) -> Result<FfiSessionStatusSnapshot, FfiError> {
        let snap = self
            .facade
            .session_status(session_id)
            .await
            .map_err(FfiError::from)?;
        Ok(snap.into())
    }

    // --- M3 Controlled Row Editing, Verification & Export / Task Center API ---

    pub async fn describe_table_edit_capability(
        &self,
        session_id: u64,
        target: FfiObjectIdentity,
    ) -> Result<FfiTableEditCapability, FfiError> {
        let cap = self
            .facade
            .describe_table_edit_capability(session_id, target.into())
            .await
            .map_err(FfiError::from)?;
        Ok(cap.into())
    }

    pub async fn prepare_row_changes(
        &self,
        session_id: u64,
        submission: FfiEditDraftSubmission,
    ) -> Result<FfiRowChangePlan, FfiError> {
        let plan = self
            .facade
            .prepare_row_changes(session_id, submission.into())
            .await
            .map_err(FfiError::from)?;
        Ok(plan.into())
    }

    pub async fn preview_row_changes(
        &self,
        session_id: u64,
        submission: FfiEditDraftSubmission,
    ) -> Result<FfiRowChangePlan, FfiError> {
        let plan = self
            .facade
            .preview_row_changes(session_id, submission.into())
            .await
            .map_err(FfiError::from)?;
        Ok(plan.into())
    }

    pub async fn apply_row_changes(
        &self,
        plan_id: String,
        approval: FfiWriteApproval,
        password: String,
        ssh_password: Option<String>,
    ) -> Result<FfiRowApplyOutcome, FfiError> {
        let out = self
            .facade
            .apply_row_changes_with_ssh(
                &plan_id,
                approval.into(),
                EphemeralCredential::new(password),
                ssh_password.map(EphemeralCredential::new),
            )
            .await
            .map_err(FfiError::from)?;
        Ok(out.into())
    }

    pub fn list_verifications(
        &self,
        include_resolved: bool,
    ) -> Result<Vec<FfiVerificationItem>, FfiError> {
        let items = self
            .facade
            .list_verifications(include_resolved)
            .map_err(FfiError::from)?;
        Ok(items.into_iter().map(Into::into).collect())
    }

    pub async fn probe_verification(
        &self,
        verification_id: String,
        password: String,
        ssh_password: Option<String>,
    ) -> Result<FfiVerificationProbeResult, FfiError> {
        let res = self
            .facade
            .probe_verification_with_ssh(
                &verification_id,
                EphemeralCredential::new(password),
                ssh_password.map(EphemeralCredential::new),
            )
            .await
            .map_err(FfiError::from)?;
        Ok(res.into())
    }

    pub fn resolve_verification_by_readback(
        &self,
        verification_id: String,
        note: String,
    ) -> Result<FfiVerificationItem, FfiError> {
        let item = self
            .facade
            .resolve_verification_by_readback(&verification_id, &note)
            .map_err(FfiError::from)?;
        Ok(item.into())
    }

    pub fn list_task_jobs(&self, limit: u32) -> Result<Vec<FfiTaskJobRecord>, FfiError> {
        let jobs = self.facade.list_task_jobs(limit).map_err(FfiError::from)?;
        Ok(jobs.into_iter().map(Into::into).collect())
    }

    pub fn list_task_receipts(
        &self,
        task_id: String,
    ) -> Result<Vec<FfiExecutionReceiptRecord>, FfiError> {
        let receipts = self
            .facade
            .list_task_receipts(&task_id)
            .map_err(FfiError::from)?;
        Ok(receipts.into_iter().map(Into::into).collect())
    }

    pub fn cancel_task(&self, task_id: String) -> bool {
        self.facade.cancel_task(&task_id)
    }

    pub fn attention_summary(&self) -> Result<FfiAttentionSummary, FfiError> {
        let summary = self.facade.attention_summary().map_err(FfiError::from)?;
        Ok(summary.into())
    }

    pub fn preview_export_sample(&self, format: FfiExportFormat) -> FfiExportPreviewSample {
        self.facade.preview_export_sample(&format.into()).into()
    }

    pub fn format_rows_copy_as(&self, req: FfiCopyAsRequest) -> Result<String, FfiError> {
        self.facade
            .format_rows_copy_as(&req.into())
            .map_err(FfiError::from)
    }

    pub async fn start_export(
        &self,
        spec: FfiExportSpec,
        target_path: String,
        password: Option<String>,
        ssh_password: Option<String>,
    ) -> Result<FfiExportOutcome, FfiError> {
        let cred = password.map(EphemeralCredential::new);
        let ssh_cred = ssh_password.map(EphemeralCredential::new);
        let out = self
            .facade
            .start_export_with_ssh(spec.into(), Path::new(&target_path), cred, ssh_cred)
            .await
            .map_err(FfiError::from)?;
        Ok(out.into())
    }

    // --- Schema Snapshot, Index Inspection & Controlled Single-Table DDL (T04) ---

    pub async fn capture_table_schema(
        &self,
        session_id: u64,
        target: FfiObjectIdentity,
    ) -> Result<FfiTableSchemaSnapshot, FfiError> {
        let snap = self
            .facade
            .capture_table_schema_snapshot(session_id, target.into())
            .await
            .map_err(FfiError::from)?;
        Ok(snap.into())
    }

    pub fn preview_single_table_ddl_plan(
        &self,
        draft: FfiTableSchemaDraft,
    ) -> Result<FfiSingleTableDdlPlan, FfiError> {
        let plan = self
            .facade
            .preview_single_table_ddl_plan(&draft.into())
            .map_err(FfiError::from)?;
        Ok(plan.into())
    }

    pub fn prepare_single_table_ddl_plan(
        &self,
        draft: FfiTableSchemaDraft,
    ) -> Result<FfiSingleTableDdlPlan, FfiError> {
        let plan = self
            .facade
            .prepare_single_table_ddl_plan(&draft.into())
            .map_err(FfiError::from)?;
        Ok(plan.into())
    }

    pub async fn apply_single_table_ddl_plan(
        &self,
        plan_id: String,
        approval: FfiWriteApproval,
        password_or_token: String,
        ssh_password: Option<String>,
    ) -> Result<FfiDdlApplyOutcome, FfiError> {
        let cred = EphemeralCredential::new(password_or_token);
        let ssh_cred = ssh_password.map(EphemeralCredential::new);
        let outcome = self
            .facade
            .apply_single_table_ddl_plan_with_ssh(&plan_id, approval.into(), cred, ssh_cred)
            .await
            .map_err(FfiError::from)?;
        Ok(outcome.into())
    }

    // --- M4 CreateTable (`M4-03`) ---

    pub fn preview_create_table_plan(
        &self,
        draft: FfiCreateTableDraft,
    ) -> Result<FfiSingleTableDdlPlan, FfiError> {
        let plan = self
            .facade
            .preview_create_table_plan(&draft.into())
            .map_err(FfiError::from)?;
        Ok(plan.into())
    }

    pub fn prepare_create_table_plan(
        &self,
        draft: FfiCreateTableDraft,
    ) -> Result<FfiSingleTableDdlPlan, FfiError> {
        let plan = self
            .facade
            .prepare_create_table_plan(&draft.into())
            .map_err(FfiError::from)?;
        Ok(plan.into())
    }

    // --- M4 CSV Precheck & Fail-Fast Import (`M4-04`) ---

    pub async fn preview_csv_import(
        &self,
        session_id: u64,
        spec: FfiImportSpec,
    ) -> Result<FfiImportPrecheckReport, FfiError> {
        let report = self
            .facade
            .preview_csv_import(session_id, spec.into())
            .await
            .map_err(FfiError::from)?;
        Ok(report.into())
    }

    pub async fn start_csv_import(
        &self,
        spec: FfiImportSpec,
        approval: FfiWriteApproval,
        password_or_token: String,
        ssh_password: Option<String>,
    ) -> Result<FfiImportOutcome, FfiError> {
        let cred = EphemeralCredential::new(password_or_token);
        let ssh_cred = ssh_password.map(EphemeralCredential::new);
        let out = self
            .facade
            .start_csv_import_with_ssh(spec.into(), approval.into(), cred, ssh_cred)
            .await
            .map_err(FfiError::from)?;
        Ok(out.into())
    }

    pub fn export_import_remaining_csv(
        &self,
        task_id: String,
        output_path: String,
    ) -> Result<FfiRemainingCsvExportOutcome, FfiError> {
        let out = self
            .facade
            .export_import_remaining_csv(&task_id, &output_path)
            .map_err(FfiError::from)?;
        Ok(out.into())
    }

    // --- M4 ScriptRun (`M4-05`) ---

    pub async fn execute_script_run(
        &self,
        session_id: u64,
        connection_id: String,
        engine_kind: FfiEngineKind,
        full_sql: String,
        row_cap: Option<u64>,
    ) -> Result<FfiScriptRunReport, FfiError> {
        let report = self
            .facade
            .execute_script_run(
                session_id,
                ConnectionId(connection_id),
                engine_kind.into(),
                &full_sql,
                row_cap,
            )
            .await
            .map_err(FfiError::from)?;
        Ok(report.into())
    }

    // --- M5 Cross-Environment Schema Compare & PlanOnly Migration (`M5-06`) ---

    #[allow(clippy::too_many_arguments)]
    pub async fn capture_database_schema_snapshot(
        &self,
        connection_id: String,
        database: String,
        schema: Option<String>,
        scope: FfiSnapshotScopeKind,
        password_or_token: String,
        ssh_password: Option<String>,
        allow_local_store: bool,
    ) -> Result<FfiDatabaseSchemaSnapshot, FfiError> {
        let snap = self
            .facade
            .capture_database_schema_snapshot_for_profile_with_persistence(
                &connection_id,
                &database,
                schema.as_deref(),
                scope.into(),
                EphemeralCredential::new(password_or_token),
                ssh_password.map(EphemeralCredential::new),
                allow_local_store,
            )
            .await
            .map_err(FfiError::from)?;
        FfiDatabaseSchemaSnapshot::try_from(snap)
    }

    pub async fn list_profile_databases(
        &self,
        connection_id: String,
        password_or_token: String,
        ssh_password: Option<String>,
    ) -> Result<Vec<FfiDatabaseEntry>, FfiError> {
        let rows = self
            .facade
            .list_profile_databases(
                &connection_id,
                EphemeralCredential::new(password_or_token),
                ssh_password.map(EphemeralCredential::new),
            )
            .await
            .map_err(FfiError::from)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn list_profile_schemas(
        &self,
        connection_id: String,
        database: String,
        password_or_token: String,
        ssh_password: Option<String>,
    ) -> Result<Vec<FfiSchemaNamespaceEntry>, FfiError> {
        let rows = self
            .facade
            .list_profile_schemas(
                &connection_id,
                &database,
                EphemeralCredential::new(password_or_token),
                ssh_password.map(EphemeralCredential::new),
            )
            .await
            .map_err(FfiError::from)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn list_profile_tables(
        &self,
        connection_id: String,
        database: String,
        schema: Option<String>,
        password_or_token: String,
        ssh_password: Option<String>,
    ) -> Result<Vec<FfiObjectSummary>, FfiError> {
        let rows = self
            .facade
            .list_profile_tables(
                &connection_id,
                &database,
                schema.as_deref(),
                EphemeralCredential::new(password_or_token),
                ssh_password.map(EphemeralCredential::new),
            )
            .await
            .map_err(FfiError::from)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub fn load_schema_snapshot_from_json(
        &self,
        snapshot_json: String,
    ) -> Result<FfiDatabaseSchemaSnapshot, FfiError> {
        let snap = m5_types::parse_snapshot_json(&snapshot_json)?;
        FfiDatabaseSchemaSnapshot::try_from(snap)
    }

    pub fn diff_schema_snapshots(
        &self,
        desired_snapshot_json: String,
        target_snapshot_json: String,
        filter_metadata_only: bool,
    ) -> Result<FfiSchemaDiff, FfiError> {
        let desired = m5_types::parse_snapshot_json(&desired_snapshot_json)?;
        let target = m5_types::parse_snapshot_json(&target_snapshot_json)?;
        let diff = self
            .facade
            .diff_schema_snapshots(
                &desired,
                &target,
                &tableray_domain::SchemaCompareOptions {
                    filter_metadata_only,
                },
            )
            .map_err(FfiError::from)?;
        Ok(diff.into())
    }

    pub fn preview_migration_plan(
        &self,
        desired_snapshot_json: String,
        target_snapshot_json: String,
        request: FfiMigrationPlanRequest,
    ) -> Result<FfiMigrationPlan, FfiError> {
        let desired = m5_types::parse_snapshot_json(&desired_snapshot_json)?;
        let target = m5_types::parse_snapshot_json(&target_snapshot_json)?;
        let plan = self
            .facade
            .preview_migration_plan(&desired, &target, &request.into())
            .map_err(FfiError::from)?;
        FfiMigrationPlan::try_from(plan)
    }

    pub fn prepare_migration_plan(
        &self,
        desired_snapshot_json: String,
        target_snapshot_json: String,
        request: FfiMigrationPlanRequest,
    ) -> Result<FfiMigrationPlan, FfiError> {
        let desired = m5_types::parse_snapshot_json(&desired_snapshot_json)?;
        let target = m5_types::parse_snapshot_json(&target_snapshot_json)?;
        let plan = self
            .facade
            .prepare_migration_plan(&desired, &target, &request.into())
            .map_err(FfiError::from)?;
        FfiMigrationPlan::try_from(plan)
    }

    pub fn export_migration_bundle(
        &self,
        plan_json: String,
        output_path: String,
        bundle_mode: FfiMigrationBundleMode,
    ) -> Result<FfiMigrationBundleReceipt, FfiError> {
        let plan = m5_types::parse_migration_plan_json(&plan_json)?;
        let receipt = self
            .facade
            .export_migration_bundle(&plan, Path::new(&output_path), bundle_mode.into())
            .map_err(FfiError::from)?;
        Ok(receipt.into())
    }
}

/// Rust-side helper for headless tests and benchmarks.
pub fn assemble_engine(data_dir: String) -> Result<CoreEngineFacade, EngineError> {
    CoreEngineFacade::initialize_with_engines(
        CoreEngineConfig::with_data_dir(data_dir),
        vec![
            tableray_mysql::registration(),
            tableray_postgres::registration(),
        ],
    )
}

impl From<EngineKind> for FfiEngineKind {
    fn from(value: EngineKind) -> Self {
        match value {
            EngineKind::MySql => Self::MySql,
            EngineKind::Postgres => Self::Postgres,
            EngineKind::MariaDb => Self::MariaDb,
            EngineKind::Sqlite => Self::Sqlite,
            EngineKind::DuckDb => Self::DuckDb,
            EngineKind::LibSql => Self::LibSql,
            EngineKind::CockroachDb => Self::CockroachDb,
            EngineKind::Redshift => Self::Redshift,
            EngineKind::ClickHouse => Self::ClickHouse,
            EngineKind::Mssql => Self::Mssql,
        }
    }
}

impl From<FfiEngineKind> for EngineKind {
    fn from(value: FfiEngineKind) -> Self {
        match value {
            FfiEngineKind::MySql => Self::MySql,
            FfiEngineKind::Postgres => Self::Postgres,
            FfiEngineKind::MariaDb => Self::MariaDb,
            FfiEngineKind::Sqlite => Self::Sqlite,
            FfiEngineKind::DuckDb => Self::DuckDb,
            FfiEngineKind::LibSql => Self::LibSql,
            FfiEngineKind::CockroachDb => Self::CockroachDb,
            FfiEngineKind::Redshift => Self::Redshift,
            FfiEngineKind::ClickHouse => Self::ClickHouse,
            FfiEngineKind::Mssql => Self::Mssql,
        }
    }
}

impl From<EndpointKind> for FfiEndpointKind {
    fn from(value: EndpointKind) -> Self {
        match value {
            EndpointKind::Tcp => Self::Tcp,
            EndpointKind::LocalFile => Self::LocalFile,
            EndpointKind::CloudHttp => Self::CloudHttp,
        }
    }
}

impl From<EngineCategory> for FfiEngineCategory {
    fn from(value: EngineCategory) -> Self {
        match value {
            EngineCategory::Relational => Self::Relational,
            EngineCategory::Embedded => Self::Embedded,
            EngineCategory::Analytical => Self::Analytical,
        }
    }
}

impl From<ConnectionEndpoint> for FfiConnectionEndpoint {
    fn from(value: ConnectionEndpoint) -> Self {
        match value {
            ConnectionEndpoint::Tcp {
                host,
                port,
                username,
                tls_policy,
                ssh_policy,
                credential_ref,
            } => Self::Tcp {
                host,
                port,
                username,
                tls_policy: tls_policy.into(),
                ssh_policy: ssh_policy.into(),
                credential_ref,
            },
            ConnectionEndpoint::LocalFile {
                file_path,
                open_read_only,
                create_if_missing,
                enable_foreign_keys,
                busy_timeout_ms,
            } => Self::LocalFile {
                file_path,
                open_read_only,
                create_if_missing,
                enable_foreign_keys,
                busy_timeout_ms,
            },
            ConnectionEndpoint::CloudHttp {
                endpoint_url,
                username,
                tls_policy,
                credential_ref,
                extra_params,
            } => Self::CloudHttp {
                endpoint_url,
                username,
                tls_policy: tls_policy.into(),
                credential_ref,
                extra_params: extra_params.into_iter().collect(),
            },
        }
    }
}

impl From<FfiConnectionEndpoint> for ConnectionEndpoint {
    fn from(value: FfiConnectionEndpoint) -> Self {
        match value {
            FfiConnectionEndpoint::Tcp {
                host,
                port,
                username,
                tls_policy,
                ssh_policy,
                credential_ref,
            } => Self::Tcp {
                host,
                port,
                username,
                tls_policy: tls_policy.into(),
                ssh_policy: ssh_policy.into(),
                credential_ref,
            },
            FfiConnectionEndpoint::LocalFile {
                file_path,
                open_read_only,
                create_if_missing,
                enable_foreign_keys,
                busy_timeout_ms,
            } => Self::LocalFile {
                file_path,
                open_read_only,
                create_if_missing,
                enable_foreign_keys,
                busy_timeout_ms,
            },
            FfiConnectionEndpoint::CloudHttp {
                endpoint_url,
                username,
                tls_policy,
                credential_ref,
                extra_params,
            } => Self::CloudHttp {
                endpoint_url,
                username,
                tls_policy: tls_policy.into(),
                credential_ref,
                extra_params: extra_params.into_iter().collect::<BTreeMap<_, _>>(),
            },
        }
    }
}

impl From<EngineCatalogEntry> for FfiEngineCatalogEntry {
    fn from(v: EngineCatalogEntry) -> Self {
        Self {
            engine_kind: v.engine_kind.into(),
            display_name: v.display_name,
            short_label: v.short_label,
            category: v.category.into(),
            supported_endpoints: v.supported_endpoints.into_iter().map(Into::into).collect(),
            default_endpoint: v.default_endpoint.into(),
            default_port: v.default_port,
            uses_schema_namespace: v.uses_schema_namespace,
            default_schema_name: v.default_schema_name,
            requires_reconnect_on_database_switch: v.requires_reconnect_on_database_switch,
            supports_timezone_policy: v.supports_timezone_policy,
            is_analytical_read_only_first: v.is_analytical_read_only_first,
            target_server_baseline: v.target_server_baseline,
            capability_summary: v.capability_summary,
            search_aliases: v.search_aliases,
            uri_schemes: v.uri_schemes,
            is_compiled_enabled: v.is_compiled_enabled,
            unavailable_hint: v.unavailable_hint,
        }
    }
}

impl From<ParsedConnectionUri> for FfiParsedConnectionUri {
    fn from(v: ParsedConnectionUri) -> Self {
        Self {
            engine_kind: v.engine_kind.into(),
            endpoint: v.endpoint.into(),
            suggested_name: v.suggested_name,
            default_database: v.default_database,
            password: v.password.map(|p| p.expose_secret().to_owned()),
        }
    }
}

impl From<SessionPurpose> for FfiSessionPurpose {
    fn from(value: SessionPurpose) -> Self {
        match value {
            SessionPurpose::Browse => Self::Browse,
            SessionPurpose::Query => Self::Query,
            SessionPurpose::Metadata => Self::Metadata,
            SessionPurpose::Apply => Self::Apply,
            SessionPurpose::Control => Self::Control,
        }
    }
}

impl From<FfiSessionPurpose> for SessionPurpose {
    fn from(value: FfiSessionPurpose) -> Self {
        match value {
            FfiSessionPurpose::Browse => Self::Browse,
            FfiSessionPurpose::Query => Self::Query,
            FfiSessionPurpose::Metadata => Self::Metadata,
            FfiSessionPurpose::Apply => Self::Apply,
            FfiSessionPurpose::Control => Self::Control,
        }
    }
}

impl From<FfiSafetyProfile> for SafetyProfile {
    fn from(value: FfiSafetyProfile) -> Self {
        match value {
            FfiSafetyProfile::Standard => Self::Standard,
            FfiSafetyProfile::Protected => Self::Protected,
            FfiSafetyProfile::ReadOnlyGuard => Self::ReadOnlyGuard,
        }
    }
}

impl From<FfiTlsPolicy> for TlsPolicy {
    fn from(value: FfiTlsPolicy) -> Self {
        match value {
            FfiTlsPolicy::VerifyFull { custom_ca_pem } => Self::VerifyFull { custom_ca_pem },
            FfiTlsPolicy::VerifyCa { custom_ca_pem } => Self::VerifyCa { custom_ca_pem },
            FfiTlsPolicy::RequiredNoVerify => Self::RequiredNoVerify,
            FfiTlsPolicy::Disabled => Self::Disabled,
        }
    }
}

impl From<FfiObjectType> for ObjectType {
    fn from(value: FfiObjectType) -> Self {
        match value {
            FfiObjectType::Table => Self::Table,
            FfiObjectType::View => Self::View,
            FfiObjectType::Index => Self::Index,
            FfiObjectType::Routine => Self::Routine,
            FfiObjectType::Schema => Self::Schema,
        }
    }
}

impl From<FfiObjectIdentity> for ObjectIdentity {
    fn from(v: FfiObjectIdentity) -> Self {
        Self {
            connection_id: ConnectionId(v.connection_id),
            config_revision: v.config_revision,
            account_context: v.account_context,
            database: v.database,
            schema: v.schema,
            object_type: v.object_type.into(),
            object_name: v.object_name,
        }
    }
}

impl From<FfiTypedValue> for TypedValue {
    fn from(v: FfiTypedValue) -> Self {
        match v {
            FfiTypedValue::Null => Self::Null,
            FfiTypedValue::EmptyString => Self::EmptyString,
            FfiTypedValue::Unloaded { byte_len, preview } => Self::Unloaded { byte_len, preview },
            FfiTypedValue::DbDefault => Self::DbDefault,
            FfiTypedValue::Int64 { value } => Self::Int64(value),
            FfiTypedValue::UInt64 { value } => Self::UInt64(value),
            FfiTypedValue::Decimal { raw, scale } => Self::Decimal { raw, scale },
            FfiTypedValue::Text { value } => Self::Text(value),
            FfiTypedValue::Temporal {
                raw,
                precision,
                tz_context,
            } => Self::Temporal {
                raw,
                precision,
                tz_context,
            },
            FfiTypedValue::Blob { bytes, total_len } => Self::Blob { bytes, total_len },
            FfiTypedValue::Unknown {
                raw_bytes,
                dialect_type,
            } => Self::Unknown {
                raw_bytes,
                dialect_type,
            },
        }
    }
}

impl From<FfiNamedTypedValue> for NamedTypedValue {
    fn from(v: FfiNamedTypedValue) -> Self {
        Self {
            column_name: v.column_name,
            value: v.value.into(),
        }
    }
}

impl From<FfiRowIdentity> for RowIdentity {
    fn from(v: FfiRowIdentity) -> Self {
        Self {
            target: v.target.into(),
            pk_values: v.pk_values.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<FfiSessionConnectRequest> for SessionConnectRequest {
    fn from(v: FfiSessionConnectRequest) -> Self {
        Self {
            connection_id: ConnectionId(v.connection_id),
            config_revision: v.config_revision,
            engine_kind: v.engine_kind.into(),
            endpoint: v.endpoint.into(),
            credential: EphemeralCredential::new(v.password),
            database: v.database,
            schema: v.schema,
            ssh_credential: v.ssh_password.map(EphemeralCredential::new),
            safety_profile: v.safety_profile.into(),
            purpose: v.purpose.into(),
            timezone_policy: v.timezone_policy,
        }
    }
}

impl From<SessionHandle> for FfiSessionHandle {
    fn from(h: SessionHandle) -> Self {
        Self {
            session_id: h.session_id,
            session_gen: h.session_gen.0,
            engine_kind: h.engine_kind.into(),
            purpose: h.purpose.into(),
            session_tz: h.session_tz,
            backend_id: h.backend_id,
        }
    }
}

impl From<RunHandle> for FfiRunHandle {
    fn from(h: RunHandle) -> Self {
        Self {
            run_id: h.run_id,
            session_id: h.session_id,
            session_gen: h.session_gen.0,
        }
    }
}

impl From<CancelDispatchOutcome> for FfiCancelDispatchOutcome {
    fn from(o: CancelDispatchOutcome) -> Self {
        match o {
            CancelDispatchOutcome::Dispatched => Self::Dispatched,
            CancelDispatchOutcome::AlreadyFinished => Self::AlreadyFinished,
            CancelDispatchOutcome::BlockedByPolicy { reason } => Self::BlockedByPolicy { reason },
        }
    }
}

impl From<CancelReceipt> for FfiCancelReceipt {
    fn from(r: CancelReceipt) -> Self {
        Self {
            run_id: r.run_id,
            session_gen: r.session_gen.0,
            state: r.state.into(),
            outcome: r.outcome.into(),
        }
    }
}

impl From<CloseOutcome> for FfiCloseOutcome {
    fn from(o: CloseOutcome) -> Self {
        Self {
            session_id: o.session_id,
            closed: o.closed,
        }
    }
}

impl From<DriverDescriptor> for FfiDriverDescriptor {
    fn from(d: DriverDescriptor) -> Self {
        Self {
            engine_kind: d.engine_kind.into(),
            driver_crate: d.driver_crate,
            target_server_baseline: d.target_server_baseline,
            default_port: d.default_port,
            uses_schema_namespace: d.uses_schema_namespace,
            default_schema_name: d.default_schema_name,
            requires_reconnect_on_database_switch: d.requires_reconnect_on_database_switch,
        }
    }
}

impl From<EngineInfo> for FfiEngineInfo {
    fn from(info: EngineInfo) -> Self {
        Self {
            engine_version: info.engine_version,
            contract_namespace: info.contract_namespace,
            data_dir: info.data_dir,
            drivers: info.drivers.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<EngineError> for FfiError {
    fn from(err: EngineError) -> Self {
        Self::Engine {
            category: match err.category {
                ErrorCategory::Network => FfiErrorCategory::Network,
                ErrorCategory::Auth => FfiErrorCategory::Auth,
                ErrorCategory::Permission => FfiErrorCategory::Permission,
                ErrorCategory::Syntax => FfiErrorCategory::Syntax,
                ErrorCategory::Constraint => FfiErrorCategory::Constraint,
                ErrorCategory::Conflict => FfiErrorCategory::Conflict,
                ErrorCategory::Cancelled => FfiErrorCategory::Cancelled,
                ErrorCategory::Protocol => FfiErrorCategory::Protocol,
                ErrorCategory::UnknownCommit => FfiErrorCategory::UnknownCommit,
                ErrorCategory::Internal => FfiErrorCategory::Internal,
            },
            server_code: err.server_code,
            sqlstate: err.sqlstate,
            phase: match err.phase {
                ExecutionPhase::Connect => FfiExecutionPhase::Connect,
                ExecutionPhase::Prepare => FfiExecutionPhase::Prepare,
                ExecutionPhase::Execute => FfiExecutionPhase::Execute,
                ExecutionPhase::Stream => FfiExecutionPhase::Stream,
                ExecutionPhase::Commit => FfiExecutionPhase::Commit,
                ExecutionPhase::Readback => FfiExecutionPhase::Readback,
                ExecutionPhase::Cancel => FfiExecutionPhase::Cancel,
            },
            known_effect: match err.known_effect {
                KnownEffect::None => FfiKnownEffect::None,
                KnownEffect::Partial => FfiKnownEffect::Partial,
                KnownEffect::Committed => FfiKnownEffect::Committed,
                KnownEffect::Unknown => FfiKnownEffect::Unknown,
            },
            safe_to_retry: err.safe_to_retry,
            next_action: err.next_action,
            ui_detail: err.ui_detail,
            diagnostic_detail: err.diagnostic_detail,
        }
    }
}

impl From<TypedValue> for FfiTypedValue {
    fn from(val: TypedValue) -> Self {
        match val {
            TypedValue::Null => Self::Null,
            TypedValue::EmptyString => Self::EmptyString,
            TypedValue::Unloaded { byte_len, preview } => Self::Unloaded { byte_len, preview },
            TypedValue::DbDefault => Self::DbDefault,
            TypedValue::Int64(value) => Self::Int64 { value },
            TypedValue::UInt64(value) => Self::UInt64 { value },
            TypedValue::Decimal { raw, scale } => Self::Decimal { raw, scale },
            TypedValue::Text(value) => Self::Text { value },
            TypedValue::Temporal {
                raw,
                precision,
                tz_context,
            } => Self::Temporal {
                raw,
                precision,
                tz_context,
            },
            TypedValue::Blob { bytes, total_len } => Self::Blob { bytes, total_len },
            TypedValue::Unknown {
                raw_bytes,
                dialect_type,
            } => Self::Unknown {
                raw_bytes,
                dialect_type,
            },
        }
    }
}

impl From<ColumnMeta> for FfiColumnMeta {
    fn from(c: ColumnMeta) -> Self {
        Self {
            ordinal: c.ordinal,
            name: c.name,
            dialect_type: c.dialect_type,
            nullable: c.nullable,
        }
    }
}

impl From<TypedRow> for FfiTypedRow {
    fn from(r: TypedRow) -> Self {
        Self {
            values: r.values.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<TypedBatch> for FfiTypedBatch {
    fn from(b: TypedBatch) -> Self {
        Self {
            batch_seq: b.batch_seq,
            columns: b.columns.into_iter().map(Into::into).collect(),
            rows: b.rows.into_iter().map(Into::into).collect(),
            approx_bytes: b.approx_bytes,
            is_last: b.is_last,
        }
    }
}

impl From<RunState> for FfiRunState {
    fn from(s: RunState) -> Self {
        match s {
            RunState::Queued => Self::Queued,
            RunState::Running => Self::Running,
            RunState::Streaming => Self::Streaming,
            RunState::Completed => Self::Completed,
            RunState::Truncated => Self::Truncated,
            RunState::Failed => Self::Failed,
            RunState::CancelRequested => Self::CancelRequested,
            RunState::Cancelled => Self::Cancelled,
            RunState::UnknownAfterDisconnect => Self::UnknownAfterDisconnect,
        }
    }
}

impl From<RunEvent> for FfiRunEvent {
    fn from(ev: RunEvent) -> Self {
        Self {
            session_gen: ev.session_gen.0,
            run_id: ev.run_id,
            seq: ev.seq,
            state: ev.state.into(),
            rows_read: ev.rows_read,
            message: ev.message,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tableray_domain::{
        CopyAsFormat, CopyAsRequest, ExportFormat, ExportScope, ExportSpec, SqlDumpContent,
        SqlExportOptions, SqlInsertStyle, UnloadedCellLocator,
    };

    fn make_temp_dir(label: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "tableray-ffi-{label}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn assembled_engine_previews_mysql_and_pg_sql_dumps_and_formats_copy_as() {
        let dir = make_temp_dir("preview");
        let engine = assemble_engine(dir.display().to_string()).expect("assemble");

        let mysql_preview = engine.preview_export_sample(&ExportFormat::SqlScript {
            options: SqlExportOptions {
                include_drop_table: true,
                ..SqlExportOptions::quick_dump(EngineKind::MySql, SqlDumpContent::StructureAndData)
            },
        });
        assert!(mysql_preview.preview_text.contains("SET NAMES utf8mb4;"));
        assert!(
            mysql_preview
                .preview_text
                .contains("DROP TABLE IF EXISTS `orders`;")
        );
        assert!(
            mysql_preview
                .preview_text
                .contains("INSERT INTO `orders` (`id`, `note`, `amount`) VALUES ")
        );

        let pg_preview = engine.preview_export_sample(&ExportFormat::SqlScript {
            options: SqlExportOptions {
                include_drop_table: true,
                drop_cascade: true,
                insert_style: SqlInsertStyle::InsertIgnore {
                    max_rows_per_stmt: 100,
                    max_bytes_per_stmt: 65536,
                },
                ..SqlExportOptions::quick_dump(
                    EngineKind::Postgres,
                    SqlDumpContent::StructureAndData,
                )
            },
        });
        assert!(
            pg_preview
                .preview_text
                .contains("DROP TABLE IF EXISTS \"public\".\"orders\" CASCADE;")
        );
        assert!(pg_preview.preview_text.contains("ON CONFLICT DO NOTHING;"));
        assert!(pg_preview.warnings.iter().any(|w| w.contains("CASCADE")));

        let target = ObjectIdentity {
            connection_id: ConnectionId("conn_1".to_owned()),
            config_revision: 1,
            account_context: "postgres@localhost".to_owned(),
            database: "sales".to_owned(),
            schema: Some("public".to_owned()),
            object_type: ObjectType::Table,
            object_name: "orders".to_owned(),
        };
        let cols = vec![
            ColumnMeta {
                ordinal: 0,
                name: "id".to_owned(),
                dialect_type: "bigint".to_owned(),
                nullable: false,
            },
            ColumnMeta {
                ordinal: 1,
                name: "note".to_owned(),
                dialect_type: "text".to_owned(),
                nullable: true,
            },
        ];
        let rows = vec![TypedRow {
            values: vec![
                TypedValue::Int64(99),
                TypedValue::Text("line1\nline2".to_owned()),
            ],
        }];
        let upd = engine
            .format_rows_copy_as(&CopyAsRequest {
                engine_kind: EngineKind::Postgres,
                target: Some(target),
                columns: cols,
                rows,
                primary_key_columns: vec!["id".to_owned()],
                format: CopyAsFormat::SqlUpdate,
            })
            .expect("pg copy update");
        assert_eq!(
            upd,
            "UPDATE \"public\".\"orders\" SET \"note\" = 'line1\nline2' WHERE \"id\" = 99;"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn selection_export_with_unloaded_locator_refuses_silent_truncation_without_connection() {
        let dir = make_temp_dir("unloaded");
        let engine = assemble_engine(dir.display().to_string()).expect("assemble");
        let out_path = dir.join("sel.sql");
        let target = ObjectIdentity {
            connection_id: ConnectionId("conn_1".to_owned()),
            config_revision: 1,
            account_context: "root@localhost".to_owned(),
            database: "sales".to_owned(),
            schema: None,
            object_type: ObjectType::Table,
            object_name: "orders".to_owned(),
        };
        let spec = ExportSpec {
            scope: ExportScope::Selection {
                connection_id: None,
                config_revision: None,
                source_identity: Some(target.clone()),
                columns: vec![ColumnMeta {
                    ordinal: 0,
                    name: "big_json".to_owned(),
                    dialect_type: "json".to_owned(),
                    nullable: true,
                }],
                rows: vec![TypedRow {
                    values: vec![TypedValue::Unloaded {
                        byte_len: 12000,
                        preview: Some("{\"trunc".to_owned()),
                    }],
                }],
                unloaded_locators: vec![UnloadedCellLocator {
                    row_index: 0,
                    column_ordinal: 0,
                    column_name: "big_json".to_owned(),
                    row_identity: RowIdentity {
                        target,
                        pk_values: vec![NamedTypedValue {
                            column_name: "id".to_owned(),
                            value: TypedValue::Int64(1),
                        }],
                    },
                }],
                selected_columns: None,
            },
            format: ExportFormat::SqlScript {
                options: SqlExportOptions::quick_dump(EngineKind::MySql, SqlDumpContent::DataOnly),
            },
            target_label: "sales.orders".to_owned(),
        };

        let res = engine.start_export(spec, &out_path, None).await;
        assert!(res.is_err());
        assert!(!out_path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
