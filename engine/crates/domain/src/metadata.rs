use serde::{Deserialize, Serialize};

use crate::{ColumnMeta, NamedTypedValue, ObjectIdentity, TypedRow, TypedValue};

/// Database / catalog entry returned by lazy `list_databases`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseEntry {
    pub name: String,
    pub is_system: bool,
    pub accessible: bool,
}

/// PostgreSQL schema namespace entry returned by lazy `list_schemas` (empty for MySQL).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaNamespaceEntry {
    pub name: String,
    pub is_system: bool,
    pub is_default: bool,
}

/// Table/view summary for lazy object browser trees (`NSOutlineView`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectSummary {
    pub identity: ObjectIdentity,
    pub estimated_rows: Option<u64>,
    pub comment: Option<String>,
    pub is_accessible: bool,
}

/// Primary-key and structural metadata for stable-key pagination & read-only boundary checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableKeyInfo {
    pub primary_key_columns: Vec<String>,
    pub columns: Vec<ColumnMeta>,
    pub is_partitioned_parent: bool,
    pub is_foreign_table: bool,
}

/// Parameterized filter operator supported in `BrowseSpec` (blueprint §6.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterOperator {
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

/// Single parameterized column filter predicate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterCondition {
    pub column_name: String,
    pub operator: FilterOperator,
    pub value: Option<TypedValue>,
}

/// Multi-column sort specification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortSpec {
    pub column_name: String,
    pub ascending: bool,
}

/// Table browsing request with parameterized filters, multi-column sort, and pagination cursor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowseSpec {
    pub target: ObjectIdentity,
    pub filters: Vec<FilterCondition>,
    pub sorts: Vec<SortSpec>,
    pub page_size: u32,
    pub page_offset: u64,
    pub cursor_pk_values: Option<Vec<NamedTypedValue>>,
}

/// Explicit indicator of pagination consistency (`blueprint.md §6.1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PaginationStability {
    StablePrimaryKey { pk_columns: Vec<String> },
    UnstableNoPrimaryKey { notice: String },
}

/// Result of a single paginated table browse query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowsePageResult {
    pub columns: Vec<ColumnMeta>,
    pub rows: Vec<TypedRow>,
    pub pk_columns: Vec<String>,
    pub stability: PaginationStability,
    pub has_next: bool,
    pub has_prev: bool,
    pub page_offset: u64,
    pub session_tz: String,
}

/// Server warning / notice emitted alongside a query result set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerWarning {
    pub level: String,
    pub code: Option<u32>,
    pub message: String,
}

/// Metadata for a single result set inside a multi-resultset SQL execution (`T03`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResultSetSummary {
    pub result_set_index: u32,
    pub statement_index: u32,
    pub statement_start_line: u32,
    pub statement_start_col: u32,
    pub columns: Vec<ColumnMeta>,
    pub rows: Vec<TypedRow>,
    pub rows_affected: Option<u64>,
    pub truncated: bool,
    pub warnings: Vec<ServerWarning>,
}

/// Multi-resultset SQL execution report preserving earlier completed sets on partial failure (`blueprint.md §5.2`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultiResultExecutionReport {
    pub result_sets: Vec<ResultSetSummary>,
    pub failed_statement_index: Option<u32>,
    pub failed_line: Option<u32>,
    pub failed_column: Option<u32>,
    pub error: Option<crate::EngineError>,
    pub transaction_state: crate::TransactionState,
    pub current_database: Option<String>,
    pub current_search_path: Option<String>,
    pub duration_ms: u64,
    pub disconnected_unknown: bool,
    pub created_verification_id: Option<String>,
}
