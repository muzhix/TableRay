use serde::{Deserialize, Serialize};

use crate::{
    EngineError, ExecutionReceiptRecord, ObjectIdentity, TaskJobRecord, TypedValue,
    VerificationItem,
};

/// Default rows per independent transaction batch for CSV import (`blueprint.md §8.2`).
pub const DEFAULT_IMPORT_BATCH_ROWS: usize = 500;
/// Maximum per-batch row cap accepted from callers.
pub const MAX_IMPORT_BATCH_ROWS: usize = 2_000;
/// Maximum detailed precheck issues retained in `ImportPrecheckReport`.
pub const MAX_PRECHECK_SAMPLE_ISSUES: usize = 200;
/// Maximum parsed preview rows shown in the import wizard before writing.
pub const MAX_PRECHECK_PREVIEW_ROWS: usize = 20;

/// 1.0 CSV import conflict strategy (`blueprint.md §8.1`: `Upsert` is explicitly excluded in 1.0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImportConflictStrategy {
    /// Standard parameterized `INSERT`; stops immediately on PK/unique conflict.
    InsertOnly,
    /// MySQL: `INSERT IGNORE`; PostgreSQL: `INSERT ... ON CONFLICT DO NOTHING`.
    InsertIgnore,
}

/// CSV parsing options symmetrical with RFC 4180 export (`blueprint.md §8.1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CsvFormatOptions {
    pub delimiter: u8,
    pub has_header: bool,
    /// Explicit string sentinel treated as SQL `NULL` (e.g. `\\N`).
    pub null_sentinel: Option<String>,
    /// When true (default), an unquoted empty field `,` is SQL `NULL` while `""` is empty string.
    pub unquoted_empty_is_null: bool,
    /// Strip leading UTF-8 BOM (`\u{FEFF}`) if present on line 1.
    pub trim_bom: bool,
}

impl Default for CsvFormatOptions {
    fn default() -> Self {
        Self {
            delimiter: b',',
            has_header: true,
            null_sentinel: None,
            unquoted_empty_is_null: true,
            trim_bom: true,
        }
    }
}

/// Explicit mapping from one CSV column ordinal to one target table column.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportColumnMapping {
    pub csv_column_index: usize,
    pub csv_header_name: String,
    pub target_column_name: String,
}

/// Full specification for CSV precheck and batched fail-fast import (`T06` import).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportSpec {
    pub target: ObjectIdentity,
    pub csv_path: String,
    pub format: CsvFormatOptions,
    pub mappings: Vec<ImportColumnMapping>,
    pub conflict_strategy: ImportConflictStrategy,
    pub batch_size: usize,
}

/// Category of a client-side CSV precheck validation issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImportIssueKind {
    ColumnCountMismatch,
    NullInNotNullColumn,
    TypeParseError,
    InvalidUtf8,
    TargetColumnReadOnly,
    MissingRequiredTargetColumn,
}

/// Single localized issue surfaced during full-file CSV precheck.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportPrecheckIssue {
    pub csv_line_number: u64,
    pub column_name: Option<String>,
    pub kind: ImportIssueKind,
    pub message: String,
}

/// Summary produced by Phase-1 client-side full-file CSV precheck (zero DB writes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportPrecheckReport {
    pub csv_headers: Vec<String>,
    pub total_data_rows: u64,
    pub valid_rows: u64,
    pub issue_count: u64,
    pub sample_issues: Vec<ImportPrecheckIssue>,
    /// Up to 20 parsed preview rows aligned with `mappings` so UI can visibly distinguish `NULL` vs `""`.
    pub preview_rows: Vec<Vec<TypedValue>>,
    pub can_proceed: bool,
}

/// Terminal outcome of a batched fail-fast CSV import task (`blueprint.md §8.2`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImportOutcome {
    Succeeded {
        task: TaskJobRecord,
        receipt: ExecutionReceiptRecord,
        committed_batches: u64,
        committed_rows: u64,
    },
    FailedPartial {
        task: TaskJobRecord,
        receipt: ExecutionReceiptRecord,
        committed_batches: u64,
        committed_rows: u64,
        failed_batch_index: u64,
        failed_csv_start_line: u64,
        failed_csv_end_line: u64,
        remaining_unimported_rows: u64,
        resume_from_data_row_index: u64,
        error: EngineError,
    },
    Cancelled {
        task: TaskJobRecord,
        receipt: ExecutionReceiptRecord,
        committed_batches: u64,
        committed_rows: u64,
        remaining_unimported_rows: u64,
        resume_from_data_row_index: u64,
    },
    PendingVerification {
        task: TaskJobRecord,
        verification: VerificationItem,
        committed_batches: u64,
        committed_rows: u64,
        uncertain_batch_index: u64,
    },
}

/// Result of atomically exporting the failed batch and all unread remaining CSV rows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemainingCsvExportOutcome {
    pub output_path: String,
    pub exported_data_rows: u64,
    pub bytes_written: u64,
}
