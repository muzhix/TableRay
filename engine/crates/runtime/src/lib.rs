//! Core TableRay runtime orchestration.
//!
//! Boundary: `CLOSED` crate. Must never depend on `tableray-mysql`,
//! `tableray-postgres`, `tableray-transport`, or Apple platform frameworks.

pub(crate) mod synthetic_stream;

use std::fs;
use std::path::PathBuf;

use tableray_domain::{
    DriverDescriptor, EngineError, ErrorCategory, ExecutionPhase, KnownEffect, RunEvent, TypedBatch,
};

use crate::synthetic_stream::SyntheticStreamRegistry;

/// Explicit initialization configuration supplied by the host shell or headless runner.
#[derive(Debug, Clone)]
pub struct CoreEngineConfig {
    pub data_dir: PathBuf,
    pub temp_cache_quota_mib: u32,
    pub batch_max_rows: usize,
    pub batch_max_bytes: usize,
    pub max_inflight_batches: usize,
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
#[derive(Debug)]
pub struct CoreEngineFacade {
    config: CoreEngineConfig,
    drivers: Vec<DriverDescriptor>,
    synthetic_streams: SyntheticStreamRegistry,
}

impl CoreEngineFacade {
    /// Initializes the runtime with an explicit `data_dir` and creates it with `0700` permissions on Unix.
    pub fn initialize(
        config: CoreEngineConfig,
        drivers: Vec<DriverDescriptor>,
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

        Ok(Self {
            config,
            drivers,
            synthetic_streams: SyntheticStreamRegistry::new(),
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
        self.synthetic_streams.close_stream(run_id)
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
