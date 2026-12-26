use serde::{Deserialize, Serialize};

use crate::{Dialect, SessionGeneration};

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
    pub dialect: Dialect,
    pub driver_crate: String,
    pub target_server_baseline: String,
}
