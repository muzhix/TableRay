use serde::{Deserialize, Serialize};

use crate::{EngineError, EngineKind, SessionGeneration};

/// Physical session isolation role per blueprint §5.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SessionPurpose {
    Browse,
    Query,
    Metadata,
    Apply,
    Control,
}

/// Four-state server transaction tracker (explicitly capturing PostgreSQL aborted state).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TransactionState {
    AutoCommit,
    InTransaction,
    InTransactionAborted,
    Unknown,
}

/// Query execution lifecycle state machine per blueprint §5.2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RunState {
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

/// Pull-model incremental run event (ADR-0003) tagged with `(session_gen, run_id, seq)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunEvent {
    pub session_gen: SessionGeneration,
    pub run_id: u64,
    pub seq: u64,
    pub state: RunState,
    pub rows_read: u64,
    pub message: Option<String>,
}

/// Static descriptor registered by each compile-time database driver crate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriverDescriptor {
    #[serde(alias = "dialect")]
    pub engine_kind: EngineKind,
    pub driver_crate: String,
    pub target_server_baseline: String,
    pub default_port: u16,
    pub uses_schema_namespace: bool,
    pub default_schema_name: Option<String>,
    pub requires_reconnect_on_database_switch: bool,
}

/// First section of a `ScriptRunReport`: one statement that ran to completion (`blueprint.md §5.2`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptStatementOutcome {
    pub index: u32,
    pub sql_preview: String,
    pub start_line: u32,
    pub start_col: u32,
    pub duration_ms: u64,
    pub affected_rows: Option<u64>,
    pub result_row_count: Option<u64>,
}

/// Second section of a `ScriptRunReport`: the statement where fail-fast execution stopped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptFailedStatement {
    pub index: u32,
    pub sql_preview: String,
    pub start_line: u32,
    pub start_col: u32,
    pub error: EngineError,
}

/// Third section of a `ScriptRunReport`: statements that were never dispatched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptSkippedStatement {
    pub index: u32,
    pub sql_preview: String,
    pub start_line: u32,
    pub start_col: u32,
}

/// Three-part fail-fast execution report for multi-statement `ScriptRun` (`blueprint.md §5.2`, `M4-05`).
/// TableRay NEVER wraps scripts in an implicit transaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptRunReport {
    pub task_id: String,
    pub total_statements: u32,
    pub executed: Vec<ScriptStatementOutcome>,
    pub failed: Option<ScriptFailedStatement>,
    pub skipped: Vec<ScriptSkippedStatement>,
    pub cancelled: bool,
    pub unknown_after_disconnect: bool,
    pub verification_id: Option<String>,
    pub final_transaction_state: TransactionState,
    pub total_duration_ms: u64,
}
