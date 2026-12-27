//! Pure, I/O-free domain contracts and SPI traits for TableRay.
//!
//! Boundary: `OPEN` crate. Must never depend on `tokio`, `rustls`, `rusqlite`,
//! database drivers, filesystem I/O, or platform UI frameworks.

pub(crate) mod capability;
pub(crate) mod connection;
pub(crate) mod error;
pub(crate) mod identity;
pub(crate) mod metadata;
pub(crate) mod session;
pub(crate) mod spi;
pub(crate) mod sql_lexer;
pub(crate) mod value;
pub(crate) mod verification;

pub use capability::{CapabilityMatrix, ConnectionTestFailureKind, ConnectionTestResult};
pub use connection::{
    ConnectionProfile, EnvironmentTag, ProfileDraft, SanitizedProfileBundle,
    SanitizedProfileExport, SaveProfileResult, SemanticColorToken, SshPolicy,
};
pub use error::{EngineError, ErrorCategory, ExecutionPhase, KnownEffect};
pub use identity::{
    CapabilityLevel, ConnectionId, Dialect, EphemeralCredential, ObjectIdentity, ObjectType,
    SafetyProfile, SessionGeneration, TlsPolicy,
};
pub use metadata::{
    BrowsePageResult, BrowseSpec, DatabaseEntry, FilterCondition, FilterOperator,
    MultiResultExecutionReport, ObjectSummary, PaginationStability, ResultSetSummary,
    SchemaNamespaceEntry, ServerWarning, SortSpec, TableKeyInfo,
};
pub use session::{DriverDescriptor, RunEvent, RunState, SessionPurpose, TransactionState};
pub use spi::{
    BatchFlow, BatchLimits, BatchSink, BoxFuture, CancelDispatchOutcome,
    DEFAULT_MAX_LARGE_CELL_BYTES, DatabaseDriver, DriverCancelHandle, DriverSession,
    NamedTypedValue, RowIdentity, SessionConnectRequest, StreamFinishSummary,
    validate_sql_identifier,
};
pub use sql_lexer::{
    ExecScope, SqlLocation, SqlStatementSpan, location_at_byte, split_sql_statements,
};
pub use value::{ColumnMeta, DEFAULT_PREVIEW_THRESHOLD_BYTES, TypedBatch, TypedRow, TypedValue};
pub use verification::{
    QueryHistoryEntry, QueryHistoryPage, RecentSqlFileEntry, SavedQueryDraft, SavedQueryEntry,
    VerificationItem, VerificationScope, VerificationSourceKind, VerificationStatus,
    WorkspaceLayoutRecord,
};
