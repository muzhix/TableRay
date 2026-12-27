use serde::{Deserialize, Serialize};

use crate::{ConnectionId, ObjectIdentity};

/// Origin of a persisted `VerificationItem` (ADR-0002).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VerificationSourceKind {
    TaskJob,
    QueryRun,
}

/// Tiered write-gating scope per ADR-0002:
/// - `Object`: hard-blocks subsequent GUI writes & DDL on that table.
/// - `Database`: persistent window banner + explicit double-confirmation before GUI write/DDL.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VerificationScope {
    Object {
        target: ObjectIdentity,
    },
    Database {
        connection_id: ConnectionId,
        database: String,
    },
}

/// Lifecycle status of a `VerificationItem`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VerificationStatus {
    Open,
    VerifiedByReadback,
    ManuallyCleared,
}

/// First-class persisted unknown-commit / mid-execution disconnect record (ADR-0002).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerificationItem {
    pub verification_id: String,
    pub source_kind: VerificationSourceKind,
    pub source_ref_id: String,
    pub scope: VerificationScope,
    pub expected_summary_json: String,
    pub status: VerificationStatus,
    pub resolution_note: Option<String>,
    pub created_at: String,
    pub resolved_at: Option<String>,
}

/// Persisted SQL execution history record (only persisted under `SafetyProfile::Standard`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryHistoryEntry {
    pub history_id: String,
    pub connection_id: ConnectionId,
    pub database_name: String,
    pub sql_text: String,
    pub execution_status: String,
    pub duration_ms: u64,
    pub executed_at: String,
}

/// Persisted non-sensitive workspace layout snapshot (never stores credentials, transactions, or replayable SQL).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceLayoutRecord {
    pub workspace_id: String,
    pub connection_id: ConnectionId,
    pub open_documents_json: String,
    pub table_view_prefs_json: String,
    pub panel_geometry_json: String,
    pub updated_at: String,
}
