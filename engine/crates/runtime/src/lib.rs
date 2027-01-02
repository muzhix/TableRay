//! Core TableRay runtime orchestration.
//!
//! Boundary: `CLOSED` crate. Must never depend on `tableray-mysql`,
//! `tableray-postgres`, `tableray-transport`, or Apple platform frameworks.

pub(crate) mod connection;
pub(crate) mod grid;
pub(crate) mod query;
pub(crate) mod schema;
pub(crate) mod session;
pub(crate) mod storage;
pub(crate) mod synthetic_stream;
pub(crate) mod task;
pub(crate) mod transfer;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use tableray_domain::{
    AttentionSummary, BatchLimits, BrowsePageResult, BrowseSpec, CapabilityMatrix,
    CompareEndpointDisplay, CompareEndpointIdentity, ConnectionId, ConnectionProfile,
    ConnectionTestResult, CopyAsRequest, DEFAULT_MAX_LARGE_CELL_BYTES, DatabaseDriver,
    DatabaseEntry, DatabaseSchemaSnapshot, DdlApplyOutcome, DialectDdlPlanner, DialectNormalizer,
    DialectSqlDumpEmitter, DialectSqlEmitter, DialectSyntax, DriverDescriptor, EditDraftSubmission,
    EngineCatalogEntry, EngineError, EngineKind, EngineRegistration, EphemeralCredential,
    ErrorCategory, ExecScope, ExecutionPhase, ExecutionReceiptRecord, ExportFormat, ExportOutcome,
    ExportPreviewSample, ExportSpec, KnownEffect, MigrationBundleMode, MigrationBundleReceipt,
    MigrationPlan, MigrationPlanRequest, MigrationRenderOptions, MultiResultExecutionReport,
    ObjectIdentity, ObjectSummary, ParsedConnectionUri, PlanBindingMode, RowApplyOutcome,
    RowChangePlan, RowIdentity, RunEvent, SafetyProfile, SchemaCompareOptions, SchemaDiff,
    SchemaNamespaceEntry, SessionConnectRequest, SessionGeneration, SessionPurpose,
    SingleTableDdlPlan, SnapshotScopeKind, SqlLexerProfile, TableEditCapability, TableKeyInfo,
    TableSchemaDraft, TableSchemaSnapshot, TaskJobRecord, TransactionState, TypedBatch, TypedValue,
    VerificationItem, VerificationProbeResult, WriteApproval, build_engine_catalog,
    compare_endpoints_forbid_local_persistence, parse_connection_uri,
    split_sql_statements_with_profile,
};

use crate::query::RunRegistry;
use crate::session::SessionRegistry;
use crate::storage::LocalStore;
use crate::synthetic_stream::SyntheticStreamRegistry;
use crate::task::manager::TaskManager;

pub use connection::{connect_request_from_profile, connect_request_from_profile_with_ssh};
pub use query::RunHandle;
pub use session::{CancelReceipt, CloseOutcome, SessionHandle, SessionStatusSnapshot};
pub use transfer::{ExportBenchSummary, write_csv_field_rfc4180};

/// Explicit initialization configuration supplied by the host shell or headless runner.
#[derive(Debug, Clone)]
pub struct CoreEngineConfig {
    pub data_dir: PathBuf,
    pub temp_cache_quota_mib: u32,
    pub batch_max_rows: usize,
    pub batch_max_bytes: usize,
    pub max_inflight_batches: usize,
    pub result_cache_cap_rows: u64,
}

impl CoreEngineConfig {
    #[must_use]
    pub fn with_data_dir(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            temp_cache_quota_mib: 256,
            batch_max_rows: 512,
            batch_max_bytes: 1024 * 1024,
            max_inflight_batches: 2,
            result_cache_cap_rows: 10_000,
        }
    }
}

/// Static engine metadata exposed to UI shells and headless diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineInfo {
    pub engine_version: String,
    pub contract_namespace: String,
    pub data_dir: String,
    pub drivers: Vec<DriverDescriptor>,
}

/// Top-level headless core engine facade.
pub struct CoreEngineFacade {
    config: CoreEngineConfig,
    drivers: Vec<DriverDescriptor>,
    store: Arc<LocalStore>,
    synthetic_streams: SyntheticStreamRegistry,
    runs: Arc<RunRegistry>,
    sessions: SessionRegistry,
    tasks: Arc<TaskManager>,
    syntaxes: HashMap<EngineKind, Arc<dyn DialectSyntax>>,
    ddl_planners: HashMap<EngineKind, Arc<dyn DialectDdlPlanner>>,
    normalizers: HashMap<EngineKind, Arc<dyn DialectNormalizer>>,
    sql_emitters: HashMap<EngineKind, Arc<dyn DialectSqlEmitter>>,
    sql_dump_emitters: HashMap<EngineKind, Arc<dyn DialectSqlDumpEmitter>>,
}

impl std::fmt::Debug for CoreEngineFacade {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoreEngineFacade")
            .field("config", &self.config)
            .field("drivers", &self.drivers)
            .field("active_sessions", &self.sessions.active_session_count())
            .finish()
    }
}

impl CoreEngineFacade {
    /// Initializes the runtime with unified `EngineRegistration` bundles (`ADR-0014`).
    /// Validates that all 6 SPI adapters within each registration declare the same `EngineKind`.
    pub fn initialize_with_engines(
        config: CoreEngineConfig,
        registrations: Vec<EngineRegistration>,
    ) -> Result<Self, EngineError> {
        let mut drivers = Vec::with_capacity(registrations.len());
        let mut driver_impls = Vec::with_capacity(registrations.len());
        let mut syntax_impls = Vec::with_capacity(registrations.len());
        let mut ddl_planner_impls = Vec::with_capacity(registrations.len());
        let mut normalizer_impls = Vec::with_capacity(registrations.len());
        let mut emitter_impls = Vec::with_capacity(registrations.len());
        let mut dump_emitter_impls = Vec::with_capacity(registrations.len());

        for reg in registrations {
            reg.validate_consistency()?;
            drivers.push(reg.driver.descriptor());
            driver_impls.push(reg.driver);
            syntax_impls.push(reg.syntax);
            ddl_planner_impls.push(reg.ddl_planner);
            normalizer_impls.push(reg.normalizer);
            emitter_impls.push(reg.migration_emitter);
            dump_emitter_impls.push(reg.sql_dump_emitter);
        }

        Self::init_internal(
            config,
            drivers,
            driver_impls,
            syntax_impls,
            ddl_planner_impls,
            normalizer_impls,
            emitter_impls,
            dump_emitter_impls,
        )
    }

    /// Initializes the runtime with static driver descriptors (lightweight tests / metadata-only).
    pub fn initialize(
        config: CoreEngineConfig,
        drivers: Vec<DriverDescriptor>,
    ) -> Result<Self, EngineError> {
        Self::init_internal(
            config,
            drivers,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )
    }

    /// Initializes the runtime with compile-time injected `DatabaseDriver` implementations (test helper).
    pub fn initialize_with_drivers(
        config: CoreEngineConfig,
        driver_impls: Vec<Arc<dyn DatabaseDriver>>,
    ) -> Result<Self, EngineError> {
        let descriptors = driver_impls.iter().map(|d| d.descriptor()).collect();
        Self::init_internal(
            config,
            descriptors,
            driver_impls,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )
    }

    /// Initializes the runtime with explicit SPI subsets (test helper).
    #[allow(clippy::too_many_arguments)]
    pub fn initialize_with_spi_adapters(
        config: CoreEngineConfig,
        driver_impls: Vec<Arc<dyn DatabaseDriver>>,
        syntax_impls: Vec<Arc<dyn DialectSyntax>>,
        ddl_planner_impls: Vec<Arc<dyn DialectDdlPlanner>>,
        normalizer_impls: Vec<Arc<dyn DialectNormalizer>>,
        emitter_impls: Vec<Arc<dyn DialectSqlEmitter>>,
        dump_emitter_impls: Vec<Arc<dyn DialectSqlDumpEmitter>>,
    ) -> Result<Self, EngineError> {
        let descriptors = driver_impls.iter().map(|d| d.descriptor()).collect();
        Self::init_internal(
            config,
            descriptors,
            driver_impls,
            syntax_impls,
            ddl_planner_impls,
            normalizer_impls,
            emitter_impls,
            dump_emitter_impls,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn init_internal(
        config: CoreEngineConfig,
        drivers: Vec<DriverDescriptor>,
        driver_impls: Vec<Arc<dyn DatabaseDriver>>,
        syntax_impls: Vec<Arc<dyn DialectSyntax>>,
        ddl_planner_impls: Vec<Arc<dyn DialectDdlPlanner>>,
        normalizer_impls: Vec<Arc<dyn DialectNormalizer>>,
        emitter_impls: Vec<Arc<dyn DialectSqlEmitter>>,
        dump_emitter_impls: Vec<Arc<dyn DialectSqlDumpEmitter>>,
    ) -> Result<Self, EngineError> {
        if config.data_dir.as_os_str().is_empty() {
            return Err(EngineError::new(
                ErrorCategory::Internal,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                "Engine data_dir must be explicitly configured.",
                "Pass a channel-isolated Application Support path or a temporary test directory.",
            ));
        }

        fs::create_dir_all(&config.data_dir).map_err(|err| {
            EngineError::new(
                ErrorCategory::Internal,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                format!("Failed to initialize engine data directory: {err}"),
                "Verify directory permissions and available disk space.",
            )
        })?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = fs::Permissions::from_mode(0o700);
            fs::set_permissions(&config.data_dir, perms).map_err(|err| {
                EngineError::new(
                    ErrorCategory::Internal,
                    ExecutionPhase::Connect,
                    KnownEffect::None,
                    false,
                    format!("Failed to set 0700 permissions on data directory: {err}"),
                    "Check filesystem ownership for the configured data directory.",
                )
            })?;
        }

        tracing::info!(
            phase = "init",
            driver_count = drivers.len(),
            "tableray-runtime initialized"
        );

        let store = Arc::new(LocalStore::open(&config.data_dir)?);
        let runs = Arc::new(RunRegistry::new());
        let sessions = SessionRegistry::new(
            driver_impls,
            Arc::clone(&store),
            Arc::clone(&runs),
            config.max_inflight_batches,
        );

        let tasks = Arc::new(TaskManager::new());

        let mut syntaxes = HashMap::new();
        for s in syntax_impls {
            syntaxes.insert(s.engine_kind(), s);
        }
        let mut ddl_planners = HashMap::new();
        for p in ddl_planner_impls {
            ddl_planners.insert(p.engine_kind(), p);
        }
        let mut normalizers = HashMap::new();
        for n in normalizer_impls {
            normalizers.insert(n.engine_kind(), n);
        }
        let mut sql_emitters = HashMap::new();
        for e in emitter_impls {
            sql_emitters.insert(e.engine_kind(), e);
        }
        let mut sql_dump_emitters = HashMap::new();
        for d in dump_emitter_impls {
            sql_dump_emitters.insert(d.engine_kind(), d);
        }

        Ok(Self {
            config,
            drivers,
            store,
            synthetic_streams: SyntheticStreamRegistry::new(),
            runs,
            sessions,
            tasks,
            syntaxes,
            ddl_planners,
            normalizers,
            sql_emitters,
            sql_dump_emitters,
        })
    }

    #[must_use]
    pub fn info(&self) -> EngineInfo {
        EngineInfo {
            engine_version: env!("CARGO_PKG_VERSION").to_owned(),
            contract_namespace: "tableray_ffi_v1".to_owned(),
            data_dir: self.config.data_dir.display().to_string(),
            drivers: self.drivers.clone(),
        }
    }

    /// Returns the full engine catalog merged with compile-time registered drivers (`ADR-0015`).
    #[must_use]
    pub fn list_engine_catalog(&self) -> Vec<EngineCatalogEntry> {
        build_engine_catalog(&self.drivers)
    }

    /// Parses a standard database connection URI into an engine, polymorphic endpoint, and ephemeral secret.
    pub fn parse_connection_uri(uri: &str) -> Result<ParsedConnectionUri, EngineError> {
        parse_connection_uri(uri)
    }

    #[must_use]
    pub fn config(&self) -> &CoreEngineConfig {
        &self.config
    }

    #[must_use]
    pub fn active_session_count(&self) -> usize {
        self.sessions.active_session_count()
    }

    #[must_use]
    pub fn store(&self) -> &Arc<LocalStore> {
        &self.store
    }

    // --- Local Storage & Profile / Layout / History / Verification API (M2-01) ---

    pub fn list_profiles(&self) -> Result<Vec<tableray_domain::ConnectionProfile>, EngineError> {
        self.store.list_profiles()
    }

    pub fn get_profile(
        &self,
        connection_id: &str,
    ) -> Result<Option<tableray_domain::ConnectionProfile>, EngineError> {
        self.store.get_profile(connection_id)
    }

    pub fn save_profile(
        &self,
        draft: tableray_domain::ProfileDraft,
    ) -> Result<tableray_domain::SaveProfileResult, EngineError> {
        self.store.save_profile(draft)
    }

    pub fn delete_profile(&self, connection_id: &str) -> Result<bool, EngineError> {
        self.store.delete_profile(connection_id)
    }

    pub fn load_workspace_layout(
        &self,
        connection_id: &str,
    ) -> Result<Option<tableray_domain::WorkspaceLayoutRecord>, EngineError> {
        self.store.load_workspace_layout(connection_id)
    }

    pub fn save_workspace_layout(
        &self,
        connection_id: tableray_domain::ConnectionId,
        open_documents_json: String,
        table_view_prefs_json: String,
        panel_geometry_json: String,
    ) -> Result<tableray_domain::WorkspaceLayoutRecord, EngineError> {
        self.store.save_workspace_layout(
            connection_id,
            open_documents_json,
            table_view_prefs_json,
            panel_geometry_json,
        )
    }

    pub fn list_query_history(
        &self,
        connection_id: Option<String>,
        limit: u32,
    ) -> Result<Vec<tableray_domain::QueryHistoryEntry>, EngineError> {
        self.store.list_query_history(connection_id, limit)
    }

    pub fn search_query_history(
        &self,
        connection_id: String,
        database_filter: Option<String>,
        status_filter: Option<String>,
        search_text: Option<String>,
        limit: u32,
        offset: u32,
    ) -> Result<tableray_domain::QueryHistoryPage, EngineError> {
        self.store.search_query_history(
            connection_id,
            database_filter,
            status_filter,
            search_text,
            limit,
            offset,
        )
    }

    pub fn delete_query_history_entry(&self, history_id: String) -> Result<(), EngineError> {
        self.store.delete_query_history_entry(history_id)
    }

    pub fn clear_query_history(&self, connection_id: String) -> Result<u64, EngineError> {
        self.store.clear_query_history(connection_id)
    }

    pub fn list_saved_queries(
        &self,
        connection_id: String,
        engine_kind: EngineKind,
        search_text: Option<String>,
        database_filter: Option<String>,
    ) -> Result<Vec<tableray_domain::SavedQueryEntry>, EngineError> {
        self.store
            .list_saved_queries(connection_id, engine_kind, search_text, database_filter)
    }

    pub fn upsert_saved_query(
        &self,
        draft: tableray_domain::SavedQueryDraft,
    ) -> Result<tableray_domain::SavedQueryEntry, EngineError> {
        self.store.upsert_saved_query(draft)
    }

    pub fn touch_saved_query_opened(&self, saved_query_id: String) -> Result<(), EngineError> {
        self.store.touch_saved_query_opened(saved_query_id)
    }

    pub fn delete_saved_query(&self, saved_query_id: String) -> Result<(), EngineError> {
        self.store.delete_saved_query(saved_query_id)
    }

    pub fn list_recent_sql_files(
        &self,
        connection_id: String,
        limit: u32,
    ) -> Result<Vec<tableray_domain::RecentSqlFileEntry>, EngineError> {
        self.store.list_recent_sql_files(connection_id, limit)
    }

    pub fn record_recent_sql_file(
        &self,
        connection_id: tableray_domain::ConnectionId,
        file_path: String,
        display_name: String,
    ) -> Result<tableray_domain::RecentSqlFileEntry, EngineError> {
        self.store
            .record_recent_sql_file(connection_id, file_path, display_name)
    }

    pub fn remove_recent_sql_file(&self, recent_file_id: String) -> Result<(), EngineError> {
        self.store.remove_recent_sql_file(recent_file_id)
    }

    pub fn clear_recent_sql_files(&self, connection_id: String) -> Result<(), EngineError> {
        self.store.clear_recent_sql_files(connection_id)
    }

    pub fn list_open_verifications(
        &self,
    ) -> Result<Vec<tableray_domain::VerificationItem>, EngineError> {
        self.store.list_open_verifications()
    }

    pub fn clear_verification_manually(
        &self,
        verification_id: &str,
        reason: &str,
    ) -> Result<tableray_domain::VerificationItem, EngineError> {
        self.store
            .clear_verification_manually(verification_id, reason)
    }

    // --- Connection Testing & Sanitized Portability (M2-02) ---

    pub async fn test_connection(&self, req: SessionConnectRequest) -> ConnectionTestResult {
        connection::test_connection(self.sessions.drivers_map(), req).await
    }

    pub fn export_profiles_sanitized(
        &self,
        selected_ids: &[ConnectionId],
    ) -> Result<String, EngineError> {
        connection::export_profiles_sanitized(&self.store, selected_ids)
    }

    pub fn import_profiles_sanitized(
        &self,
        json_payload: &str,
    ) -> Result<Vec<ConnectionProfile>, EngineError> {
        connection::import_profiles_sanitized(&self.store, json_payload)
    }

    // --- Lazy Dual-Engine Metadata & Stable-Key Pagination (M2-04) ---

    pub async fn inspect_capabilities(
        &self,
        session_id: u64,
    ) -> Result<CapabilityMatrix, EngineError> {
        self.sessions.inspect_capabilities(session_id).await
    }

    pub async fn list_databases(&self, session_id: u64) -> Result<Vec<DatabaseEntry>, EngineError> {
        self.sessions.list_databases(session_id).await
    }

    pub async fn list_schemas(
        &self,
        session_id: u64,
        database: String,
    ) -> Result<Vec<SchemaNamespaceEntry>, EngineError> {
        self.sessions.list_schemas(session_id, database).await
    }

    pub async fn list_objects(
        &self,
        session_id: u64,
        connection_id: ConnectionId,
        config_revision: u64,
        database: String,
        schema: Option<String>,
    ) -> Result<Vec<ObjectSummary>, EngineError> {
        self.sessions
            .list_objects(session_id, connection_id, config_revision, database, schema)
            .await
    }

    pub async fn describe_table_keys(
        &self,
        session_id: u64,
        target: ObjectIdentity,
    ) -> Result<TableKeyInfo, EngineError> {
        self.sessions.describe_table_keys(session_id, target).await
    }

    pub async fn describe_table_edit_capability(
        &self,
        session_id: u64,
        target: ObjectIdentity,
    ) -> Result<TableEditCapability, EngineError> {
        self.sessions
            .describe_table_edit_capability(session_id, target)
            .await
    }

    // --- Schema Snapshot, Index Inspection & Controlled Single-Table DDL (T04) ---

    pub async fn capture_table_schema_snapshot(
        &self,
        session_id: u64,
        target: ObjectIdentity,
    ) -> Result<TableSchemaSnapshot, EngineError> {
        self.sessions
            .capture_table_schema_snapshot(session_id, target)
            .await
    }

    /// Statelessly previews a `SingleTableDdlPlan` (SQL, risk, whitelist eligibility) without persisting.
    pub fn preview_single_table_ddl_plan(
        &self,
        draft: &TableSchemaDraft,
    ) -> Result<SingleTableDdlPlan, EngineError> {
        let safety_profile = self
            .store
            .get_profile(&draft.target.connection_id.0)?
            .map(|p| p.safety_profile)
            .unwrap_or(tableray_domain::SafetyProfile::Standard);
        let planner = self.ddl_planner(draft.engine_kind)?;
        let cached_caps = self
            .sessions
            .cached_capability_for_connection(&draft.target.connection_id);
        schema::plan::build_single_table_ddl_plan(
            planner.as_ref(),
            draft,
            safety_profile,
            cached_caps.as_ref(),
        )
    }

    /// Freezes and persists an immutable `SingleTableDdlPlan` in local SQLite (`change_plans`).
    pub fn prepare_single_table_ddl_plan(
        &self,
        draft: &TableSchemaDraft,
    ) -> Result<SingleTableDdlPlan, EngineError> {
        let plan = self.preview_single_table_ddl_plan(draft)?;
        self.store.save_ddl_plan(&plan)?;
        Ok(plan)
    }

    /// Statelessly previews a `CreateTableDraft` as a `SingleTableDdlPlan` (`M4-03`).
    pub fn preview_create_table_plan(
        &self,
        draft: &tableray_domain::CreateTableDraft,
    ) -> Result<SingleTableDdlPlan, EngineError> {
        let safety_profile = self
            .store
            .get_profile(&draft.target.connection_id.0)?
            .map(|p| p.safety_profile)
            .unwrap_or(tableray_domain::SafetyProfile::Standard);
        let planner = self.ddl_planner(draft.engine_kind)?;
        let cached_caps = self
            .sessions
            .cached_capability_for_connection(&draft.target.connection_id);
        schema::plan::build_create_table_ddl_plan(
            planner.as_ref(),
            draft,
            safety_profile,
            cached_caps.as_ref(),
        )
    }

    /// Freezes and persists an immutable `CreateTable` plan in local SQLite (`change_plans`).
    pub fn prepare_create_table_plan(
        &self,
        draft: &tableray_domain::CreateTableDraft,
    ) -> Result<SingleTableDdlPlan, EngineError> {
        let plan = self.preview_create_table_plan(draft)?;
        self.store.save_ddl_plan(&plan)?;
        Ok(plan)
    }

    /// Applies an approved 1.0 whitelist `SingleTableDdlPlan` with drift re-check and `VerificationItem` gates.
    pub async fn apply_single_table_ddl_plan(
        &self,
        plan_id: &str,
        approval: WriteApproval,
        credential: EphemeralCredential,
    ) -> Result<DdlApplyOutcome, EngineError> {
        self.apply_single_table_ddl_plan_with_ssh(plan_id, approval, credential, None)
            .await
    }

    pub async fn apply_single_table_ddl_plan_with_ssh(
        &self,
        plan_id: &str,
        approval: WriteApproval,
        credential: EphemeralCredential,
        ssh_credential: Option<EphemeralCredential>,
    ) -> Result<DdlApplyOutcome, EngineError> {
        let (plan, plan_status) = self.store.get_ddl_plan(plan_id)?.ok_or_else(|| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!("未找到 DDL 计划 {plan_id}。"),
                "请重新预览并生成结构变更计划。",
            )
        })?;
        let profile = self
            .store
            .get_profile(&plan.target.connection_id.0)?
            .ok_or_else(|| {
                EngineError::new(
                    ErrorCategory::Protocol,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!("未找到连接配置 {}。", plan.target.connection_id.0),
                    "请刷新连接列表后重试。",
                )
            })?;
        let driver = self.resolve_driver(profile.engine_kind)?;
        let syntax = self.syntax(profile.engine_kind)?;
        let planner = self.ddl_planner(profile.engine_kind)?;
        schema::apply::apply_single_table_ddl_plan_inner(
            &self.store,
            driver.as_ref(),
            syntax.as_ref(),
            planner.as_ref(),
            &profile,
            &plan,
            &plan_status,
            &approval,
            credential,
            ssh_credential,
        )
        .await
    }

    // --- M3 Controlled Row Editing (ADR-0001) & Verification / Task Center (ADR-0002) ---

    pub async fn prepare_row_changes(
        &self,
        session_id: u64,
        submission: EditDraftSubmission,
    ) -> Result<RowChangePlan, EngineError> {
        let profile = self
            .store
            .get_profile(&submission.target.connection_id.0)?
            .ok_or_else(|| {
                EngineError::new(
                    ErrorCategory::Protocol,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!(
                        "未找到连接配置 {}，无法准备行变更计划。",
                        submission.target.connection_id.0
                    ),
                    "请刷新连接列表后重试。",
                )
            })?;
        let capability = self
            .sessions
            .describe_table_edit_capability(session_id, submission.target.clone())
            .await?;
        let syntax = self.syntax(profile.engine_kind)?;
        let cached_caps = self
            .sessions
            .cached_capability_for_connection(&profile.connection_id);
        grid::plan::prepare_row_changes_inner(
            &self.store,
            syntax.as_ref(),
            &profile,
            &capability,
            cached_caps.as_ref(),
            submission,
        )
    }

    /// Stateless preview of row changes (SQL & diff steps) without persisting a `change_plans` row.
    pub async fn preview_row_changes(
        &self,
        session_id: u64,
        submission: EditDraftSubmission,
    ) -> Result<RowChangePlan, EngineError> {
        let profile = self
            .store
            .get_profile(&submission.target.connection_id.0)?
            .ok_or_else(|| {
                EngineError::new(
                    ErrorCategory::Protocol,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!(
                        "未找到连接配置 {}，无法预览行变更。",
                        submission.target.connection_id.0
                    ),
                    "请刷新连接列表后重试。",
                )
            })?;
        let capability = self
            .sessions
            .describe_table_edit_capability(session_id, submission.target.clone())
            .await?;
        let syntax = self.syntax(profile.engine_kind)?;
        let cached_caps = self
            .sessions
            .cached_capability_for_connection(&profile.connection_id);
        grid::plan::preview_row_changes_inner(
            &self.store,
            syntax.as_ref(),
            &profile,
            &capability,
            cached_caps.as_ref(),
            submission,
        )
    }

    /// Prepares a row change plan directly with caller-supplied profile and capability (used by
    /// offline tests and custom proxy profiles in `tableray-acceptance`).
    pub fn prepare_row_changes_with_capability(
        &self,
        profile: &ConnectionProfile,
        capability: &TableEditCapability,
        submission: EditDraftSubmission,
    ) -> Result<RowChangePlan, EngineError> {
        let syntax = self.syntax(profile.engine_kind)?;
        let cached_caps = self
            .sessions
            .cached_capability_for_connection(&profile.connection_id);
        grid::plan::prepare_row_changes_inner(
            &self.store,
            syntax.as_ref(),
            profile,
            capability,
            cached_caps.as_ref(),
            submission,
        )
    }

    /// Statelessly previews row changes directly with caller-supplied profile and capability.
    pub fn preview_row_changes_with_capability(
        &self,
        profile: &ConnectionProfile,
        capability: &TableEditCapability,
        submission: EditDraftSubmission,
    ) -> Result<RowChangePlan, EngineError> {
        let syntax = self.syntax(profile.engine_kind)?;
        let cached_caps = self
            .sessions
            .cached_capability_for_connection(&profile.connection_id);
        grid::plan::preview_row_changes_inner(
            &self.store,
            syntax.as_ref(),
            profile,
            capability,
            cached_caps.as_ref(),
            submission,
        )
    }

    pub async fn apply_row_changes(
        &self,
        plan_id: &str,
        approval: WriteApproval,
        credential: EphemeralCredential,
    ) -> Result<RowApplyOutcome, EngineError> {
        self.apply_row_changes_with_ssh(plan_id, approval, credential, None)
            .await
    }

    pub async fn apply_row_changes_with_ssh(
        &self,
        plan_id: &str,
        approval: WriteApproval,
        credential: EphemeralCredential,
        ssh_credential: Option<EphemeralCredential>,
    ) -> Result<RowApplyOutcome, EngineError> {
        let (plan, plan_status) = self.store.get_row_change_plan(plan_id)?.ok_or_else(|| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!("未找到行变更计划 {plan_id}。"),
                "请重新打开审查面板生成变更计划。",
            )
        })?;
        let profile = self
            .store
            .get_profile(&plan.target.connection_id.0)?
            .ok_or_else(|| {
                EngineError::new(
                    ErrorCategory::Protocol,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!("未找到目标连接配置 {}。", plan.target.connection_id.0),
                    "请检查连接配置。",
                )
            })?;
        self.apply_row_changes_for_profile_with_ssh(
            &profile,
            &plan,
            &plan_status,
            &approval,
            credential,
            ssh_credential,
        )
        .await
    }

    pub async fn apply_row_changes_for_profile(
        &self,
        profile: &ConnectionProfile,
        plan: &RowChangePlan,
        plan_status: &str,
        approval: &WriteApproval,
        credential: EphemeralCredential,
    ) -> Result<RowApplyOutcome, EngineError> {
        self.apply_row_changes_for_profile_with_ssh(
            profile,
            plan,
            plan_status,
            approval,
            credential,
            None,
        )
        .await
    }

    pub async fn apply_row_changes_for_profile_with_ssh(
        &self,
        profile: &ConnectionProfile,
        plan: &RowChangePlan,
        plan_status: &str,
        approval: &WriteApproval,
        credential: EphemeralCredential,
        ssh_credential: Option<EphemeralCredential>,
    ) -> Result<RowApplyOutcome, EngineError> {
        let driver = self.resolve_driver(profile.engine_kind)?;
        grid::apply::apply_row_changes_inner(
            &self.store,
            driver.as_ref(),
            profile,
            plan,
            plan_status,
            approval,
            credential,
            ssh_credential,
        )
        .await
    }

    pub fn list_verifications(
        &self,
        include_resolved: bool,
    ) -> Result<Vec<VerificationItem>, EngineError> {
        self.store.list_verifications(include_resolved)
    }

    pub async fn probe_verification(
        &self,
        verification_id: &str,
        credential: EphemeralCredential,
    ) -> Result<VerificationProbeResult, EngineError> {
        self.probe_verification_with_ssh(verification_id, credential, None)
            .await
    }

    pub async fn probe_verification_with_ssh(
        &self,
        verification_id: &str,
        credential: EphemeralCredential,
        ssh_credential: Option<EphemeralCredential>,
    ) -> Result<VerificationProbeResult, EngineError> {
        let item = self
            .store
            .get_verification(verification_id)?
            .ok_or_else(|| {
                EngineError::new(
                    ErrorCategory::Protocol,
                    ExecutionPhase::Readback,
                    KnownEffect::None,
                    false,
                    format!("未找到待核实项 {verification_id}。"),
                    "请刷新待核实列表。",
                )
            })?;
        let conn_id = match &item.scope {
            tableray_domain::VerificationScope::Object { target } => target.connection_id.0.clone(),
            tableray_domain::VerificationScope::Database { connection_id, .. } => {
                connection_id.0.clone()
            }
        };
        let profile = self.store.get_profile(&conn_id)?.ok_or_else(|| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Readback,
                KnownEffect::None,
                false,
                format!("未找到待核实项关联的连接配置 {conn_id}。"),
                "若原连接已删除，请确认后记录原因手动消警。",
            )
        })?;
        self.probe_verification_for_profile_with_ssh(
            &profile,
            verification_id,
            credential,
            ssh_credential,
        )
        .await
    }

    pub async fn probe_verification_for_profile(
        &self,
        profile: &ConnectionProfile,
        verification_id: &str,
        credential: EphemeralCredential,
    ) -> Result<VerificationProbeResult, EngineError> {
        self.probe_verification_for_profile_with_ssh(profile, verification_id, credential, None)
            .await
    }

    pub async fn probe_verification_for_profile_with_ssh(
        &self,
        profile: &ConnectionProfile,
        verification_id: &str,
        credential: EphemeralCredential,
        ssh_credential: Option<EphemeralCredential>,
    ) -> Result<VerificationProbeResult, EngineError> {
        let driver = self.resolve_driver(profile.engine_kind)?;
        task::verification::probe_verification_inner(
            &self.store,
            driver.as_ref(),
            profile,
            verification_id,
            credential,
            ssh_credential,
        )
        .await
    }

    pub fn resolve_verification_by_readback(
        &self,
        verification_id: &str,
        note: &str,
    ) -> Result<VerificationItem, EngineError> {
        self.store
            .resolve_verification_by_readback(verification_id, note)
    }

    pub fn list_task_jobs(&self, limit: u32) -> Result<Vec<TaskJobRecord>, EngineError> {
        self.tasks.list_tasks(&self.store, limit)
    }

    pub fn list_task_receipts(
        &self,
        task_id: &str,
    ) -> Result<Vec<ExecutionReceiptRecord>, EngineError> {
        self.tasks.list_receipts(&self.store, task_id)
    }

    pub fn cancel_task(&self, task_id: &str) -> bool {
        self.tasks.request_cancel(task_id)
    }

    pub fn attention_summary(&self) -> Result<AttentionSummary, EngineError> {
        self.tasks.attention_summary(&self.store)
    }

    // --- M3 Formal Streaming Atomic Export (`T06` Export & `ADR-0013`) ---

    pub(crate) fn syntax(
        &self,
        engine_kind: EngineKind,
    ) -> Result<&Arc<dyn DialectSyntax>, EngineError> {
        self.syntaxes.get(&engine_kind).ok_or_else(|| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!(
                    "当前运行时未注册引擎 `{}` 的 DialectSyntax 适配器。",
                    engine_kind.as_slug()
                ),
                "请使用 initialize_with_engines 注入完整引擎注册包。",
            )
        })
    }

    pub(crate) fn ddl_planner(
        &self,
        engine_kind: EngineKind,
    ) -> Result<&Arc<dyn DialectDdlPlanner>, EngineError> {
        self.ddl_planners.get(&engine_kind).ok_or_else(|| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!(
                    "当前运行时未注册引擎 `{}` 的 DialectDdlPlanner 适配器。",
                    engine_kind.as_slug()
                ),
                "请使用 initialize_with_engines 注入完整引擎注册包。",
            )
        })
    }

    pub(crate) fn lexer_profile(
        &self,
        engine_kind: EngineKind,
    ) -> Result<SqlLexerProfile, EngineError> {
        Ok(self
            .syntaxes
            .get(&engine_kind)
            .map(|s| s.lexer_profile())
            .unwrap_or_else(|| SqlLexerProfile::for_engine(engine_kind)))
    }

    pub(crate) fn sql_dump_emitter(
        &self,
        engine_kind: EngineKind,
    ) -> Result<&Arc<dyn DialectSqlDumpEmitter>, EngineError> {
        self.sql_dump_emitters.get(&engine_kind).ok_or_else(|| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!(
                    "当前运行时未注册引擎 `{}` 的 SQL 转储发射器。",
                    engine_kind.as_slug()
                ),
                "请使用 initialize_with_engines 注入完整引擎注册包。",
            )
        })
    }

    #[must_use]
    pub fn preview_export_sample(&self, format: &ExportFormat) -> ExportPreviewSample {
        transfer::export::preview_export_sample(self, format)
    }

    pub fn format_rows_copy_as(&self, req: &CopyAsRequest) -> Result<String, EngineError> {
        transfer::copy_as::format_rows_copy_as(self, req)
    }

    pub async fn start_export(
        &self,
        spec: ExportSpec,
        target_path: &Path,
        credential: Option<EphemeralCredential>,
    ) -> Result<ExportOutcome, EngineError> {
        self.start_export_with_ssh(spec, target_path, credential, None)
            .await
    }

    pub async fn start_export_with_ssh(
        &self,
        spec: ExportSpec,
        target_path: &Path,
        credential: Option<EphemeralCredential>,
        ssh_credential: Option<EphemeralCredential>,
    ) -> Result<ExportOutcome, EngineError> {
        transfer::export::run_export_task(self, spec, target_path, credential, ssh_credential).await
    }

    // --- M4 CSV Full-File Precheck & Fail-Fast Batched Import (`T06` Import) ---

    pub async fn preview_csv_import(
        &self,
        session_id: u64,
        spec: tableray_domain::ImportSpec,
    ) -> Result<tableray_domain::ImportPrecheckReport, EngineError> {
        let table_cap = self
            .describe_table_edit_capability(session_id, spec.target.clone())
            .await?;
        let safety_profile = self
            .store
            .get_profile(&spec.target.connection_id.0)?
            .map(|p| p.safety_profile)
            .unwrap_or(tableray_domain::SafetyProfile::Standard);
        tokio::task::spawn_blocking(move || {
            transfer::import::precheck_csv_file(&spec, &table_cap, safety_profile)
        })
        .await
        .map_err(|join_err| {
            EngineError::new(
                ErrorCategory::Internal,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!("CSV 预检后台任务异常中断：{join_err}"),
                "请重试预检。",
            )
        })?
    }

    pub async fn start_csv_import(
        &self,
        spec: tableray_domain::ImportSpec,
        approval: WriteApproval,
        credential: EphemeralCredential,
    ) -> Result<tableray_domain::ImportOutcome, EngineError> {
        self.start_csv_import_with_ssh(spec, approval, credential, None)
            .await
    }

    pub async fn start_csv_import_with_ssh(
        &self,
        spec: tableray_domain::ImportSpec,
        approval: WriteApproval,
        credential: EphemeralCredential,
        ssh_credential: Option<EphemeralCredential>,
    ) -> Result<tableray_domain::ImportOutcome, EngineError> {
        let profile = self
            .store
            .get_profile(&spec.target.connection_id.0)?
            .ok_or_else(|| {
                EngineError::new(
                    ErrorCategory::Protocol,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!("未找到连接配置 {}。", spec.target.connection_id.0),
                    "请刷新连接列表后重试。",
                )
            })?;
        let driver = self.resolve_driver(profile.engine_kind)?;
        transfer::import::start_csv_import_inner(
            &self.store,
            &self.tasks,
            driver.as_ref(),
            &profile,
            &spec,
            &approval,
            credential,
            ssh_credential,
        )
        .await
    }

    pub fn export_import_remaining_csv(
        &self,
        task_id: &str,
        output_path: &str,
    ) -> Result<tableray_domain::RemainingCsvExportOutcome, EngineError> {
        transfer::import::export_remaining_csv_for_task(&self.store, task_id, output_path)
    }

    pub async fn browse_table(
        &self,
        session_id: u64,
        spec: BrowseSpec,
    ) -> Result<BrowsePageResult, EngineError> {
        self.sessions.browse_table(session_id, spec).await
    }

    // --- Multi-Resultset SQL Execution & Explicit Transaction Control (M2-07) ---

    pub async fn execute_sql_multi(
        &self,
        session_id: u64,
        engine_kind: EngineKind,
        full_sql: &str,
        scope: ExecScope,
        row_cap: Option<u64>,
    ) -> Result<MultiResultExecutionReport, EngineError> {
        let profile = self.lexer_profile(engine_kind)?;
        let statements = split_sql_statements_with_profile(profile, full_sql, scope)?;
        self.sessions
            .execute_sql_multi(session_id, statements, row_cap)
            .await
    }

    /// Executes an entire multi-statement SQL script statement-by-statement as a `ScriptRun` task
    /// without wrapping in an implicit transaction (`blueprint.md §5.2`, `M4-05`).
    pub async fn execute_script_run(
        &self,
        session_id: u64,
        connection_id: ConnectionId,
        engine_kind: EngineKind,
        full_sql: &str,
        row_cap: Option<u64>,
    ) -> Result<tableray_domain::ScriptRunReport, EngineError> {
        query::script::execute_script_run(
            self,
            session_id,
            connection_id,
            engine_kind,
            full_sql,
            row_cap,
        )
        .await
    }

    pub async fn commit_tx(&self, session_id: u64) -> Result<TransactionState, EngineError> {
        self.sessions.commit_tx(session_id).await
    }

    pub async fn rollback_tx(&self, session_id: u64) -> Result<TransactionState, EngineError> {
        self.sessions.rollback_tx(session_id).await
    }

    pub async fn session_status(
        &self,
        session_id: u64,
    ) -> Result<SessionStatusSnapshot, EngineError> {
        self.sessions.session_status(session_id).await
    }

    // --- Live Dual-Engine Session & Streaming API (M1 D03 / D04) ---

    pub async fn open_session(
        &self,
        req: SessionConnectRequest,
    ) -> Result<SessionHandle, EngineError> {
        self.sessions.open_session(req).await
    }

    pub async fn close_session(&self, session_id: u64) -> Result<CloseOutcome, EngineError> {
        self.sessions.close_session(session_id).await
    }

    pub fn start_query(
        &self,
        session_id: u64,
        sql: String,
        row_cap: Option<u64>,
    ) -> Result<RunHandle, EngineError> {
        let limits = BatchLimits {
            max_rows: self.config.batch_max_rows,
            max_bytes: self.config.batch_max_bytes,
            max_total_rows: row_cap,
            preview_threshold_bytes: tableray_domain::DEFAULT_PREVIEW_THRESHOLD_BYTES,
        };
        self.sessions.start_query(session_id, sql, limits)
    }

    pub fn start_query_with_limits(
        &self,
        session_id: u64,
        sql: String,
        limits: BatchLimits,
    ) -> Result<RunHandle, EngineError> {
        self.sessions.start_query(session_id, sql, limits)
    }

    /// Streams a read-only query directly to an atomic `0600` RFC 4180 CSV file (M1 D05 benchmark kernel).
    pub async fn export_query_to_csv_atomic(
        &self,
        session_id: u64,
        sql: String,
        target_path: &Path,
        cancel_flag: Option<Arc<AtomicBool>>,
    ) -> Result<ExportBenchSummary, EngineError> {
        transfer::bench_export::stream_query_to_csv_atomic(
            self,
            session_id,
            sql,
            target_path,
            cancel_flag,
        )
        .await
    }

    pub async fn cancel_run(&self, run_id: u64) -> Result<CancelReceipt, EngineError> {
        self.sessions.cancel_run(run_id).await
    }

    pub async fn next_live_events(
        &self,
        run_id: u64,
        last_seq: u64,
    ) -> Result<Vec<RunEvent>, EngineError> {
        let run = self.runs.require_run(run_id)?;
        Ok(run.next_events(last_seq, Duration::from_secs(5)).await)
    }

    pub async fn read_next_live_batch(
        &self,
        run_id: u64,
    ) -> Result<Option<TypedBatch>, EngineError> {
        let run = self.runs.require_run(run_id)?;
        Ok(run.read_next_batch().await)
    }

    pub fn live_run_error(&self, run_id: u64) -> Option<EngineError> {
        self.runs.get(run_id).and_then(|r| r.terminal_error())
    }

    pub async fn fetch_cell_full_value(
        &self,
        session_id: u64,
        row_id: RowIdentity,
        column_name: String,
    ) -> Result<TypedValue, EngineError> {
        self.sessions
            .fetch_cell_full_value(
                session_id,
                row_id,
                column_name,
                DEFAULT_MAX_LARGE_CELL_BYTES,
            )
            .await
    }

    pub fn close_result(&self, run_id: u64) -> bool {
        if self.runs.close_run(run_id) {
            return true;
        }
        self.synthetic_streams.close_stream(run_id)
    }

    // --- Synthetic S2 Stream API (preserved for benchmarks & offline tests) ---

    pub fn start_synthetic_stream(
        &self,
        total_rows: u64,
        column_count: u32,
    ) -> Result<u64, EngineError> {
        self.synthetic_streams
            .start_stream(total_rows, column_count)
    }

    pub async fn next_synthetic_events(
        &self,
        run_id: u64,
        last_seq: u64,
    ) -> Result<Vec<RunEvent>, EngineError> {
        if self.runs.get(run_id).is_some() {
            return self.next_live_events(run_id, last_seq).await;
        }
        self.synthetic_streams.next_events(run_id, last_seq).await
    }

    pub fn read_synthetic_batch(
        &self,
        run_id: u64,
        cursor: u64,
        max_rows: usize,
        max_bytes: usize,
    ) -> Result<TypedBatch, EngineError> {
        self.synthetic_streams
            .read_batch(run_id, cursor, max_rows, max_bytes)
    }

    pub fn close_synthetic_stream(&self, run_id: u64) -> bool {
        self.close_result(run_id)
    }

    // ========================================================================
    // M5: Cross-Environment Schema Compare & PlanOnly Migration (`T05`)
    // ========================================================================

    /// Captures a whole-database, single-schema, or single-table `DatabaseSchemaSnapshot`
    /// over a dedicated short-lived `SessionPurpose::Metadata` session (`plan-m5.md §3.1.2`).
    /// Credentials are erased immediately on handshake completion/failure.
    /// Snapshots for `Protected` or `ReadOnlyGuard` profiles are NEVER persisted to local SQLite.
    #[allow(clippy::too_many_arguments)]
    pub async fn capture_database_schema_snapshot_for_profile(
        &self,
        connection_id: &str,
        database: &str,
        schema: Option<&str>,
        scope: SnapshotScopeKind,
        credential: EphemeralCredential,
        ssh_credential: Option<EphemeralCredential>,
    ) -> Result<DatabaseSchemaSnapshot, EngineError> {
        let profile = self.store.get_profile(connection_id)?.ok_or_else(|| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!("未找到连接配置 `{connection_id}`。"),
                "请确认连接配置未被删除后重试。",
            )
        })?;
        self.capture_database_schema_snapshot_direct(
            &profile,
            database,
            schema,
            scope,
            credential,
            ssh_credential,
            true,
        )
        .await
    }

    /// Captures a `DatabaseSchemaSnapshot` directly from a `ConnectionProfile` (also used by
    /// headless `tableray-acceptance` tests).
    #[allow(clippy::too_many_arguments)]
    pub async fn capture_database_schema_snapshot_direct(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        schema: Option<&str>,
        scope: SnapshotScopeKind,
        credential: EphemeralCredential,
        ssh_credential: Option<EphemeralCredential>,
        allow_local_store: bool,
    ) -> Result<DatabaseSchemaSnapshot, EngineError> {
        let driver = self.resolve_driver(profile.engine_kind)?;

        let req = connect_request_from_profile_with_ssh(
            profile,
            credential,
            ssh_credential,
            Some(database.to_owned()),
            schema.map(ToOwned::to_owned),
            SessionPurpose::Metadata,
        );

        let mut session = driver.connect(req, SessionGeneration(1)).await?;
        let endpoint = CompareEndpointIdentity {
            connection_id: profile.connection_id.clone(),
            config_revision: profile.config_revision,
            account_context: profile.account_context(),
            engine_kind: profile.engine_kind,
            server_version: String::new(),
            database: database.to_owned(),
            schema: schema.map(ToOwned::to_owned),
        };
        let display = CompareEndpointDisplay {
            connection_name: profile.name.clone(),
            environment_tag: profile.environment_tag.clone(),
            safety_profile: profile.safety_profile,
        };

        let result = session
            .capture_database_schema_snapshot(&endpoint, &display, &scope)
            .await;
        let _ = session.close().await;
        let snapshot = result?;

        // Enforce ADR-0012 non-persistence boundary: NEVER persist Protected / ReadOnlyGuard snapshots.
        if allow_local_store && profile.safety_profile == SafetyProfile::Standard {
            self.store.save_database_schema_snapshot(&snapshot)?;
            let _ = self.store.prune_m5_compare_records(64, 64);
        }

        Ok(snapshot)
    }

    /// Captures a database schema snapshot with explicit local-store persistence control
    /// (allows callers comparing `Standard <-> Protected` to disable persistence on BOTH sides).
    #[allow(clippy::too_many_arguments)]
    pub async fn capture_database_schema_snapshot_for_profile_with_persistence(
        &self,
        connection_id: &str,
        database: &str,
        schema: Option<&str>,
        scope: SnapshotScopeKind,
        credential: EphemeralCredential,
        ssh_credential: Option<EphemeralCredential>,
        allow_local_store: bool,
    ) -> Result<DatabaseSchemaSnapshot, EngineError> {
        let profile = self.store.get_profile(connection_id)?.ok_or_else(|| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!("未找到连接配置 `{connection_id}`。"),
                "请先在连接中心保存连接配置后重试。",
            )
        })?;
        self.capture_database_schema_snapshot_direct(
            &profile,
            database,
            schema,
            scope,
            credential,
            ssh_credential,
            allow_local_store && profile.safety_profile == SafetyProfile::Standard,
        )
        .await
    }

    /// Lightweight one-shot metadata discovery: lists databases for a saved `ConnectionProfile`
    /// using a short-lived `Metadata` session and immediately zeroizes credentials.
    pub async fn list_profile_databases(
        &self,
        connection_id: &str,
        credential: EphemeralCredential,
        ssh_credential: Option<EphemeralCredential>,
    ) -> Result<Vec<DatabaseEntry>, EngineError> {
        let profile = self.load_profile_for_discovery(connection_id)?;
        let driver = self.resolve_driver(profile.engine_kind)?;
        let req = connect_request_from_profile_with_ssh(
            &profile,
            credential,
            ssh_credential,
            profile.default_database.clone(),
            None,
            SessionPurpose::Metadata,
        );
        let mut session = driver.connect(req, SessionGeneration(1)).await?;
        let res = session.list_databases().await;
        let _ = session.close().await;
        res
    }

    /// Lightweight one-shot metadata discovery: lists schemas for a saved `ConnectionProfile` & database.
    pub async fn list_profile_schemas(
        &self,
        connection_id: &str,
        database: &str,
        credential: EphemeralCredential,
        ssh_credential: Option<EphemeralCredential>,
    ) -> Result<Vec<SchemaNamespaceEntry>, EngineError> {
        let profile = self.load_profile_for_discovery(connection_id)?;
        let driver = self.resolve_driver(profile.engine_kind)?;
        let req = connect_request_from_profile_with_ssh(
            &profile,
            credential,
            ssh_credential,
            Some(database.to_owned()),
            None,
            SessionPurpose::Metadata,
        );
        let mut session = driver.connect(req, SessionGeneration(1)).await?;
        let res = session.list_schemas(database).await;
        let _ = session.close().await;
        res
    }

    /// Lightweight one-shot metadata discovery: lists base tables for a saved `ConnectionProfile`,
    /// database, and optional schema (for schema-namespaced engines when `schema == None`, aggregates all accessible user schemas).
    pub async fn list_profile_tables(
        &self,
        connection_id: &str,
        database: &str,
        schema: Option<&str>,
        credential: EphemeralCredential,
        ssh_credential: Option<EphemeralCredential>,
    ) -> Result<Vec<ObjectSummary>, EngineError> {
        let profile = self.load_profile_for_discovery(connection_id)?;
        let driver = self.resolve_driver(profile.engine_kind)?;
        let uses_schema = self
            .syntaxes
            .get(&profile.engine_kind)
            .map(|s| s.uses_schema_namespace())
            .unwrap_or_else(|| driver.descriptor().uses_schema_namespace);
        let req = connect_request_from_profile_with_ssh(
            &profile,
            credential,
            ssh_credential,
            Some(database.to_owned()),
            schema.map(ToOwned::to_owned),
            SessionPurpose::Metadata,
        );
        let mut session = driver.connect(req, SessionGeneration(1)).await?;
        let res = if uses_schema && schema.is_none() {
            let schemas = session.list_schemas(database).await;
            match schemas {
                Err(err) => Err(err),
                Ok(entries) => {
                    let mut all_tables = Vec::new();
                    for entry in entries.into_iter().filter(|s| !s.is_system) {
                        match session
                            .list_objects(
                                &profile.connection_id,
                                profile.config_revision,
                                database,
                                Some(&entry.name),
                            )
                            .await
                        {
                            Ok(objs) => all_tables.extend(objs.into_iter().filter(|o| {
                                o.identity.object_type == tableray_domain::ObjectType::Table
                            })),
                            Err(err) if err.category == ErrorCategory::Permission => {}
                            Err(err) => {
                                let _ = session.close().await;
                                return Err(err);
                            }
                        }
                    }
                    all_tables.sort_by(|a, b| {
                        a.identity
                            .schema
                            .cmp(&b.identity.schema)
                            .then_with(|| a.identity.object_name.cmp(&b.identity.object_name))
                    });
                    Ok(all_tables)
                }
            }
        } else {
            session
                .list_objects(
                    &profile.connection_id,
                    profile.config_revision,
                    database,
                    schema,
                )
                .await
                .map(|objs| {
                    objs.into_iter()
                        .filter(|o| o.identity.object_type == tableray_domain::ObjectType::Table)
                        .collect()
                })
        };
        let _ = session.close().await;
        res
    }

    fn load_profile_for_discovery(
        &self,
        connection_id: &str,
    ) -> Result<ConnectionProfile, EngineError> {
        self.store.get_profile(connection_id)?.ok_or_else(|| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!("未找到连接配置 `{connection_id}`。"),
                "请先在连接中心保存连接配置后重试。",
            )
        })
    }

    fn resolve_driver(
        &self,
        engine_kind: EngineKind,
    ) -> Result<Arc<dyn DatabaseDriver>, EngineError> {
        self.sessions
            .drivers_map()
            .get(&engine_kind)
            .cloned()
            .ok_or_else(|| {
                EngineError::new(
                    ErrorCategory::Internal,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!(
                        "未注册引擎 `{}` 的数据库驱动适配器。",
                        engine_kind.as_slug()
                    ),
                    "请检查核心引擎驱动初始化配置。",
                )
            })
    }

    /// Pure deterministic schema diff across two same-engine same-major.minor snapshots.
    pub fn diff_schema_snapshots(
        &self,
        desired: &DatabaseSchemaSnapshot,
        target: &DatabaseSchemaSnapshot,
        options: &SchemaCompareOptions,
    ) -> Result<SchemaDiff, EngineError> {
        let normalizer = self
            .normalizers
            .get(&desired.endpoint.engine_kind)
            .ok_or_else(|| {
                EngineError::new(
                    ErrorCategory::Internal,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!(
                        "未注册引擎 `{}` 的 DialectNormalizer 适配器。",
                        desired.endpoint.engine_kind.as_slug()
                    ),
                    "请使用 initialize_with_engines 注入完整引擎注册包。",
                )
            })?;
        let syntax = self.syntax(desired.endpoint.engine_kind)?;
        schema::compare::diff_snapshots(
            desired,
            target,
            normalizer.as_ref(),
            syntax.as_ref(),
            options,
        )
    }

    /// Stateless interactive preview of a `MigrationPlan` (verifies `config_revision` in `OnlineProfiles`
    /// mode, NEVER writes to SQLite so checkbox toggling doesn't bloat `change_plans`, `E-08`).
    pub fn preview_migration_plan(
        &self,
        desired: &DatabaseSchemaSnapshot,
        target: &DatabaseSchemaSnapshot,
        request: &MigrationPlanRequest,
    ) -> Result<MigrationPlan, EngineError> {
        self.build_migration_plan_internal(desired, target, request, false)
    }

    /// Compiles an immutable `PlanOnly` `MigrationPlan` with 9-phase dependency ordering,
    /// read-only prechecks, and deterministic SQL (`plan-m5.md §3.4`, `ADR-0012`).
    pub fn prepare_migration_plan(
        &self,
        desired: &DatabaseSchemaSnapshot,
        target: &DatabaseSchemaSnapshot,
        request: &MigrationPlanRequest,
    ) -> Result<MigrationPlan, EngineError> {
        self.build_migration_plan_internal(desired, target, request, true)
    }

    fn build_migration_plan_internal(
        &self,
        desired: &DatabaseSchemaSnapshot,
        target: &DatabaseSchemaSnapshot,
        request: &MigrationPlanRequest,
        allow_persist: bool,
    ) -> Result<MigrationPlan, EngineError> {
        // OnlineProfiles mode enforces real-time config_revision verification for both endpoints.
        if request.binding_mode == PlanBindingMode::OnlineProfiles {
            self.verify_compare_endpoint_revision(&desired.endpoint, "期望结构（源端）")?;
            self.verify_compare_endpoint_revision(&target.endpoint, "准备修改（目标端）")?;
        }

        let normalizer = self
            .normalizers
            .get(&desired.endpoint.engine_kind)
            .ok_or_else(|| {
                EngineError::new(
                    ErrorCategory::Internal,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!(
                        "未注册引擎 `{}` 的 DialectNormalizer 适配器。",
                        desired.endpoint.engine_kind.as_slug()
                    ),
                    "请使用 initialize_with_engines 注入完整引擎注册包。",
                )
            })?;
        let emitter = self
            .sql_emitters
            .get(&desired.endpoint.engine_kind)
            .ok_or_else(|| {
                EngineError::new(
                    ErrorCategory::Internal,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!(
                        "未注册引擎 `{}` 的 DialectSqlEmitter 适配器。",
                        desired.endpoint.engine_kind.as_slug()
                    ),
                    "请使用 initialize_with_engines 注入完整引擎注册包。",
                )
            })?;
        let syntax = self.syntax(desired.endpoint.engine_kind)?;

        let mut plan = schema::migration::prepare_migration_plan(
            desired,
            target,
            normalizer.as_ref(),
            emitter.as_ref(),
            syntax.as_ref(),
            request,
        )?;

        // Enforce ADR-0012: persist ONLY in OnlineProfiles mode when BOTH endpoints are Standard.
        let forbid_persist =
            compare_endpoints_forbid_local_persistence(&desired.display, &target.display);
        if allow_persist
            && request.binding_mode == PlanBindingMode::OnlineProfiles
            && !forbid_persist
        {
            plan.persisted_to_local_store = true;
            self.store.save_migration_plan(&plan)?;
            let _ = self.store.prune_m5_compare_records(64, 64);
        }

        Ok(plan)
    }

    /// Atomically exports a `MigrationPlan` (single `.sql` file, prechecks-only `.sql`, or directory bundle).
    pub fn export_migration_bundle(
        &self,
        plan: &MigrationPlan,
        output_path: &Path,
        mode: MigrationBundleMode,
    ) -> Result<MigrationBundleReceipt, EngineError> {
        if plan.binding_mode == PlanBindingMode::OnlineProfiles {
            self.verify_compare_endpoint_revision(&plan.desired_endpoint, "期望结构（源端）")?;
            self.verify_compare_endpoint_revision(&plan.target_endpoint, "准备修改（目标端）")?;
        }
        schema::migration::export_migration_bundle(plan, output_path, mode)
    }

    /// Renders standalone executable read-only `prechecks.sql` (single source of truth).
    #[must_use]
    pub fn render_prechecks_sql(plan: &MigrationPlan) -> String {
        schema::migration::render_prechecks_sql(plan)
    }

    /// Loads a persisted `MigrationPlan` by `plan_id` (if stored in local SQLite).
    pub fn load_migration_plan(&self, plan_id: &str) -> Result<Option<MigrationPlan>, EngineError> {
        self.store.load_migration_plan(plan_id)
    }

    /// Renders deterministic or timestamped SQL for a `MigrationPlan`.
    #[must_use]
    pub fn render_migration_sql(plan: &MigrationPlan, options: MigrationRenderOptions) -> String {
        schema::migration::render_migration_sql(plan, options)
    }

    fn verify_compare_endpoint_revision(
        &self,
        endpoint: &CompareEndpointIdentity,
        label: &str,
    ) -> Result<(), EngineError> {
        let profile = self
            .store
            .get_profile(&endpoint.connection_id.0)?
            .ok_or_else(|| {
                EngineError::new(
                    ErrorCategory::Conflict,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!("{label}关联的连接配置已不存在，当前比较快照已失效。"),
                    "请重新选择连接并重新采集快照。",
                )
            })?;
        if profile.config_revision != endpoint.config_revision {
            return Err(EngineError::new(
                ErrorCategory::Conflict,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!(
                    "{label}连接配置已变更（快照修订 {} ≠ 当前修订 {}），当前比较快照已过期。",
                    endpoint.config_revision, profile.config_revision
                ),
                "请点击「重新采集快照」后再生成或导出迁移计划。",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initializes_with_explicit_temp_data_dir_and_0700_mode() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let target = dir.path().join("tableray-test-data");
        let facade =
            CoreEngineFacade::initialize(CoreEngineConfig::with_data_dir(&target), Vec::new())
                .expect("initialize facade");

        assert!(target.is_dir());
        assert_eq!(facade.info().contract_namespace, "tableray_ffi_v1");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&target)
                .expect("read metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o700);
        }
    }
}
