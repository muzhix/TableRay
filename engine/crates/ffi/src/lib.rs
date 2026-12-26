//! Compile-time driver assembly and UniFFI bridge boundary (`tableray_ffi_v1`).
//!
//! All Swift callers consume this boundary exclusively via `Services/EngineClient` (ADR-0003).

use std::sync::Arc;

use tableray_domain::{
    ColumnMeta, Dialect, DriverDescriptor, EngineError, ErrorCategory, ExecutionPhase, KnownEffect,
    RunEvent, RunState, TypedBatch, TypedRow, TypedValue,
};
use tableray_runtime::{CoreEngineConfig, CoreEngineFacade, EngineInfo};

uniffi::setup_scaffolding!();

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiDialect {
    MySql84,
    Postgres17,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDriverDescriptor {
    pub dialect: FfiDialect,
    pub driver_crate: String,
    pub target_server_baseline: String,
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
        let drivers = vec![
            tableray_mysql::descriptor(),
            tableray_postgres::descriptor(),
        ];
        let facade =
            CoreEngineFacade::initialize(CoreEngineConfig::with_data_dir(data_dir), drivers)
                .map_err(FfiError::from)?;
        Ok(Arc::new(Self { facade }))
    }

    pub fn engine_info(&self) -> FfiEngineInfo {
        self.facade.info().into()
    }

    pub fn ping(&self) -> String {
        format!("tableray_ffi_v1:{}", self.facade.info().engine_version)
    }

    pub fn start_synthetic_stream(
        &self,
        total_rows: u64,
        column_count: u32,
    ) -> Result<u64, FfiError> {
        self.facade
            .start_synthetic_stream(total_rows, column_count)
            .map_err(FfiError::from)
    }

    /// Pull-based long-poll event stream (ADR-0003).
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

    /// Bounded batch transfer (`<= 512 rows` or `<= 1 MiB` whichever comes first).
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
}

/// Rust-side helper for headless tests and benchmarks.
pub fn assemble_engine(data_dir: String) -> Result<CoreEngineFacade, EngineError> {
    let drivers = vec![
        tableray_mysql::descriptor(),
        tableray_postgres::descriptor(),
    ];
    CoreEngineFacade::initialize(CoreEngineConfig::with_data_dir(data_dir), drivers)
}

impl From<Dialect> for FfiDialect {
    fn from(value: Dialect) -> Self {
        match value {
            Dialect::MySql84 => Self::MySql84,
            Dialect::Postgres17 => Self::Postgres17,
        }
    }
}

impl From<DriverDescriptor> for FfiDriverDescriptor {
    fn from(d: DriverDescriptor) -> Self {
        Self {
            dialect: d.dialect.into(),
            driver_crate: d.driver_crate,
            target_server_baseline: d.target_server_baseline,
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
