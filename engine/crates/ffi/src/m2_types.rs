use tableray_domain::{
    BrowsePageResult, BrowseSpec, CapabilityLevel, CapabilityMatrix, ConnectionId,
    ConnectionProfile, ConnectionTestFailureKind, ConnectionTestResult, DatabaseEntry,
    EnvironmentTag, ExecScope, FilterCondition, FilterOperator, MultiResultExecutionReport,
    ObjectIdentity, ObjectSummary, PaginationStability, ProfileDraft, QueryHistoryEntry,
    QueryHistoryPage, RecentSqlFileEntry, ResultSetSummary, SafetyProfile, SaveProfileResult,
    SavedQueryDraft, SavedQueryEntry, SchemaNamespaceEntry, SemanticColorToken, ServerVersion,
    ServerWarning, SortSpec, SupportTier, TableKeyInfo, TransactionState, VerificationItem,
    VerificationScope, VerificationSourceKind, VerificationStatus, WorkspaceLayoutRecord,
};
use tableray_runtime::SessionStatusSnapshot;

use crate::m4_types::FfiSshPolicy;
use crate::{
    FfiColumnMeta, FfiEngineKind, FfiError, FfiNamedTypedValue, FfiObjectIdentity, FfiObjectType,
    FfiSafetyProfile, FfiSessionPurpose, FfiTlsPolicy, FfiTypedRow, FfiTypedValue,
};

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiSemanticColorToken {
    Blue,
    Teal,
    Orange,
    Red,
    Purple,
    Gray,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiEnvironmentTag {
    pub name: String,
    pub symbol_name: String,
    pub color_token: FfiSemanticColorToken,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiConnectionProfile {
    pub connection_id: String,
    pub name: String,
    pub group_name: String,
    pub environment_tag: FfiEnvironmentTag,
    pub safety_profile: FfiSafetyProfile,
    pub engine_kind: FfiEngineKind,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub default_database: Option<String>,
    pub timezone_policy: Option<String>,
    pub tls_policy: FfiTlsPolicy,
    pub ssh_policy: FfiSshPolicy,
    pub credential_ref: Option<String>,
    pub config_revision: u64,
    pub updated_at: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiProfileDraft {
    pub connection_id: Option<String>,
    pub name: String,
    pub group_name: String,
    pub environment_tag: FfiEnvironmentTag,
    pub safety_profile: FfiSafetyProfile,
    pub engine_kind: FfiEngineKind,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub default_database: Option<String>,
    pub timezone_policy: Option<String>,
    pub tls_policy: FfiTlsPolicy,
    pub ssh_policy: FfiSshPolicy,
    pub credential_ref: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSaveProfileResult {
    pub profile: FfiConnectionProfile,
    pub revision_incremented: bool,
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiSupportTier {
    Tier1Verified,
    Tier2CompatibleDegraded,
    Tier3ReadOnlyFallback,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiServerVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub raw: String,
    pub flavor_code: String,
    pub flavor_label: String,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiCapabilityLevel {
    Unavailable { reason: String },
    ReadOnly,
    PlanOnly,
    Executable,
    Verifiable,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiCapabilityMatrix {
    pub engine_kind: FfiEngineKind,
    pub server_version: String,
    pub parsed_version: Option<FfiServerVersion>,
    pub server_flavor_label: String,
    pub support_tier: FfiSupportTier,
    pub degraded_reasons: Vec<String>,
    pub baseline_verified: bool,
    pub account_context: String,
    pub safety_profile: FfiSafetyProfile,
    pub server_read_only_enforced: bool,
    pub browse_data: FfiCapabilityLevel,
    pub execute_query: FfiCapabilityLevel,
    pub row_edit: FfiCapabilityLevel,
    pub single_table_ddl: FfiCapabilityLevel,
    pub cross_env_compare: FfiCapabilityLevel,
    pub export_data: FfiCapabilityLevel,
    pub import_data: FfiCapabilityLevel,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiConnectionTestFailureKind {
    Network,
    TlsVerification,
    SshHostKey,
    Auth,
    Permission,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiConnectionTestResult {
    pub ok: bool,
    pub failure_kind: Option<FfiConnectionTestFailureKind>,
    pub server_version: Option<String>,
    pub baseline_verified: bool,
    pub support_tier: Option<FfiSupportTier>,
    pub server_flavor_label: Option<String>,
    pub degraded_reasons: Vec<String>,
    pub tls_active: bool,
    pub session_tz: Option<String>,
    pub account_context: Option<String>,
    pub summary: String,
    pub next_action: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDatabaseEntry {
    pub name: String,
    pub is_system: bool,
    pub accessible: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSchemaNamespaceEntry {
    pub name: String,
    pub is_system: bool,
    pub is_default: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiObjectSummary {
    pub identity: FfiObjectIdentity,
    pub estimated_rows: Option<u64>,
    pub comment: Option<String>,
    pub is_accessible: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiTableKeyInfo {
    pub primary_key_columns: Vec<String>,
    pub columns: Vec<FfiColumnMeta>,
    pub is_partitioned_parent: bool,
    pub is_foreign_table: bool,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiFilterOperator {
    Eq,
    NotEq,
    Lt,
    Lte,
    Gt,
    Gte,
    Like,
    ILike,
    IsNull,
    IsNotNull,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiFilterCondition {
    pub column_name: String,
    pub operator: FfiFilterOperator,
    pub value: Option<FfiTypedValue>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSortSpec {
    pub column_name: String,
    pub ascending: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiBrowseSpec {
    pub target: FfiObjectIdentity,
    pub filters: Vec<FfiFilterCondition>,
    pub sorts: Vec<FfiSortSpec>,
    pub page_size: u32,
    pub page_offset: u64,
    pub cursor_pk_values: Option<Vec<FfiNamedTypedValue>>,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiPaginationStability {
    StablePrimaryKey { pk_columns: Vec<String> },
    UnstableNoPrimaryKey { notice: String },
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiBrowsePageResult {
    pub columns: Vec<FfiColumnMeta>,
    pub rows: Vec<FfiTypedRow>,
    pub pk_columns: Vec<String>,
    pub stability: FfiPaginationStability,
    pub has_next: bool,
    pub has_prev: bool,
    pub page_offset: u64,
    pub session_tz: String,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiExecScope {
    Selection { start_byte: u64, end_byte: u64 },
    CurrentStatement { cursor_byte: u64 },
    AllStatements,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiTransactionState {
    AutoCommit,
    InTransaction,
    InTransactionAborted,
    Unknown,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiServerWarning {
    pub level: String,
    pub code: Option<u32>,
    pub message: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiResultSetSummary {
    pub result_set_index: u32,
    pub statement_index: u32,
    pub statement_start_line: u32,
    pub statement_start_col: u32,
    pub columns: Vec<FfiColumnMeta>,
    pub rows: Vec<FfiTypedRow>,
    pub rows_affected: Option<u64>,
    pub truncated: bool,
    pub warnings: Vec<FfiServerWarning>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiMultiResultExecutionReport {
    pub result_sets: Vec<FfiResultSetSummary>,
    pub failed_statement_index: Option<u32>,
    pub failed_line: Option<u32>,
    pub failed_column: Option<u32>,
    pub error_message: Option<String>,
    pub error_next_action: Option<String>,
    pub error_sqlstate: Option<String>,
    pub transaction_state: FfiTransactionState,
    pub current_database: Option<String>,
    pub current_search_path: Option<String>,
    pub duration_ms: u64,
    pub disconnected_unknown: bool,
    pub created_verification_id: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSessionStatusSnapshot {
    pub session_id: u64,
    pub session_gen: u64,
    pub engine_kind: FfiEngineKind,
    pub purpose: FfiSessionPurpose,
    pub transaction_state: FfiTransactionState,
    pub current_database: Option<String>,
    pub current_search_path: Option<String>,
    pub session_tz: String,
    pub disconnected_transaction_lost: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiWorkspaceLayoutRecord {
    pub workspace_id: String,
    pub connection_id: String,
    pub open_documents_json: String,
    pub table_view_prefs_json: String,
    pub panel_geometry_json: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiQueryHistoryEntry {
    pub history_id: String,
    pub connection_id: String,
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

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiQueryHistoryPage {
    pub entries: Vec<FfiQueryHistoryEntry>,
    pub total_count: u64,
    pub has_more: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSavedQueryEntry {
    pub saved_query_id: String,
    pub connection_id: Option<String>,
    pub engine_kind: Option<FfiEngineKind>,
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

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSavedQueryDraft {
    pub saved_query_id: Option<String>,
    pub connection_id: Option<String>,
    pub engine_kind: Option<FfiEngineKind>,
    pub title: String,
    pub database_name: Option<String>,
    pub schema_name: Option<String>,
    pub sql_text: String,
    pub folder_name: String,
    pub is_pinned: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiRecentSqlFileEntry {
    pub recent_file_id: String,
    pub connection_id: String,
    pub file_path: String,
    pub display_name: String,
    pub last_opened_at: String,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiVerificationSourceKind {
    TaskJob,
    QueryRun,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiVerificationScope {
    Object {
        target: FfiObjectIdentity,
    },
    Database {
        connection_id: String,
        database: String,
    },
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiVerificationStatus {
    Open,
    VerifiedByReadback,
    ManuallyCleared,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiVerificationItem {
    pub verification_id: String,
    pub source_kind: FfiVerificationSourceKind,
    pub source_ref_id: String,
    pub scope: FfiVerificationScope,
    pub expected_summary_json: String,
    pub status: FfiVerificationStatus,
    pub resolution_note: Option<String>,
    pub created_at: String,
    pub resolved_at: Option<String>,
}

// --- Conversions ---

impl From<SemanticColorToken> for FfiSemanticColorToken {
    fn from(v: SemanticColorToken) -> Self {
        match v {
            SemanticColorToken::Blue => Self::Blue,
            SemanticColorToken::Teal => Self::Teal,
            SemanticColorToken::Orange => Self::Orange,
            SemanticColorToken::Red => Self::Red,
            SemanticColorToken::Purple => Self::Purple,
            SemanticColorToken::Gray => Self::Gray,
        }
    }
}

impl From<FfiSemanticColorToken> for SemanticColorToken {
    fn from(v: FfiSemanticColorToken) -> Self {
        match v {
            FfiSemanticColorToken::Blue => Self::Blue,
            FfiSemanticColorToken::Teal => Self::Teal,
            FfiSemanticColorToken::Orange => Self::Orange,
            FfiSemanticColorToken::Red => Self::Red,
            FfiSemanticColorToken::Purple => Self::Purple,
            FfiSemanticColorToken::Gray => Self::Gray,
        }
    }
}

impl From<EnvironmentTag> for FfiEnvironmentTag {
    fn from(v: EnvironmentTag) -> Self {
        Self {
            name: v.name,
            symbol_name: v.symbol_name,
            color_token: v.color_token.into(),
        }
    }
}

impl From<FfiEnvironmentTag> for EnvironmentTag {
    fn from(v: FfiEnvironmentTag) -> Self {
        Self {
            name: v.name,
            symbol_name: v.symbol_name,
            color_token: v.color_token.into(),
        }
    }
}

impl From<SafetyProfile> for FfiSafetyProfile {
    fn from(v: SafetyProfile) -> Self {
        match v {
            SafetyProfile::Standard => Self::Standard,
            SafetyProfile::Protected => Self::Protected,
            SafetyProfile::ReadOnlyGuard => Self::ReadOnlyGuard,
        }
    }
}

impl From<tableray_domain::TlsPolicy> for FfiTlsPolicy {
    fn from(v: tableray_domain::TlsPolicy) -> Self {
        match v {
            tableray_domain::TlsPolicy::VerifyFull { custom_ca_pem } => {
                Self::VerifyFull { custom_ca_pem }
            }
            tableray_domain::TlsPolicy::VerifyCa { custom_ca_pem } => {
                Self::VerifyCa { custom_ca_pem }
            }
            tableray_domain::TlsPolicy::RequiredNoVerify => Self::RequiredNoVerify,
            tableray_domain::TlsPolicy::Disabled => Self::Disabled,
        }
    }
}

impl From<tableray_domain::ObjectType> for FfiObjectType {
    fn from(v: tableray_domain::ObjectType) -> Self {
        match v {
            tableray_domain::ObjectType::Table => Self::Table,
            tableray_domain::ObjectType::View => Self::View,
            tableray_domain::ObjectType::Index => Self::Index,
            tableray_domain::ObjectType::Routine => Self::Routine,
            tableray_domain::ObjectType::Schema => Self::Schema,
        }
    }
}

impl From<ObjectIdentity> for FfiObjectIdentity {
    fn from(v: ObjectIdentity) -> Self {
        Self {
            connection_id: v.connection_id.0,
            config_revision: v.config_revision,
            account_context: v.account_context,
            database: v.database,
            schema: v.schema,
            object_type: v.object_type.into(),
            object_name: v.object_name,
        }
    }
}

impl From<ConnectionProfile> for FfiConnectionProfile {
    fn from(v: ConnectionProfile) -> Self {
        let (host, port, username, tls_policy, ssh_policy, credential_ref) = match v.endpoint {
            tableray_domain::ConnectionEndpoint::Tcp {
                host,
                port,
                username,
                tls_policy,
                ssh_policy,
                credential_ref,
            } => (host, port, username, tls_policy, ssh_policy, credential_ref),
            tableray_domain::ConnectionEndpoint::LocalFile { file_path, .. } => (
                file_path,
                0,
                String::new(),
                tableray_domain::TlsPolicy::Disabled,
                tableray_domain::SshPolicy::None,
                None,
            ),
            tableray_domain::ConnectionEndpoint::CloudHttp {
                endpoint_url,
                username,
                tls_policy,
                credential_ref,
                ..
            } => (
                endpoint_url,
                443,
                username.unwrap_or_default(),
                tls_policy,
                tableray_domain::SshPolicy::None,
                credential_ref,
            ),
        };
        Self {
            connection_id: v.connection_id.0,
            name: v.name,
            group_name: v.group_name,
            environment_tag: v.environment_tag.into(),
            safety_profile: v.safety_profile.into(),
            engine_kind: v.engine_kind.into(),
            host,
            port,
            username,
            default_database: v.default_database,
            timezone_policy: v.timezone_policy,
            tls_policy: tls_policy.into(),
            ssh_policy: ssh_policy.into(),
            credential_ref,
            config_revision: v.config_revision,
            updated_at: v.updated_at,
        }
    }
}

impl From<FfiProfileDraft> for ProfileDraft {
    fn from(v: FfiProfileDraft) -> Self {
        Self {
            connection_id: v.connection_id.map(ConnectionId),
            name: v.name,
            group_name: v.group_name,
            environment_tag: v.environment_tag.into(),
            safety_profile: v.safety_profile.into(),
            engine_kind: v.engine_kind.into(),
            endpoint: tableray_domain::ConnectionEndpoint::Tcp {
                host: v.host,
                port: v.port,
                username: v.username,
                tls_policy: v.tls_policy.into(),
                ssh_policy: v.ssh_policy.into(),
                credential_ref: v.credential_ref,
            },
            default_database: v.default_database,
            timezone_policy: v.timezone_policy,
        }
    }
}

impl From<SaveProfileResult> for FfiSaveProfileResult {
    fn from(v: SaveProfileResult) -> Self {
        Self {
            profile: v.profile.into(),
            revision_incremented: v.revision_incremented,
        }
    }
}

impl From<SupportTier> for FfiSupportTier {
    fn from(v: SupportTier) -> Self {
        match v {
            SupportTier::Tier1Verified => Self::Tier1Verified,
            SupportTier::Tier2CompatibleDegraded => Self::Tier2CompatibleDegraded,
            SupportTier::Tier3ReadOnlyFallback => Self::Tier3ReadOnlyFallback,
        }
    }
}

impl From<ServerVersion> for FfiServerVersion {
    fn from(v: ServerVersion) -> Self {
        Self {
            major: v.major,
            minor: v.minor,
            patch: v.patch,
            raw: v.raw,
            flavor_code: v.flavor.code(),
            flavor_label: v.flavor.display_label(),
        }
    }
}

impl From<CapabilityLevel> for FfiCapabilityLevel {
    fn from(v: CapabilityLevel) -> Self {
        match v {
            CapabilityLevel::Unavailable { reason } => Self::Unavailable { reason },
            CapabilityLevel::ReadOnly => Self::ReadOnly,
            CapabilityLevel::PlanOnly => Self::PlanOnly,
            CapabilityLevel::Executable => Self::Executable,
            CapabilityLevel::Verifiable => Self::Verifiable,
        }
    }
}

impl From<CapabilityMatrix> for FfiCapabilityMatrix {
    fn from(v: CapabilityMatrix) -> Self {
        Self {
            engine_kind: v.engine_kind.into(),
            server_version: v.server_version,
            parsed_version: v.parsed_version.map(Into::into),
            server_flavor_label: v.server_flavor.display_label(),
            support_tier: v.support_tier.into(),
            degraded_reasons: v.degraded_reasons,
            baseline_verified: v.baseline_verified,
            account_context: v.account_context,
            safety_profile: v.safety_profile.into(),
            server_read_only_enforced: v.server_read_only_enforced,
            browse_data: v.browse_data.into(),
            execute_query: v.execute_query.into(),
            row_edit: v.row_edit.into(),
            single_table_ddl: v.single_table_ddl.into(),
            cross_env_compare: v.cross_env_compare.into(),
            export_data: v.export_data.into(),
            import_data: v.import_data.into(),
        }
    }
}

impl From<ConnectionTestFailureKind> for FfiConnectionTestFailureKind {
    fn from(v: ConnectionTestFailureKind) -> Self {
        match v {
            ConnectionTestFailureKind::Network => Self::Network,
            ConnectionTestFailureKind::TlsVerification => Self::TlsVerification,
            ConnectionTestFailureKind::SshHostKey => Self::SshHostKey,
            ConnectionTestFailureKind::Auth => Self::Auth,
            ConnectionTestFailureKind::Permission => Self::Permission,
        }
    }
}

impl From<ConnectionTestResult> for FfiConnectionTestResult {
    fn from(v: ConnectionTestResult) -> Self {
        Self {
            ok: v.ok,
            failure_kind: v.failure_kind.map(Into::into),
            server_version: v.server_version,
            baseline_verified: v.baseline_verified,
            support_tier: v.support_tier.map(Into::into),
            server_flavor_label: v.server_flavor.map(|f| f.display_label()),
            degraded_reasons: v.degraded_reasons,
            tls_active: v.tls_active,
            session_tz: v.session_tz,
            account_context: v.account_context,
            summary: v.summary,
            next_action: v.next_action,
        }
    }
}

impl From<DatabaseEntry> for FfiDatabaseEntry {
    fn from(v: DatabaseEntry) -> Self {
        Self {
            name: v.name,
            is_system: v.is_system,
            accessible: v.accessible,
        }
    }
}

impl From<SchemaNamespaceEntry> for FfiSchemaNamespaceEntry {
    fn from(v: SchemaNamespaceEntry) -> Self {
        Self {
            name: v.name,
            is_system: v.is_system,
            is_default: v.is_default,
        }
    }
}

impl From<ObjectSummary> for FfiObjectSummary {
    fn from(v: ObjectSummary) -> Self {
        Self {
            identity: v.identity.into(),
            estimated_rows: v.estimated_rows,
            comment: v.comment,
            is_accessible: v.is_accessible,
        }
    }
}

impl From<TableKeyInfo> for FfiTableKeyInfo {
    fn from(v: TableKeyInfo) -> Self {
        Self {
            primary_key_columns: v.primary_key_columns,
            columns: v.columns.into_iter().map(Into::into).collect(),
            is_partitioned_parent: v.is_partitioned_parent,
            is_foreign_table: v.is_foreign_table,
        }
    }
}

impl From<FfiFilterOperator> for FilterOperator {
    fn from(v: FfiFilterOperator) -> Self {
        match v {
            FfiFilterOperator::Eq => Self::Eq,
            FfiFilterOperator::NotEq => Self::NotEq,
            FfiFilterOperator::Lt => Self::Lt,
            FfiFilterOperator::Lte => Self::Lte,
            FfiFilterOperator::Gt => Self::Gt,
            FfiFilterOperator::Gte => Self::Gte,
            FfiFilterOperator::Like => Self::Like,
            FfiFilterOperator::ILike => Self::ILike,
            FfiFilterOperator::IsNull => Self::IsNull,
            FfiFilterOperator::IsNotNull => Self::IsNotNull,
        }
    }
}

impl From<FfiFilterCondition> for FilterCondition {
    fn from(v: FfiFilterCondition) -> Self {
        Self {
            column_name: v.column_name,
            operator: v.operator.into(),
            value: v.value.map(Into::into),
        }
    }
}

impl From<FfiSortSpec> for SortSpec {
    fn from(v: FfiSortSpec) -> Self {
        Self {
            column_name: v.column_name,
            ascending: v.ascending,
        }
    }
}

impl From<FfiBrowseSpec> for BrowseSpec {
    fn from(v: FfiBrowseSpec) -> Self {
        Self {
            target: v.target.into(),
            filters: v.filters.into_iter().map(Into::into).collect(),
            sorts: v.sorts.into_iter().map(Into::into).collect(),
            page_size: v.page_size,
            page_offset: v.page_offset,
            cursor_pk_values: v
                .cursor_pk_values
                .map(|list| list.into_iter().map(Into::into).collect()),
        }
    }
}

impl From<PaginationStability> for FfiPaginationStability {
    fn from(v: PaginationStability) -> Self {
        match v {
            PaginationStability::StablePrimaryKey { pk_columns } => {
                Self::StablePrimaryKey { pk_columns }
            }
            PaginationStability::UnstableNoPrimaryKey { notice } => {
                Self::UnstableNoPrimaryKey { notice }
            }
        }
    }
}

impl From<BrowsePageResult> for FfiBrowsePageResult {
    fn from(v: BrowsePageResult) -> Self {
        Self {
            columns: v.columns.into_iter().map(Into::into).collect(),
            rows: v.rows.into_iter().map(Into::into).collect(),
            pk_columns: v.pk_columns,
            stability: v.stability.into(),
            has_next: v.has_next,
            has_prev: v.has_prev,
            page_offset: v.page_offset,
            session_tz: v.session_tz,
        }
    }
}

impl From<FfiExecScope> for ExecScope {
    fn from(v: FfiExecScope) -> Self {
        match v {
            FfiExecScope::Selection {
                start_byte,
                end_byte,
            } => Self::Selection {
                start_byte: start_byte as usize,
                end_byte: end_byte as usize,
            },
            FfiExecScope::CurrentStatement { cursor_byte } => Self::CurrentStatement {
                cursor_byte: cursor_byte as usize,
            },
            FfiExecScope::AllStatements => Self::AllStatements,
        }
    }
}

impl From<TransactionState> for FfiTransactionState {
    fn from(v: TransactionState) -> Self {
        match v {
            TransactionState::AutoCommit => Self::AutoCommit,
            TransactionState::InTransaction => Self::InTransaction,
            TransactionState::InTransactionAborted => Self::InTransactionAborted,
            TransactionState::Unknown => Self::Unknown,
        }
    }
}

impl From<ServerWarning> for FfiServerWarning {
    fn from(v: ServerWarning) -> Self {
        Self {
            level: v.level,
            code: v.code,
            message: v.message,
        }
    }
}

impl From<ResultSetSummary> for FfiResultSetSummary {
    fn from(v: ResultSetSummary) -> Self {
        Self {
            result_set_index: v.result_set_index,
            statement_index: v.statement_index,
            statement_start_line: v.statement_start_line,
            statement_start_col: v.statement_start_col,
            columns: v.columns.into_iter().map(Into::into).collect(),
            rows: v.rows.into_iter().map(Into::into).collect(),
            rows_affected: v.rows_affected,
            truncated: v.truncated,
            warnings: v.warnings.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<MultiResultExecutionReport> for FfiMultiResultExecutionReport {
    fn from(v: MultiResultExecutionReport) -> Self {
        let (error_message, error_next_action, error_sqlstate) = match v.error {
            Some(err) => (Some(err.ui_detail), Some(err.next_action), err.sqlstate),
            None => (None, None, None),
        };
        Self {
            result_sets: v.result_sets.into_iter().map(Into::into).collect(),
            failed_statement_index: v.failed_statement_index,
            failed_line: v.failed_line,
            failed_column: v.failed_column,
            error_message,
            error_next_action,
            error_sqlstate,
            transaction_state: v.transaction_state.into(),
            current_database: v.current_database,
            current_search_path: v.current_search_path,
            duration_ms: v.duration_ms,
            disconnected_unknown: v.disconnected_unknown,
            created_verification_id: v.created_verification_id,
        }
    }
}

impl From<SessionStatusSnapshot> for FfiSessionStatusSnapshot {
    fn from(v: SessionStatusSnapshot) -> Self {
        Self {
            session_id: v.session_id,
            session_gen: v.session_gen.0,
            engine_kind: v.engine_kind.into(),
            purpose: v.purpose.into(),
            transaction_state: v.transaction_state.into(),
            current_database: v.current_database,
            current_search_path: v.current_search_path,
            session_tz: v.session_tz,
            disconnected_transaction_lost: v.disconnected_transaction_lost,
        }
    }
}

impl From<WorkspaceLayoutRecord> for FfiWorkspaceLayoutRecord {
    fn from(v: WorkspaceLayoutRecord) -> Self {
        Self {
            workspace_id: v.workspace_id,
            connection_id: v.connection_id.0,
            open_documents_json: v.open_documents_json,
            table_view_prefs_json: v.table_view_prefs_json,
            panel_geometry_json: v.panel_geometry_json,
            updated_at: v.updated_at,
        }
    }
}

impl From<QueryHistoryEntry> for FfiQueryHistoryEntry {
    fn from(v: QueryHistoryEntry) -> Self {
        Self {
            history_id: v.history_id,
            connection_id: v.connection_id.0,
            database_name: v.database_name,
            schema_name: v.schema_name,
            sql_text: v.sql_text,
            execution_status: v.execution_status,
            duration_ms: v.duration_ms,
            row_count: v.row_count,
            error_summary: v.error_summary,
            verification_id: v.verification_id,
            executed_at: v.executed_at,
        }
    }
}

impl From<QueryHistoryPage> for FfiQueryHistoryPage {
    fn from(v: QueryHistoryPage) -> Self {
        Self {
            entries: v.entries.into_iter().map(Into::into).collect(),
            total_count: v.total_count,
            has_more: v.has_more,
        }
    }
}

impl From<SavedQueryEntry> for FfiSavedQueryEntry {
    fn from(v: SavedQueryEntry) -> Self {
        Self {
            saved_query_id: v.saved_query_id,
            connection_id: v.connection_id.map(|c| c.0),
            engine_kind: v.engine_kind.map(Into::into),
            title: v.title,
            database_name: v.database_name,
            schema_name: v.schema_name,
            sql_text: v.sql_text,
            folder_name: v.folder_name,
            is_pinned: v.is_pinned,
            created_at: v.created_at,
            updated_at: v.updated_at,
            last_opened_at: v.last_opened_at,
        }
    }
}

impl From<FfiSavedQueryDraft> for SavedQueryDraft {
    fn from(v: FfiSavedQueryDraft) -> Self {
        Self {
            saved_query_id: v.saved_query_id,
            connection_id: v.connection_id.map(ConnectionId),
            engine_kind: v.engine_kind.map(Into::into),
            title: v.title,
            database_name: v.database_name,
            schema_name: v.schema_name,
            sql_text: v.sql_text,
            folder_name: v.folder_name,
            is_pinned: v.is_pinned,
        }
    }
}

impl From<RecentSqlFileEntry> for FfiRecentSqlFileEntry {
    fn from(v: RecentSqlFileEntry) -> Self {
        Self {
            recent_file_id: v.recent_file_id,
            connection_id: v.connection_id.0,
            file_path: v.file_path,
            display_name: v.display_name,
            last_opened_at: v.last_opened_at,
        }
    }
}

impl From<VerificationSourceKind> for FfiVerificationSourceKind {
    fn from(v: VerificationSourceKind) -> Self {
        match v {
            VerificationSourceKind::TaskJob => Self::TaskJob,
            VerificationSourceKind::QueryRun => Self::QueryRun,
        }
    }
}

impl From<VerificationScope> for FfiVerificationScope {
    fn from(v: VerificationScope) -> Self {
        match v {
            VerificationScope::Object { target } => Self::Object {
                target: target.into(),
            },
            VerificationScope::Database {
                connection_id,
                database,
            } => Self::Database {
                connection_id: connection_id.0,
                database,
            },
        }
    }
}

impl From<VerificationStatus> for FfiVerificationStatus {
    fn from(v: VerificationStatus) -> Self {
        match v {
            VerificationStatus::Open => Self::Open,
            VerificationStatus::VerifiedByReadback => Self::VerifiedByReadback,
            VerificationStatus::ManuallyCleared => Self::ManuallyCleared,
        }
    }
}

impl From<VerificationItem> for FfiVerificationItem {
    fn from(v: VerificationItem) -> Self {
        Self {
            verification_id: v.verification_id,
            source_kind: v.source_kind.into(),
            source_ref_id: v.source_ref_id,
            scope: v.scope.into(),
            expected_summary_json: v.expected_summary_json,
            status: v.status.into(),
            resolution_note: v.resolution_note,
            created_at: v.created_at,
            resolved_at: v.resolved_at,
        }
    }
}

#[allow(dead_code)]
fn _assert_ffi_error(_e: FfiError) {}
