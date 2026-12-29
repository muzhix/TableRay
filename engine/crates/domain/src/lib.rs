//! Pure, I/O-free domain contracts and SPI traits for TableRay.
//!
//! Boundary: `OPEN` crate. Must never depend on `tokio`, `rustls`, `rusqlite`,
//! database drivers, filesystem I/O, or platform UI frameworks.

pub(crate) mod capability;
pub(crate) mod connection;
pub(crate) mod edit;
pub(crate) mod error;
pub(crate) mod export;
pub(crate) mod identity;
pub(crate) mod import;
pub(crate) mod metadata;
pub(crate) mod schema;
pub(crate) mod session;
pub(crate) mod spi;
pub(crate) mod sql_lexer;
pub(crate) mod task;
pub(crate) mod value;
pub(crate) mod verification;

pub use capability::{CapabilityMatrix, ConnectionTestFailureKind, ConnectionTestResult};
pub use connection::{
    ConnectionProfile, EnvironmentTag, ProfileDraft, SanitizedProfileBundle,
    SanitizedProfileExport, SaveProfileResult, SemanticColorToken, SshPolicy,
};
pub use edit::{
    ColumnEditInfo, ColumnEditMode, ConflictKind, ConflictRecord, EditDraftSubmission,
    MAX_ROWS_PER_COMMIT_BATCH, RowApplyOutcome, RowChangeKind, RowChangePlan, RowDeleteDraft,
    RowInsertDraft, RowPlanStep, RowUpdateDraft, TableEditCapability, WriteApproval,
    compare_row_identity, compare_typed_value_for_sort, compute_table_schema_digest,
};
pub use error::{EngineError, ErrorCategory, ExecutionPhase, KnownEffect};
pub use export::{
    CsvExportMode, CsvNullSentinel, ExportFormat, ExportOutcome, ExportPreviewSample, ExportScope,
    ExportSpec, JsonExportStyle, UnloadedCellLocator,
};
pub use identity::{
    CapabilityLevel, ConnectionId, Dialect, EphemeralCredential, ObjectIdentity, ObjectType,
    SafetyProfile, SessionGeneration, TlsPolicy,
};
pub use import::{
    CsvFormatOptions, DEFAULT_IMPORT_BATCH_ROWS, ImportColumnMapping, ImportConflictStrategy,
    ImportIssueKind, ImportOutcome, ImportPrecheckIssue, ImportPrecheckReport, ImportSpec,
    MAX_IMPORT_BATCH_ROWS, MAX_PRECHECK_PREVIEW_ROWS, MAX_PRECHECK_SAMPLE_ISSUES,
    RemainingCsvExportOutcome,
};
pub use metadata::{
    BrowsePageResult, BrowseSpec, DatabaseEntry, FilterCondition, FilterOperator,
    MultiResultExecutionReport, ObjectSummary, PaginationStability, ResultSetSummary,
    SchemaNamespaceEntry, ServerWarning, SortSpec, TableKeyInfo,
};
pub use schema::{
    CREATE_TABLE_BASE_DIGEST, CheckConstraintSpec, ColumnDefaultKind, ColumnPosition,
    ColumnSchemaSpec, CreateTableDraft, DdlApplyOutcome, DdlExecutionEligibility, DdlPlanStep,
    DdlStepTargetKind, DialectColumnMeta, DialectIndexMeta, DialectTableMeta, DraftAddColumn,
    DraftAddIndex, DraftAlterColumn, DraftAlterTable, DraftCreateColumn, DraftIndexKeyPart,
    ForeignKeySpec, IndexKeyPart, IndexKind, IndexSchemaSpec, IndexSortDirection, SchemaRiskLevel,
    SingleTableDdlPlan, TableSchemaDraft, TableSchemaSnapshot, TriggerSummary, UncoveredSchemaItem,
    compute_schema_snapshot_digest,
};
pub use session::{
    DriverDescriptor, RunEvent, RunState, ScriptFailedStatement, ScriptRunReport,
    ScriptSkippedStatement, ScriptStatementOutcome, SessionPurpose, TransactionState,
};
pub use spi::{
    BatchFlow, BatchLimits, BatchSink, BoxFuture, CancelDispatchOutcome,
    DEFAULT_MAX_LARGE_CELL_BYTES, DatabaseDriver, DriverCancelHandle, DriverSession,
    NamedTypedValue, RowIdentity, SessionConnectRequest, SshTunnelSpec, StreamFinishSummary,
    TunnelEndpoint, TunnelProvider, validate_sql_identifier,
};
pub use sql_lexer::{
    ExecScope, SqlLocation, SqlStatementSpan, location_at_byte, split_sql_statements,
};
pub use task::{
    AttentionSummary, ExecutionReceiptRecord, TaskJobRecord, TaskKind, TaskProgress, TaskStatus,
    VerificationExpectedRow, VerificationExpectedRowOp, VerificationExpectedSummary,
    VerificationProbeResult, VerificationProbeVerdict, VerificationRowProbeDetail,
    VerificationRowProbeStatus,
};
pub use value::{ColumnMeta, DEFAULT_PREVIEW_THRESHOLD_BYTES, TypedBatch, TypedRow, TypedValue};
pub use verification::{
    QueryHistoryEntry, QueryHistoryPage, RecentSqlFileEntry, SavedQueryDraft, SavedQueryEntry,
    VerificationItem, VerificationScope, VerificationSourceKind, VerificationStatus,
    WorkspaceLayoutRecord,
};
