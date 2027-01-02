use tableray_domain::{
    AttentionSummary, BinaryEncoding, ColumnEditInfo, ColumnEditMode, ColumnMeta, ConflictKind,
    ConflictRecord, ConnectionId, CopyAsFormat, CopyAsRequest, CsvExportMode, CsvNullSentinel,
    EditDraftSubmission, ErrorCategory, ExecutionReceiptRecord, ExportFormat, ExportOutcome,
    ExportPreviewSample, ExportScope, ExportSpec, JsonExportStyle, LineEnding, ObjectIdentity,
    RowApplyOutcome, RowChangePlan, RowDeleteDraft, RowIdentity, RowInsertDraft, RowPlanStep,
    RowUpdateDraft, SqlDumpContent, SqlExportOptions, SqlInsertStyle, TableEditCapability,
    TableExportItem, TaskJobRecord, TaskKind, TaskProgress, TaskStatus, TextFileEncoding, TypedRow,
    UnloadedCellLocator, VerificationExpectedRowOp, VerificationProbeResult,
    VerificationProbeVerdict, VerificationRowProbeDetail, VerificationRowProbeStatus,
    WriteApproval,
};

use crate::{
    FfiBrowseSpec, FfiColumnMeta, FfiEngineKind, FfiError, FfiErrorCategory, FfiNamedTypedValue,
    FfiObjectIdentity, FfiRowIdentity, FfiTypedRow, FfiTypedValue,
};

// --- Editability & Row Change Plan DTOs ---

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiColumnEditMode {
    Editable,
    NullOnlyWhenNullable { reason: String },
    ReadOnly { reason: String },
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiColumnEditInfo {
    pub meta: FfiColumnMeta,
    pub is_primary_key: bool,
    pub is_generated: bool,
    pub is_auto_increment_or_identity: bool,
    pub has_default: bool,
    pub edit_mode: FfiColumnEditMode,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiTableEditCapability {
    pub target: FfiObjectIdentity,
    pub schema_digest: String,
    pub editable: bool,
    pub read_only_reason: Option<String>,
    pub primary_key_columns: Vec<String>,
    pub columns: Vec<FfiColumnEditInfo>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiRowInsertDraft {
    pub client_row_key: String,
    pub cells: Vec<FfiNamedTypedValue>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiRowUpdateDraft {
    pub row_identity: FfiRowIdentity,
    pub loaded_original_cells: Vec<FfiNamedTypedValue>,
    pub changed_cells: Vec<FfiNamedTypedValue>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiRowDeleteDraft {
    pub row_identity: FfiRowIdentity,
    pub loaded_original_cells: Vec<FfiNamedTypedValue>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiEditDraftSubmission {
    pub target: FfiObjectIdentity,
    pub base_schema_digest: String,
    pub inserts: Vec<FfiRowInsertDraft>,
    pub updates: Vec<FfiRowUpdateDraft>,
    pub deletes: Vec<FfiRowDeleteDraft>,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiRowPlanStep {
    Insert { draft: FfiRowInsertDraft },
    Update { draft: FfiRowUpdateDraft },
    Delete { draft: FfiRowDeleteDraft },
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiRowChangePlan {
    pub plan_id: String,
    pub target: FfiObjectIdentity,
    pub base_schema_digest: String,
    pub steps: Vec<FfiRowPlanStep>,
    pub insert_count: u32,
    pub update_count: u32,
    pub delete_count: u32,
    pub changed_cell_count: u32,
    pub preview_sql: Vec<String>,
    pub readable_preview_sql: Vec<String>,
    pub requires_protected_confirmation: bool,
    pub protected_target_label: String,
    pub unacknowledged_db_verifications: Vec<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiWriteApproval {
    pub expected_config_revision: u64,
    pub protected_confirmation_text: Option<String>,
    pub acknowledged_db_verifications: Vec<String>,
    pub risk_confirmed: bool,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiConflictKind {
    ValueChanged,
    RowAlreadyDeleted,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiConflictRecord {
    pub row_identity: FfiRowIdentity,
    pub column_name: String,
    pub kind: FfiConflictKind,
    pub original_value: FfiTypedValue,
    pub current_value: FfiTypedValue,
    pub intended_value: Option<FfiTypedValue>,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiRowApplyOutcome {
    Committed {
        task_id: String,
        receipt_id: String,
        inserted: u64,
        updated: u64,
        deleted: u64,
    },
    CommittedReadbackFailed {
        task_id: String,
        receipt_id: String,
        inserted: u64,
        updated: u64,
        deleted: u64,
        readback_error_detail: String,
    },
    Conflict {
        task_id: String,
        receipt_id: String,
        conflicts: Vec<FfiConflictRecord>,
    },
    PendingVerification {
        task_id: String,
        receipt_id: String,
        verification_id: String,
        error_detail: String,
    },
}

// --- Task Center & Verification Probe DTOs ---

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiTaskKind {
    RowApply,
    DdlApply,
    Export,
    Import,
    ScriptRun,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiTaskStatus {
    Running,
    Succeeded,
    Failed,
    Cancelled,
    PendingVerification,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiTaskProgress {
    pub rows_processed: u64,
    pub total_rows_estimate: Option<u64>,
    pub bytes_written: u64,
    pub elapsed_ms: u64,
    pub phase_label: String,
    pub output_path: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiTaskJobRecord {
    pub task_id: String,
    pub task_kind: FfiTaskKind,
    pub connection_id: String,
    pub plan_id: Option<String>,
    pub scope_summary: String,
    pub status: FfiTaskStatus,
    pub progress: FfiTaskProgress,
    pub started_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiExecutionReceiptRecord {
    pub receipt_id: String,
    pub task_id: String,
    pub step_index: u32,
    pub phase: String,
    pub affected_summary: String,
    pub error_category: Option<FfiErrorCategory>,
    pub server_code: Option<u32>,
    pub sqlstate: Option<String>,
    pub safe_to_retry: bool,
    pub verification_guide: Option<String>,
    pub recorded_at: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiAttentionSummary {
    pub open_verification_count: u32,
    pub failed_attention_count: u32,
    pub running_task_count: u32,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiVerificationExpectedRowOp {
    Insert,
    Update,
    Delete,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiVerificationRowProbeStatus {
    MatchedIntended,
    MatchedOriginal,
    Diverged,
    NeedsManualCheck,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiVerificationRowProbeDetail {
    pub op: FfiVerificationExpectedRowOp,
    pub row_identity: Option<FfiRowIdentity>,
    pub status: FfiVerificationRowProbeStatus,
    pub expected_cells: Vec<FfiNamedTypedValue>,
    pub actual_cells: Vec<FfiNamedTypedValue>,
    pub note: String,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiVerificationProbeVerdict {
    AllMatchedCommitted,
    StillAtOriginal,
    MixedOrNeedsManualCheck,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiVerificationProbeResult {
    pub verification_id: String,
    pub verdict: FfiVerificationProbeVerdict,
    pub summary: String,
    pub row_details: Vec<FfiVerificationRowProbeDetail>,
}

// --- Export DTOs ---

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiCsvExportMode {
    Rfc4180Lossless,
    SpreadsheetSafe,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiCsvNullSentinel {
    EmptyUnquoted,
    Custom { token: String },
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiTextFileEncoding {
    Utf8,
    Utf8Bom,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiLineEnding {
    Crlf,
    Lf,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiBinaryEncoding {
    HexPrefixed,
    Base64,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiJsonExportStyle {
    JsonArray,
    Ndjson,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiSqlDumpContent {
    StructureOnly,
    DataOnly,
    StructureAndData,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiSqlInsertStyle {
    SingleRow,
    Extended {
        max_rows_per_stmt: u32,
        max_bytes_per_stmt: u32,
    },
    InsertIgnore {
        max_rows_per_stmt: u32,
        max_bytes_per_stmt: u32,
    },
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSqlExportOptions {
    pub engine_kind: FfiEngineKind,
    pub content: FfiSqlDumpContent,
    pub insert_style: FfiSqlInsertStyle,
    pub include_column_names: bool,
    pub include_drop_table: bool,
    pub drop_cascade: bool,
    pub wrap_in_transaction: bool,
    pub disable_foreign_key_checks: bool,
    pub sync_auto_increment_or_sequence: bool,
    pub include_indexes_and_constraints: bool,
    pub override_target_table_name: Option<String>,
    pub line_ending: FfiLineEnding,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiExportFormat {
    Csv {
        mode: FfiCsvExportMode,
        null_sentinel: FfiCsvNullSentinel,
        include_header: bool,
        delimiter: u8,
        quote_char: u8,
        line_ending: FfiLineEnding,
        encoding: FfiTextFileEncoding,
        binary_encoding: FfiBinaryEncoding,
    },
    Json {
        style: FfiJsonExportStyle,
        pretty_print: bool,
        preserve_big_numbers_as_string: bool,
        binary_encoding: FfiBinaryEncoding,
    },
    SqlScript {
        options: FfiSqlExportOptions,
    },
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiUnloadedCellLocator {
    pub row_index: u32,
    pub column_ordinal: u32,
    pub column_name: String,
    pub row_identity: FfiRowIdentity,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiTableExportItem {
    pub target: FfiObjectIdentity,
    pub selected_columns: Option<Vec<String>>,
    pub browse_spec: Option<FfiBrowseSpec>,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiExportScope {
    Selection {
        connection_id: Option<String>,
        config_revision: Option<u64>,
        source_identity: Option<FfiObjectIdentity>,
        columns: Vec<FfiColumnMeta>,
        rows: Vec<FfiTypedRow>,
        unloaded_locators: Vec<FfiUnloadedCellLocator>,
        selected_columns: Option<Vec<String>>,
    },
    LoadedBuffer {
        source_identity: Option<FfiObjectIdentity>,
        columns: Vec<FfiColumnMeta>,
        rows: Vec<FfiTypedRow>,
        is_truncated: bool,
        selected_columns: Option<Vec<String>>,
    },
    FullTableBrowse {
        connection_id: String,
        config_revision: u64,
        browse_spec: FfiBrowseSpec,
        selected_columns: Option<Vec<String>>,
        consistent_snapshot: bool,
    },
    FullConfirmedQuery {
        connection_id: String,
        config_revision: u64,
        database: String,
        schema: Option<String>,
        confirmed_sql: String,
        selected_columns: Option<Vec<String>>,
    },
    MultiTable {
        connection_id: String,
        config_revision: u64,
        tables: Vec<FfiTableExportItem>,
        consistent_snapshot: bool,
        continue_on_table_error: bool,
    },
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiExportSpec {
    pub scope: FfiExportScope,
    pub format: FfiExportFormat,
    pub target_label: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiExportPreviewSample {
    pub preview_text: String,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiExportOutcome {
    pub task_id: String,
    pub rows_written: u64,
    pub bytes_written: u64,
    pub output_path: String,
    pub cancelled: bool,
    pub uncovered_summary: Vec<String>,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiCopyAsFormat {
    Tsv {
        include_header: bool,
        header_only: bool,
    },
    Csv {
        include_header: bool,
        mode: FfiCsvExportMode,
    },
    Json {
        pretty: bool,
        preserve_big_numbers_as_string: bool,
    },
    SqlInsert {
        include_column_names: bool,
        extended: bool,
    },
    SqlUpdate,
    MarkdownTable,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiCopyAsRequest {
    pub engine_kind: FfiEngineKind,
    pub target: Option<FfiObjectIdentity>,
    pub columns: Vec<FfiColumnMeta>,
    pub rows: Vec<FfiTypedRow>,
    pub primary_key_columns: Vec<String>,
    pub format: FfiCopyAsFormat,
}

// --- Conversions ---

impl From<ColumnEditMode> for FfiColumnEditMode {
    fn from(v: ColumnEditMode) -> Self {
        match v {
            ColumnEditMode::Editable => Self::Editable,
            ColumnEditMode::NullOnlyWhenNullable { reason } => {
                Self::NullOnlyWhenNullable { reason }
            }
            ColumnEditMode::ReadOnly { reason } => Self::ReadOnly { reason },
        }
    }
}

impl From<ColumnEditInfo> for FfiColumnEditInfo {
    fn from(v: ColumnEditInfo) -> Self {
        Self {
            meta: v.meta.into(),
            is_primary_key: v.is_primary_key,
            is_generated: v.is_generated,
            is_auto_increment_or_identity: v.is_auto_increment_or_identity,
            has_default: v.has_default,
            edit_mode: v.edit_mode.into(),
        }
    }
}

impl From<TableEditCapability> for FfiTableEditCapability {
    fn from(v: TableEditCapability) -> Self {
        Self {
            target: v.target.into(),
            schema_digest: v.schema_digest,
            editable: v.editable,
            read_only_reason: v.read_only_reason,
            primary_key_columns: v.primary_key_columns,
            columns: v.columns.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<RowIdentity> for FfiRowIdentity {
    fn from(v: RowIdentity) -> Self {
        Self {
            target: v.target.into(),
            pk_values: v.pk_values.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<tableray_domain::NamedTypedValue> for FfiNamedTypedValue {
    fn from(v: tableray_domain::NamedTypedValue) -> Self {
        Self {
            column_name: v.column_name,
            value: v.value.into(),
        }
    }
}

impl From<FfiRowInsertDraft> for RowInsertDraft {
    fn from(v: FfiRowInsertDraft) -> Self {
        Self {
            client_row_key: v.client_row_key,
            cells: v.cells.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<RowInsertDraft> for FfiRowInsertDraft {
    fn from(v: RowInsertDraft) -> Self {
        Self {
            client_row_key: v.client_row_key,
            cells: v.cells.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<FfiRowUpdateDraft> for RowUpdateDraft {
    fn from(v: FfiRowUpdateDraft) -> Self {
        Self {
            row_identity: v.row_identity.into(),
            loaded_original_cells: v
                .loaded_original_cells
                .into_iter()
                .map(Into::into)
                .collect(),
            changed_cells: v.changed_cells.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<RowUpdateDraft> for FfiRowUpdateDraft {
    fn from(v: RowUpdateDraft) -> Self {
        Self {
            row_identity: v.row_identity.into(),
            loaded_original_cells: v
                .loaded_original_cells
                .into_iter()
                .map(Into::into)
                .collect(),
            changed_cells: v.changed_cells.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<FfiRowDeleteDraft> for RowDeleteDraft {
    fn from(v: FfiRowDeleteDraft) -> Self {
        Self {
            row_identity: v.row_identity.into(),
            loaded_original_cells: v
                .loaded_original_cells
                .into_iter()
                .map(Into::into)
                .collect(),
        }
    }
}

impl From<RowDeleteDraft> for FfiRowDeleteDraft {
    fn from(v: RowDeleteDraft) -> Self {
        Self {
            row_identity: v.row_identity.into(),
            loaded_original_cells: v
                .loaded_original_cells
                .into_iter()
                .map(Into::into)
                .collect(),
        }
    }
}

impl From<FfiEditDraftSubmission> for EditDraftSubmission {
    fn from(v: FfiEditDraftSubmission) -> Self {
        Self {
            target: ObjectIdentity::from(v.target),
            base_schema_digest: v.base_schema_digest,
            inserts: v.inserts.into_iter().map(Into::into).collect(),
            updates: v.updates.into_iter().map(Into::into).collect(),
            deletes: v.deletes.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<RowPlanStep> for FfiRowPlanStep {
    fn from(v: RowPlanStep) -> Self {
        match v {
            RowPlanStep::Insert(d) => Self::Insert { draft: d.into() },
            RowPlanStep::Update(d) => Self::Update { draft: d.into() },
            RowPlanStep::Delete(d) => Self::Delete { draft: d.into() },
        }
    }
}

impl From<RowChangePlan> for FfiRowChangePlan {
    fn from(v: RowChangePlan) -> Self {
        Self {
            plan_id: v.plan_id,
            target: v.target.into(),
            base_schema_digest: v.base_schema_digest,
            steps: v.steps.into_iter().map(Into::into).collect(),
            insert_count: v.insert_count,
            update_count: v.update_count,
            delete_count: v.delete_count,
            changed_cell_count: v.changed_cell_count,
            preview_sql: v.preview_sql,
            readable_preview_sql: v.readable_preview_sql,
            requires_protected_confirmation: v.requires_protected_confirmation,
            protected_target_label: v.protected_target_label,
            unacknowledged_db_verifications: v.unacknowledged_db_verifications,
            created_at: v.created_at,
        }
    }
}

impl From<FfiWriteApproval> for WriteApproval {
    fn from(v: FfiWriteApproval) -> Self {
        Self {
            expected_config_revision: v.expected_config_revision,
            protected_confirmation_text: v.protected_confirmation_text,
            acknowledged_db_verifications: v.acknowledged_db_verifications,
            risk_confirmed: v.risk_confirmed,
        }
    }
}

impl From<ConflictKind> for FfiConflictKind {
    fn from(v: ConflictKind) -> Self {
        match v {
            ConflictKind::ValueChanged => Self::ValueChanged,
            ConflictKind::RowAlreadyDeleted => Self::RowAlreadyDeleted,
        }
    }
}

impl From<ConflictRecord> for FfiConflictRecord {
    fn from(v: ConflictRecord) -> Self {
        Self {
            row_identity: v.row_identity.into(),
            column_name: v.column_name,
            kind: v.kind.into(),
            original_value: v.original_value.into(),
            current_value: v.current_value.into(),
            intended_value: v.intended_value.map(Into::into),
        }
    }
}

impl From<RowApplyOutcome> for FfiRowApplyOutcome {
    fn from(v: RowApplyOutcome) -> Self {
        match v {
            RowApplyOutcome::Committed {
                task_id,
                receipt_id,
                inserted,
                updated,
                deleted,
            } => Self::Committed {
                task_id,
                receipt_id,
                inserted,
                updated,
                deleted,
            },
            RowApplyOutcome::CommittedReadbackFailed {
                task_id,
                receipt_id,
                inserted,
                updated,
                deleted,
                readback_error,
            } => Self::CommittedReadbackFailed {
                task_id,
                receipt_id,
                inserted,
                updated,
                deleted,
                readback_error_detail: readback_error.ui_detail,
            },
            RowApplyOutcome::Conflict {
                task_id,
                receipt_id,
                conflicts,
            } => Self::Conflict {
                task_id,
                receipt_id,
                conflicts: conflicts.into_iter().map(Into::into).collect(),
            },
            RowApplyOutcome::PendingVerification {
                task_id,
                receipt_id,
                verification_id,
                error,
            } => Self::PendingVerification {
                task_id,
                receipt_id,
                verification_id,
                error_detail: error.ui_detail,
            },
        }
    }
}

impl From<TaskKind> for FfiTaskKind {
    fn from(v: TaskKind) -> Self {
        match v {
            TaskKind::RowApply => Self::RowApply,
            TaskKind::DdlApply => Self::DdlApply,
            TaskKind::Export => Self::Export,
            TaskKind::Import => Self::Import,
            TaskKind::ScriptRun => Self::ScriptRun,
        }
    }
}

impl From<TaskStatus> for FfiTaskStatus {
    fn from(v: TaskStatus) -> Self {
        match v {
            TaskStatus::Running => Self::Running,
            TaskStatus::Succeeded => Self::Succeeded,
            TaskStatus::Failed => Self::Failed,
            TaskStatus::Cancelled => Self::Cancelled,
            TaskStatus::PendingVerification => Self::PendingVerification,
        }
    }
}

impl From<TaskProgress> for FfiTaskProgress {
    fn from(v: TaskProgress) -> Self {
        Self {
            rows_processed: v.rows_processed,
            total_rows_estimate: v.total_rows_estimate,
            bytes_written: v.bytes_written,
            elapsed_ms: v.elapsed_ms,
            phase_label: v.phase_label,
            output_path: v.output_path,
        }
    }
}

impl From<TaskJobRecord> for FfiTaskJobRecord {
    fn from(v: TaskJobRecord) -> Self {
        Self {
            task_id: v.task_id,
            task_kind: v.task_kind.into(),
            connection_id: v.connection_id.0,
            plan_id: v.plan_id,
            scope_summary: v.scope_summary,
            status: v.status.into(),
            progress: v.progress.into(),
            started_at: v.started_at,
            finished_at: v.finished_at,
        }
    }
}

impl From<ErrorCategory> for FfiErrorCategory {
    fn from(cat: ErrorCategory) -> Self {
        match cat {
            ErrorCategory::Network => Self::Network,
            ErrorCategory::Auth => Self::Auth,
            ErrorCategory::Permission => Self::Permission,
            ErrorCategory::Syntax => Self::Syntax,
            ErrorCategory::Constraint => Self::Constraint,
            ErrorCategory::Conflict => Self::Conflict,
            ErrorCategory::Cancelled => Self::Cancelled,
            ErrorCategory::Protocol => Self::Protocol,
            ErrorCategory::UnknownCommit => Self::UnknownCommit,
            ErrorCategory::Internal => Self::Internal,
        }
    }
}

impl From<ExecutionReceiptRecord> for FfiExecutionReceiptRecord {
    fn from(v: ExecutionReceiptRecord) -> Self {
        Self {
            receipt_id: v.receipt_id,
            task_id: v.task_id,
            step_index: v.step_index,
            phase: v.phase,
            affected_summary: v.affected_summary,
            error_category: v.error_category.map(Into::into),
            server_code: v.server_code,
            sqlstate: v.sqlstate,
            safe_to_retry: v.safe_to_retry,
            verification_guide: v.verification_guide,
            recorded_at: v.recorded_at,
        }
    }
}

impl From<AttentionSummary> for FfiAttentionSummary {
    fn from(v: AttentionSummary) -> Self {
        Self {
            open_verification_count: v.open_verification_count,
            failed_attention_count: v.failed_attention_count,
            running_task_count: v.running_task_count,
        }
    }
}

impl From<VerificationExpectedRowOp> for FfiVerificationExpectedRowOp {
    fn from(v: VerificationExpectedRowOp) -> Self {
        match v {
            VerificationExpectedRowOp::Insert => Self::Insert,
            VerificationExpectedRowOp::Update => Self::Update,
            VerificationExpectedRowOp::Delete => Self::Delete,
        }
    }
}

impl From<VerificationRowProbeStatus> for FfiVerificationRowProbeStatus {
    fn from(v: VerificationRowProbeStatus) -> Self {
        match v {
            VerificationRowProbeStatus::MatchedIntended => Self::MatchedIntended,
            VerificationRowProbeStatus::MatchedOriginal => Self::MatchedOriginal,
            VerificationRowProbeStatus::Diverged => Self::Diverged,
            VerificationRowProbeStatus::NeedsManualCheck => Self::NeedsManualCheck,
        }
    }
}

impl From<VerificationRowProbeDetail> for FfiVerificationRowProbeDetail {
    fn from(v: VerificationRowProbeDetail) -> Self {
        Self {
            op: v.op.into(),
            row_identity: v.row_identity.map(Into::into),
            status: v.status.into(),
            expected_cells: v.expected_cells.into_iter().map(Into::into).collect(),
            actual_cells: v.actual_cells.into_iter().map(Into::into).collect(),
            note: v.note,
        }
    }
}

impl From<VerificationProbeVerdict> for FfiVerificationProbeVerdict {
    fn from(v: VerificationProbeVerdict) -> Self {
        match v {
            VerificationProbeVerdict::AllMatchedCommitted => Self::AllMatchedCommitted,
            VerificationProbeVerdict::StillAtOriginal => Self::StillAtOriginal,
            VerificationProbeVerdict::MixedOrNeedsManualCheck => Self::MixedOrNeedsManualCheck,
        }
    }
}

impl From<VerificationProbeResult> for FfiVerificationProbeResult {
    fn from(v: VerificationProbeResult) -> Self {
        Self {
            verification_id: v.verification_id,
            verdict: v.verdict.into(),
            summary: v.summary,
            row_details: v.row_details.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<FfiCsvExportMode> for CsvExportMode {
    fn from(v: FfiCsvExportMode) -> Self {
        match v {
            FfiCsvExportMode::Rfc4180Lossless => Self::Rfc4180Lossless,
            FfiCsvExportMode::SpreadsheetSafe => Self::SpreadsheetSafe,
        }
    }
}

impl From<FfiCsvNullSentinel> for CsvNullSentinel {
    fn from(v: FfiCsvNullSentinel) -> Self {
        match v {
            FfiCsvNullSentinel::EmptyUnquoted => Self::EmptyUnquoted,
            FfiCsvNullSentinel::Custom { token } => Self::Custom { token },
        }
    }
}

impl From<FfiTextFileEncoding> for TextFileEncoding {
    fn from(v: FfiTextFileEncoding) -> Self {
        match v {
            FfiTextFileEncoding::Utf8 => Self::Utf8,
            FfiTextFileEncoding::Utf8Bom => Self::Utf8Bom,
        }
    }
}

impl From<FfiLineEnding> for LineEnding {
    fn from(v: FfiLineEnding) -> Self {
        match v {
            FfiLineEnding::Crlf => Self::Crlf,
            FfiLineEnding::Lf => Self::Lf,
        }
    }
}

impl From<FfiBinaryEncoding> for BinaryEncoding {
    fn from(v: FfiBinaryEncoding) -> Self {
        match v {
            FfiBinaryEncoding::HexPrefixed => Self::HexPrefixed,
            FfiBinaryEncoding::Base64 => Self::Base64,
        }
    }
}

impl From<FfiJsonExportStyle> for JsonExportStyle {
    fn from(v: FfiJsonExportStyle) -> Self {
        match v {
            FfiJsonExportStyle::JsonArray => Self::JsonArray,
            FfiJsonExportStyle::Ndjson => Self::Ndjson,
        }
    }
}

impl From<FfiSqlDumpContent> for SqlDumpContent {
    fn from(v: FfiSqlDumpContent) -> Self {
        match v {
            FfiSqlDumpContent::StructureOnly => Self::StructureOnly,
            FfiSqlDumpContent::DataOnly => Self::DataOnly,
            FfiSqlDumpContent::StructureAndData => Self::StructureAndData,
        }
    }
}

impl From<FfiSqlInsertStyle> for SqlInsertStyle {
    fn from(v: FfiSqlInsertStyle) -> Self {
        match v {
            FfiSqlInsertStyle::SingleRow => Self::SingleRow,
            FfiSqlInsertStyle::Extended {
                max_rows_per_stmt,
                max_bytes_per_stmt,
            } => Self::Extended {
                max_rows_per_stmt,
                max_bytes_per_stmt,
            },
            FfiSqlInsertStyle::InsertIgnore {
                max_rows_per_stmt,
                max_bytes_per_stmt,
            } => Self::InsertIgnore {
                max_rows_per_stmt,
                max_bytes_per_stmt,
            },
        }
    }
}

impl From<FfiSqlExportOptions> for SqlExportOptions {
    fn from(v: FfiSqlExportOptions) -> Self {
        Self {
            engine_kind: v.engine_kind.into(),
            content: v.content.into(),
            insert_style: v.insert_style.into(),
            include_column_names: v.include_column_names,
            include_drop_table: v.include_drop_table,
            drop_cascade: v.drop_cascade,
            wrap_in_transaction: v.wrap_in_transaction,
            disable_foreign_key_checks: v.disable_foreign_key_checks,
            sync_auto_increment_or_sequence: v.sync_auto_increment_or_sequence,
            include_indexes_and_constraints: v.include_indexes_and_constraints,
            override_target_table_name: v.override_target_table_name,
            line_ending: v.line_ending.into(),
        }
    }
}

impl From<FfiExportFormat> for ExportFormat {
    fn from(v: FfiExportFormat) -> Self {
        match v {
            FfiExportFormat::Csv {
                mode,
                null_sentinel,
                include_header,
                delimiter,
                quote_char,
                line_ending,
                encoding,
                binary_encoding,
            } => Self::Csv {
                mode: mode.into(),
                null_sentinel: null_sentinel.into(),
                include_header,
                delimiter,
                quote_char,
                line_ending: line_ending.into(),
                encoding: encoding.into(),
                binary_encoding: binary_encoding.into(),
            },
            FfiExportFormat::Json {
                style,
                pretty_print,
                preserve_big_numbers_as_string,
                binary_encoding,
            } => Self::Json {
                style: style.into(),
                pretty_print,
                preserve_big_numbers_as_string,
                binary_encoding: binary_encoding.into(),
            },
            FfiExportFormat::SqlScript { options } => Self::SqlScript {
                options: options.into(),
            },
        }
    }
}

impl From<FfiColumnMeta> for ColumnMeta {
    fn from(v: FfiColumnMeta) -> Self {
        Self {
            ordinal: v.ordinal,
            name: v.name,
            dialect_type: v.dialect_type,
            nullable: v.nullable,
        }
    }
}

impl From<FfiTypedRow> for TypedRow {
    fn from(v: FfiTypedRow) -> Self {
        Self {
            values: v.values.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<FfiUnloadedCellLocator> for UnloadedCellLocator {
    fn from(v: FfiUnloadedCellLocator) -> Self {
        Self {
            row_index: v.row_index,
            column_ordinal: v.column_ordinal,
            column_name: v.column_name,
            row_identity: v.row_identity.into(),
        }
    }
}

impl From<FfiTableExportItem> for TableExportItem {
    fn from(v: FfiTableExportItem) -> Self {
        Self {
            target: v.target.into(),
            selected_columns: v.selected_columns,
            browse_spec: v.browse_spec.map(Into::into),
        }
    }
}

impl From<FfiExportScope> for ExportScope {
    fn from(v: FfiExportScope) -> Self {
        match v {
            FfiExportScope::Selection {
                connection_id,
                config_revision,
                source_identity,
                columns,
                rows,
                unloaded_locators,
                selected_columns,
            } => Self::Selection {
                connection_id: connection_id.map(ConnectionId),
                config_revision,
                source_identity: source_identity.map(Into::into),
                columns: columns.into_iter().map(Into::into).collect(),
                rows: rows.into_iter().map(Into::into).collect(),
                unloaded_locators: unloaded_locators.into_iter().map(Into::into).collect(),
                selected_columns,
            },
            FfiExportScope::LoadedBuffer {
                source_identity,
                columns,
                rows,
                is_truncated,
                selected_columns,
            } => Self::LoadedBuffer {
                source_identity: source_identity.map(Into::into),
                columns: columns.into_iter().map(Into::into).collect(),
                rows: rows.into_iter().map(Into::into).collect(),
                is_truncated,
                selected_columns,
            },
            FfiExportScope::FullTableBrowse {
                connection_id,
                config_revision,
                browse_spec,
                selected_columns,
                consistent_snapshot,
            } => Self::FullTableBrowse {
                connection_id: ConnectionId(connection_id),
                config_revision,
                browse_spec: browse_spec.into(),
                selected_columns,
                consistent_snapshot,
            },
            FfiExportScope::FullConfirmedQuery {
                connection_id,
                config_revision,
                database,
                schema,
                confirmed_sql,
                selected_columns,
            } => Self::FullConfirmedQuery {
                connection_id: ConnectionId(connection_id),
                config_revision,
                database,
                schema,
                confirmed_sql,
                selected_columns,
            },
            FfiExportScope::MultiTable {
                connection_id,
                config_revision,
                tables,
                consistent_snapshot,
                continue_on_table_error,
            } => Self::MultiTable {
                connection_id: ConnectionId(connection_id),
                config_revision,
                tables: tables.into_iter().map(Into::into).collect(),
                consistent_snapshot,
                continue_on_table_error,
            },
        }
    }
}

impl From<FfiExportSpec> for ExportSpec {
    fn from(v: FfiExportSpec) -> Self {
        Self {
            scope: v.scope.into(),
            format: v.format.into(),
            target_label: v.target_label,
        }
    }
}

impl From<ExportPreviewSample> for FfiExportPreviewSample {
    fn from(v: ExportPreviewSample) -> Self {
        Self {
            preview_text: v.preview_text,
            warnings: v.warnings,
        }
    }
}

impl From<ExportOutcome> for FfiExportOutcome {
    fn from(v: ExportOutcome) -> Self {
        Self {
            task_id: v.task_id,
            rows_written: v.rows_written,
            bytes_written: v.bytes_written,
            output_path: v.output_path,
            cancelled: v.cancelled,
            uncovered_summary: v.uncovered_summary,
        }
    }
}

impl From<FfiCopyAsFormat> for CopyAsFormat {
    fn from(v: FfiCopyAsFormat) -> Self {
        match v {
            FfiCopyAsFormat::Tsv {
                include_header,
                header_only,
            } => Self::Tsv {
                include_header,
                header_only,
            },
            FfiCopyAsFormat::Csv {
                include_header,
                mode,
            } => Self::Csv {
                include_header,
                mode: mode.into(),
            },
            FfiCopyAsFormat::Json {
                pretty,
                preserve_big_numbers_as_string,
            } => Self::Json {
                pretty,
                preserve_big_numbers_as_string,
            },
            FfiCopyAsFormat::SqlInsert {
                include_column_names,
                extended,
            } => Self::SqlInsert {
                include_column_names,
                extended,
            },
            FfiCopyAsFormat::SqlUpdate => Self::SqlUpdate,
            FfiCopyAsFormat::MarkdownTable => Self::MarkdownTable,
        }
    }
}

impl From<FfiCopyAsRequest> for CopyAsRequest {
    fn from(v: FfiCopyAsRequest) -> Self {
        Self {
            engine_kind: v.engine_kind.into(),
            target: v.target.map(Into::into),
            columns: v.columns.into_iter().map(Into::into).collect(),
            rows: v.rows.into_iter().map(Into::into).collect(),
            primary_key_columns: v.primary_key_columns,
            format: v.format.into(),
        }
    }
}

#[allow(dead_code)]
fn _assert_ffi_error_reachable(_: &FfiError) {}
