//! Pure, I/O-free domain contracts and SPI traits for TableRay.
//!
//! Boundary: `OPEN` crate. Must never depend on `tokio`, `rustls`, `rusqlite`,
//! database drivers, filesystem I/O, or platform UI frameworks.

pub(crate) mod capability;
pub(crate) mod compare;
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
pub(crate) mod uri;
pub(crate) mod value;
pub(crate) mod verification;
pub(crate) mod version;

pub use capability::{
    CapabilityMatrix, ConnectionTestFailureKind, ConnectionTestResult, EngineFeatureFlags,
    SupportTier,
};
pub use compare::{
    CompareEndpointDisplay, CompareEndpointIdentity, CompareSide, DATABASE_SCHEMA_SNAPSHOT_V1,
    DatabaseSchemaSnapshot, DialectNormalizer, DialectSqlEmitter, DiffCategory, DiffObjectKind,
    DiffSignificance, EmittedMigrationSql, MigrationAllowedAction, MigrationBundleMode,
    MigrationBundleReceipt, MigrationPlan, MigrationPlanRequest, MigrationRenderOptions,
    MigrationStep, MigrationStepPhase, NormalizedColumnMeta, NormalizedColumnSpec,
    NormalizedDefaultKind, NormalizedIndexKeyPart, NormalizedIndexMeta, NormalizedIndexSpec,
    NormalizedTableMeta, NormalizedTableSpec, NormalizedTypeFamily, PlanBindingMode, PrecheckItem,
    PrecheckSeverity, RenameCandidate, RenameDecision, SchemaCompareOptions, SchemaDiff,
    SchemaDiffAction, SchemaDiffItem, SchemaPermissionGap, SnapshotScopeKind, UncoveredDiffEntry,
    compare_endpoints_forbid_local_persistence, compute_database_schema_digest,
    format_column_default_clause, is_numeric_or_bool_type, is_safely_single_quoted, new_plan_id,
    new_snapshot_id, parse_dialect_major_minor, quote_mysql_ident, quote_pg_ident,
    quote_sql_string, validate_compare_compatibility, validate_dialect_token,
};
pub use connection::{
    ConnectionEndpoint, ConnectionProfile, DEFAULT_LOCAL_FILE_BUSY_TIMEOUT_MS, EnvironmentTag,
    ProfileDraft, SanitizedProfileBundle, SanitizedProfileExport, SaveProfileResult,
    SemanticColorToken, SshPolicy,
};
pub use edit::{
    ColumnEditInfo, ColumnEditMode, ConflictKind, ConflictRecord, EditDraftSubmission,
    MAX_ROWS_PER_COMMIT_BATCH, RowApplyOutcome, RowChangeKind, RowChangePlan, RowDeleteDraft,
    RowInsertDraft, RowPlanStep, RowUpdateDraft, TableEditCapability, WriteApproval,
    compare_row_identity, compare_typed_value_for_sort, compute_table_schema_digest,
};
pub use error::{EngineError, ErrorCategory, ExecutionPhase, KnownEffect};
pub use export::{
    BinaryEncoding, CopyAsFormat, CopyAsRequest, CsvExportMode, CsvNullSentinel, ExportFormat,
    ExportOutcome, ExportPreviewSample, ExportScope, ExportSpec, JsonExportStyle, LineEnding,
    SqlDumpContent, SqlDumpHeaderContext, SqlExportOptions, SqlInsertStyle, TableExportItem,
    TextFileEncoding, UnloadedCellLocator,
};
pub use identity::{
    CapabilityLevel, ConnectionId, EndpointKind, EngineCategory, EngineKind, EphemeralCredential,
    ObjectIdentity, ObjectType, SafetyProfile, ServerFlavor, SessionGeneration, TlsPolicy,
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
    DriverDescriptor, EngineCatalogEntry, RunEvent, RunState, ScriptFailedStatement,
    ScriptRunReport, ScriptSkippedStatement, ScriptStatementOutcome, SessionPurpose,
    TransactionState, build_engine_catalog,
};
pub use spi::{
    BatchFlow, BatchLimits, BatchSink, BoxFuture, CancelDispatchOutcome, CompiledDdlSteps,
    DEFAULT_MAX_LARGE_CELL_BYTES, DatabaseDriver, DialectDdlPlanner, DialectSqlDumpEmitter,
    DialectSyntax, DriverCancelHandle, DriverSession, EngineRegistration, NamedTypedValue,
    RowIdentity, SessionConnectRequest, SshTunnelSpec, StreamFinishSummary, TunnelEndpoint,
    TunnelProvider, validate_sql_identifier,
};
pub use sql_lexer::{
    ExecScope, SqlLexerProfile, SqlLocation, SqlStatementSpan, location_at_byte,
    split_sql_statements, split_sql_statements_with_profile,
};
pub use task::{
    AttentionSummary, ExecutionReceiptRecord, TaskJobRecord, TaskKind, TaskProgress, TaskStatus,
    VerificationExpectedRow, VerificationExpectedRowOp, VerificationExpectedSummary,
    VerificationProbeResult, VerificationProbeVerdict, VerificationRowProbeDetail,
    VerificationRowProbeStatus,
};
pub use uri::{ParsedConnectionUri, parse_connection_uri};
pub use value::{ColumnMeta, DEFAULT_PREVIEW_THRESHOLD_BYTES, TypedBatch, TypedRow, TypedValue};
pub use verification::{
    QueryHistoryEntry, QueryHistoryPage, RecentSqlFileEntry, SavedQueryDraft, SavedQueryEntry,
    VerificationItem, VerificationScope, VerificationSourceKind, VerificationStatus,
    WorkspaceLayoutRecord,
};
pub use version::{
    ServerVersion, decode_pg_version_num, parse_mysql_server_version,
    parse_postgres_server_version, parse_server_version, probe_support_tier_and_features,
};
