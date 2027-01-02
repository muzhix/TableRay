use tableray_domain::{
    CreateTableDraft, CsvFormatOptions, DraftCreateColumn, ImportColumnMapping,
    ImportConflictStrategy, ImportIssueKind, ImportOutcome, ImportPrecheckIssue,
    ImportPrecheckReport, ImportSpec, RemainingCsvExportOutcome, ScriptFailedStatement,
    ScriptRunReport, ScriptSkippedStatement, ScriptStatementOutcome, SshPolicy,
};

use crate::m2_types::{FfiTransactionState, FfiVerificationItem};
use crate::m3_types::{FfiExecutionReceiptRecord, FfiTaskJobRecord};
use crate::schema_types::FfiColumnDefaultKind;
use crate::{FfiEngineKind, FfiError, FfiObjectIdentity, FfiTypedValue};

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiSshPolicy {
    None,
    OpenSsh {
        bastion_host: String,
        bastion_port: u16,
        bastion_user: String,
        identity_file: Option<String>,
        credential_ref: Option<String>,
    },
}

impl From<SshPolicy> for FfiSshPolicy {
    fn from(v: SshPolicy) -> Self {
        match v {
            SshPolicy::None => Self::None,
            SshPolicy::OpenSsh {
                bastion_host,
                bastion_port,
                bastion_user,
                identity_file,
                credential_ref,
            } => Self::OpenSsh {
                bastion_host,
                bastion_port,
                bastion_user,
                identity_file,
                credential_ref,
            },
        }
    }
}

impl From<FfiSshPolicy> for SshPolicy {
    fn from(v: FfiSshPolicy) -> Self {
        match v {
            FfiSshPolicy::None => Self::None,
            FfiSshPolicy::OpenSsh {
                bastion_host,
                bastion_port,
                bastion_user,
                identity_file,
                credential_ref,
            } => Self::OpenSsh {
                bastion_host,
                bastion_port,
                bastion_user,
                identity_file,
                credential_ref,
            },
        }
    }
}

// --- CreateTable (`M4-03`) ---

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDraftCreateColumn {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
    pub is_primary_key: bool,
    pub auto_increment_or_identity: bool,
    pub default_value: FfiColumnDefaultKind,
    pub comment: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiCreateTableDraft {
    pub target: FfiObjectIdentity,
    pub engine_kind: FfiEngineKind,
    pub comment: Option<String>,
    pub engine: Option<String>,
    pub charset: Option<String>,
    pub collation: Option<String>,
    pub columns: Vec<FfiDraftCreateColumn>,
}

impl From<FfiDraftCreateColumn> for DraftCreateColumn {
    fn from(v: FfiDraftCreateColumn) -> Self {
        Self {
            name: v.name,
            data_type: v.data_type,
            nullable: v.nullable,
            is_primary_key: v.is_primary_key,
            auto_increment_or_identity: v.auto_increment_or_identity,
            default_value: v.default_value.into(),
            comment: v.comment,
        }
    }
}

impl From<FfiCreateTableDraft> for CreateTableDraft {
    fn from(v: FfiCreateTableDraft) -> Self {
        Self {
            target: v.target.into(),
            engine_kind: v.engine_kind.into(),
            comment: v.comment,
            engine: v.engine,
            charset: v.charset,
            collation: v.collation,
            columns: v.columns.into_iter().map(Into::into).collect(),
        }
    }
}

// --- CSV Import (`M4-04`) ---

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiImportConflictStrategy {
    InsertOnly,
    InsertIgnore,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiCsvFormatOptions {
    pub delimiter: u8,
    pub has_header: bool,
    pub null_sentinel: Option<String>,
    pub unquoted_empty_is_null: bool,
    pub trim_bom: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiImportColumnMapping {
    pub csv_column_index: u32,
    pub csv_header_name: String,
    pub target_column_name: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiImportSpec {
    pub target: FfiObjectIdentity,
    pub csv_path: String,
    pub format: FfiCsvFormatOptions,
    pub mappings: Vec<FfiImportColumnMapping>,
    pub conflict_strategy: FfiImportConflictStrategy,
    pub batch_size: u32,
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiImportIssueKind {
    ColumnCountMismatch,
    NullInNotNullColumn,
    TypeParseError,
    InvalidUtf8,
    TargetColumnReadOnly,
    MissingRequiredTargetColumn,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiImportPrecheckIssue {
    pub csv_line_number: u64,
    pub column_name: Option<String>,
    pub kind: FfiImportIssueKind,
    pub message: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiImportPrecheckReport {
    pub csv_headers: Vec<String>,
    pub total_data_rows: u64,
    pub valid_rows: u64,
    pub issue_count: u64,
    pub sample_issues: Vec<FfiImportPrecheckIssue>,
    pub preview_rows: Vec<Vec<FfiTypedValue>>,
    pub can_proceed: bool,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiImportOutcome {
    Succeeded {
        task: FfiTaskJobRecord,
        receipt: FfiExecutionReceiptRecord,
        committed_batches: u64,
        committed_rows: u64,
    },
    FailedPartial {
        task: FfiTaskJobRecord,
        receipt: FfiExecutionReceiptRecord,
        committed_batches: u64,
        committed_rows: u64,
        failed_batch_index: u64,
        failed_csv_start_line: u64,
        failed_csv_end_line: u64,
        remaining_unimported_rows: u64,
        resume_from_data_row_index: u64,
        error_message: String,
    },
    Cancelled {
        task: FfiTaskJobRecord,
        receipt: FfiExecutionReceiptRecord,
        committed_batches: u64,
        committed_rows: u64,
        remaining_unimported_rows: u64,
        resume_from_data_row_index: u64,
    },
    PendingVerification {
        task: FfiTaskJobRecord,
        verification: FfiVerificationItem,
        committed_batches: u64,
        committed_rows: u64,
        uncertain_batch_index: u64,
    },
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiRemainingCsvExportOutcome {
    pub output_path: String,
    pub exported_data_rows: u64,
    pub bytes_written: u64,
}

impl From<FfiImportConflictStrategy> for ImportConflictStrategy {
    fn from(v: FfiImportConflictStrategy) -> Self {
        match v {
            FfiImportConflictStrategy::InsertOnly => Self::InsertOnly,
            FfiImportConflictStrategy::InsertIgnore => Self::InsertIgnore,
        }
    }
}

impl From<FfiCsvFormatOptions> for CsvFormatOptions {
    fn from(v: FfiCsvFormatOptions) -> Self {
        Self {
            delimiter: v.delimiter,
            has_header: v.has_header,
            null_sentinel: v.null_sentinel,
            unquoted_empty_is_null: v.unquoted_empty_is_null,
            trim_bom: v.trim_bom,
        }
    }
}

impl From<FfiImportColumnMapping> for ImportColumnMapping {
    fn from(v: FfiImportColumnMapping) -> Self {
        Self {
            csv_column_index: v.csv_column_index as usize,
            csv_header_name: v.csv_header_name,
            target_column_name: v.target_column_name,
        }
    }
}

impl From<FfiImportSpec> for ImportSpec {
    fn from(v: FfiImportSpec) -> Self {
        Self {
            target: v.target.into(),
            csv_path: v.csv_path,
            format: v.format.into(),
            mappings: v.mappings.into_iter().map(Into::into).collect(),
            conflict_strategy: v.conflict_strategy.into(),
            batch_size: v.batch_size as usize,
        }
    }
}

impl From<ImportIssueKind> for FfiImportIssueKind {
    fn from(v: ImportIssueKind) -> Self {
        match v {
            ImportIssueKind::ColumnCountMismatch => Self::ColumnCountMismatch,
            ImportIssueKind::NullInNotNullColumn => Self::NullInNotNullColumn,
            ImportIssueKind::TypeParseError => Self::TypeParseError,
            ImportIssueKind::InvalidUtf8 => Self::InvalidUtf8,
            ImportIssueKind::TargetColumnReadOnly => Self::TargetColumnReadOnly,
            ImportIssueKind::MissingRequiredTargetColumn => Self::MissingRequiredTargetColumn,
        }
    }
}

impl From<ImportPrecheckIssue> for FfiImportPrecheckIssue {
    fn from(v: ImportPrecheckIssue) -> Self {
        Self {
            csv_line_number: v.csv_line_number,
            column_name: v.column_name,
            kind: v.kind.into(),
            message: v.message,
        }
    }
}

impl From<ImportPrecheckReport> for FfiImportPrecheckReport {
    fn from(v: ImportPrecheckReport) -> Self {
        Self {
            csv_headers: v.csv_headers,
            total_data_rows: v.total_data_rows,
            valid_rows: v.valid_rows,
            issue_count: v.issue_count,
            sample_issues: v.sample_issues.into_iter().map(Into::into).collect(),
            preview_rows: v
                .preview_rows
                .into_iter()
                .map(|row| row.into_iter().map(Into::into).collect())
                .collect(),
            can_proceed: v.can_proceed,
        }
    }
}

impl From<ImportOutcome> for FfiImportOutcome {
    fn from(v: ImportOutcome) -> Self {
        match v {
            ImportOutcome::Succeeded {
                task,
                receipt,
                committed_batches,
                committed_rows,
            } => Self::Succeeded {
                task: task.into(),
                receipt: receipt.into(),
                committed_batches,
                committed_rows,
            },
            ImportOutcome::FailedPartial {
                task,
                receipt,
                committed_batches,
                committed_rows,
                failed_batch_index,
                failed_csv_start_line,
                failed_csv_end_line,
                remaining_unimported_rows,
                resume_from_data_row_index,
                error,
            } => Self::FailedPartial {
                task: task.into(),
                receipt: receipt.into(),
                committed_batches,
                committed_rows,
                failed_batch_index,
                failed_csv_start_line,
                failed_csv_end_line,
                remaining_unimported_rows,
                resume_from_data_row_index,
                error_message: error.ui_detail,
            },
            ImportOutcome::Cancelled {
                task,
                receipt,
                committed_batches,
                committed_rows,
                remaining_unimported_rows,
                resume_from_data_row_index,
            } => Self::Cancelled {
                task: task.into(),
                receipt: receipt.into(),
                committed_batches,
                committed_rows,
                remaining_unimported_rows,
                resume_from_data_row_index,
            },
            ImportOutcome::PendingVerification {
                task,
                verification,
                committed_batches,
                committed_rows,
                uncertain_batch_index,
            } => Self::PendingVerification {
                task: task.into(),
                verification: verification.into(),
                committed_batches,
                committed_rows,
                uncertain_batch_index,
            },
        }
    }
}

impl From<RemainingCsvExportOutcome> for FfiRemainingCsvExportOutcome {
    fn from(v: RemainingCsvExportOutcome) -> Self {
        Self {
            output_path: v.output_path,
            exported_data_rows: v.exported_data_rows,
            bytes_written: v.bytes_written,
        }
    }
}

// --- ScriptRun (`M4-05`) ---

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiScriptStatementOutcome {
    pub index: u32,
    pub sql_preview: String,
    pub start_line: u32,
    pub start_col: u32,
    pub duration_ms: u64,
    pub affected_rows: Option<u64>,
    pub result_row_count: Option<u64>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiScriptFailedStatement {
    pub index: u32,
    pub sql_preview: String,
    pub start_line: u32,
    pub start_col: u32,
    pub error: FfiError,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiScriptSkippedStatement {
    pub index: u32,
    pub sql_preview: String,
    pub start_line: u32,
    pub start_col: u32,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiScriptRunReport {
    pub task_id: String,
    pub total_statements: u32,
    pub executed: Vec<FfiScriptStatementOutcome>,
    pub failed: Option<FfiScriptFailedStatement>,
    pub skipped: Vec<FfiScriptSkippedStatement>,
    pub cancelled: bool,
    pub unknown_after_disconnect: bool,
    pub verification_id: Option<String>,
    pub final_transaction_state: FfiTransactionState,
    pub total_duration_ms: u64,
}

impl From<ScriptStatementOutcome> for FfiScriptStatementOutcome {
    fn from(v: ScriptStatementOutcome) -> Self {
        Self {
            index: v.index,
            sql_preview: v.sql_preview,
            start_line: v.start_line,
            start_col: v.start_col,
            duration_ms: v.duration_ms,
            affected_rows: v.affected_rows,
            result_row_count: v.result_row_count,
        }
    }
}

impl From<ScriptFailedStatement> for FfiScriptFailedStatement {
    fn from(v: ScriptFailedStatement) -> Self {
        Self {
            index: v.index,
            sql_preview: v.sql_preview,
            start_line: v.start_line,
            start_col: v.start_col,
            error: v.error.into(),
        }
    }
}

impl From<ScriptSkippedStatement> for FfiScriptSkippedStatement {
    fn from(v: ScriptSkippedStatement) -> Self {
        Self {
            index: v.index,
            sql_preview: v.sql_preview,
            start_line: v.start_line,
            start_col: v.start_col,
        }
    }
}

impl From<ScriptRunReport> for FfiScriptRunReport {
    fn from(v: ScriptRunReport) -> Self {
        Self {
            task_id: v.task_id,
            total_statements: v.total_statements,
            executed: v.executed.into_iter().map(Into::into).collect(),
            failed: v.failed.map(Into::into),
            skipped: v.skipped.into_iter().map(Into::into).collect(),
            cancelled: v.cancelled,
            unknown_after_disconnect: v.unknown_after_disconnect,
            verification_id: v.verification_id,
            final_transaction_state: v.final_transaction_state.into(),
            total_duration_ms: v.total_duration_ms,
        }
    }
}
