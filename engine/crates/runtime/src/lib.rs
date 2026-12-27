//! Core TableRay runtime orchestration.
//!
//! Boundary: `CLOSED` crate. Must never depend on `tableray-mysql`,
//! `tableray-postgres`, `tableray-transport`, or Apple platform frameworks.

pub(crate) mod query;
pub(crate) mod session;
pub(crate) mod storage;
pub(crate) mod synthetic_stream;
pub(crate) mod transfer;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use tableray_domain::{
    BatchLimits, DEFAULT_MAX_LARGE_CELL_BYTES, DatabaseDriver, DriverDescriptor, EngineError,
    ErrorCategory, ExecutionPhase, KnownEffect, RowIdentity, RunEvent, SessionConnectRequest,
    TypedBatch, TypedValue,
};

use crate::query::RunRegistry;
use crate::session::SessionRegistry;
use crate::storage::LocalStore;
use crate::synthetic_stream::SyntheticStreamRegistry;

pub use query::RunHandle;
pub use session::{CancelReceipt, CloseOutcome, SessionHandle};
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
    /// Initializes the runtime with static driver descriptors (lightweight tests / metadata-only).
    pub fn initialize(
        config: CoreEngineConfig,
        drivers: Vec<DriverDescriptor>,
    ) -> Result<Self, EngineError> {
        Self::init_internal(config, drivers, Vec::new())
    }

    /// Initializes the runtime with compile-time injected `DatabaseDriver` implementations.
    pub fn initialize_with_drivers(
        config: CoreEngineConfig,
        driver_impls: Vec<Arc<dyn DatabaseDriver>>,
    ) -> Result<Self, EngineError> {
        let descriptors = driver_impls.iter().map(|d| d.descriptor()).collect();
        Self::init_internal(config, descriptors, driver_impls)
    }

    fn init_internal(
        config: CoreEngineConfig,
        drivers: Vec<DriverDescriptor>,
        driver_impls: Vec<Arc<dyn DatabaseDriver>>,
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
        let sessions =
            SessionRegistry::new(driver_impls, Arc::clone(&runs), config.max_inflight_batches);

        Ok(Self {
            config,
            drivers,
            store,
            synthetic_streams: SyntheticStreamRegistry::new(),
            runs,
            sessions,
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
