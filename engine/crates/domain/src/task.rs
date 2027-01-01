use serde::{Deserialize, Serialize};

use crate::{ConnectionId, ErrorCategory, NamedTypedValue, ObjectIdentity, RowIdentity};

/// Persistent task kind aligned with `blueprint.md §8.1` and SQLite `task_jobs.task_kind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskKind {
    RowApply,
    DdlApply,
    Export,
    Import,
    ScriptRun,
}

impl TaskKind {
    #[must_use]
    pub const fn as_db_str(self) -> &'static str {
        match self {
            Self::RowApply => "row_apply",
            Self::DdlApply => "ddl_apply",
            Self::Export => "export",
            Self::Import => "import",
            Self::ScriptRun => "script_run",
        }
    }

    #[must_use]
    pub fn from_db_str(s: &str) -> Option<Self> {
        match s {
            "row_apply" => Some(Self::RowApply),
            "ddl_apply" => Some(Self::DdlApply),
            "export" => Some(Self::Export),
            "import" => Some(Self::Import),
            "script_run" => Some(Self::ScriptRun),
            _ => None,
        }
    }
}

/// Lifecycle state aligned with `blueprint.md §8.2` and SQLite `task_jobs.status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Running,
    Succeeded,
    Failed,
    Cancelled,
    PendingVerification,
}

impl TaskStatus {
    #[must_use]
    pub const fn as_db_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::PendingVerification => "pending_verification",
        }
    }

    #[must_use]
    pub fn from_db_str(s: &str) -> Option<Self> {
        match s {
            "running" => Some(Self::Running),
            "succeeded" => Some(Self::Succeeded),
            "failed" => Some(Self::Failed),
            "cancelled" => Some(Self::Cancelled),
            "pending_verification" => Some(Self::PendingVerification),
            _ => None,
        }
    }
}

/// Coalesced progress snapshot for background tasks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskProgress {
    pub rows_processed: u64,
    pub total_rows_estimate: Option<u64>,
    pub bytes_written: u64,
    pub elapsed_ms: u64,
    pub phase_label: String,
    #[serde(default)]
    pub output_path: Option<String>,
}

/// Persisted `task_jobs` record exposed to Task Center UI and headless diagnostics.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskJobRecord {
    pub task_id: String,
    pub task_kind: TaskKind,
    pub connection_id: ConnectionId,
    pub plan_id: Option<String>,
    pub scope_summary: String,
    pub status: TaskStatus,
    pub progress: TaskProgress,
    pub started_at: String,
    pub finished_at: Option<String>,
}

/// Persisted `execution_receipts` step audit record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionReceiptRecord {
    pub receipt_id: String,
    pub task_id: String,
    pub step_index: u32,
    pub phase: String,
    pub affected_summary: String,
    pub error_category: Option<ErrorCategory>,
    pub server_code: Option<u32>,
    pub sqlstate: Option<String>,
    pub safe_to_retry: bool,
    pub verification_guide: Option<String>,
    pub recorded_at: String,
}

/// Aggregated status counts driving menu bar priority (`Attention > Busy > Idle`, `DESIGN.md §7`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttentionSummary {
    pub open_verification_count: u32,
    pub failed_attention_count: u32,
    pub running_task_count: u32,
}

/// Row operation recorded inside `VerificationItem.expected_summary_json` for readback probing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationExpectedRowOp {
    Insert,
    Update,
    Delete,
}

/// Single expected row outcome persisted before committing so readback probe can compare
/// live database values against intended vs original values (`ADR-0002`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerificationExpectedRow {
    pub op: VerificationExpectedRowOp,
    pub row_identity: Option<RowIdentity>,
    pub original_cells: Vec<NamedTypedValue>,
    pub intended_cells: Vec<NamedTypedValue>,
}

/// Structured payload stored in `verification_items.expected_summary_json` (`schema_v = 1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerificationExpectedSummary {
    pub schema_v: u32,
    pub target: Option<ObjectIdentity>,
    pub sql_preview: Option<String>,
    pub rows: Vec<VerificationExpectedRow>,
}

/// Per-row readback probe status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationRowProbeStatus {
    MatchedIntended,
    MatchedOriginal,
    Diverged,
    NeedsManualCheck,
}

/// Detailed comparison between expected and live database cells for a single row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerificationRowProbeDetail {
    pub op: VerificationExpectedRowOp,
    pub row_identity: Option<RowIdentity>,
    pub status: VerificationRowProbeStatus,
    pub expected_cells: Vec<NamedTypedValue>,
    pub actual_cells: Vec<NamedTypedValue>,
    pub note: String,
}

/// Aggregate verdict produced by `probe_verification`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationProbeVerdict {
    AllMatchedCommitted,
    StillAtOriginal,
    MixedOrNeedsManualCheck,
}

/// Read-only verification probe result presented to the user before clearing a `VerificationItem`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerificationProbeResult {
    pub verification_id: String,
    pub verdict: VerificationProbeVerdict,
    pub summary: String,
    pub row_details: Vec<VerificationRowProbeDetail>,
}
