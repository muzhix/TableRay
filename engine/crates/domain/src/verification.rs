use serde::{Deserialize, Serialize};

use crate::{ConnectionId, EngineKind, ObjectIdentity};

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
    pub schema_name: Option<String>,
    pub sql_text: String,
    pub execution_status: String,
    pub duration_ms: u64,
    pub row_count: Option<u64>,
    pub error_summary: Option<String>,
    pub verification_id: Option<String>,
    pub executed_at: String,
}

/// Paginated search result for local SQL query history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryHistoryPage {
    pub entries: Vec<QueryHistoryEntry>,
    pub total_count: u64,
    pub has_more: bool,
}

/// Persisted reusable SQL asset explicitly saved by the user (opening never auto-executes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedQueryEntry {
    pub saved_query_id: String,
    pub connection_id: Option<ConnectionId>,
    #[serde(alias = "dialect")]
    pub engine_kind: Option<EngineKind>,
    pub title: String,
    pub database_name: Option<String>,
    pub schema_name: Option<String>,
    pub sql_text: String,
    pub folder_name: String,
    pub is_pinned: bool,
    pub created_at: String,
    pub updated_at: String,
    pub last_opened_at: Option<String>,
}

/// Input draft for creating or updating a persisted saved query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedQueryDraft {
    pub saved_query_id: Option<String>,
    pub connection_id: Option<ConnectionId>,
    #[serde(alias = "dialect")]
    pub engine_kind: Option<EngineKind>,
    pub title: String,
    pub database_name: Option<String>,
    pub schema_name: Option<String>,
    pub sql_text: String,
    pub folder_name: String,
    pub is_pinned: bool,
}

/// Persisted path reference to a recently opened local `.sql` file (never stores file content).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentSqlFileEntry {
    pub recent_file_id: String,
    pub connection_id: ConnectionId,
    pub file_path: String,
    pub display_name: String,
    pub last_opened_at: String,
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
