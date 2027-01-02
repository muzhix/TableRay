use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    CheckConstraintSpec, ColumnDefaultKind, ColumnSchemaSpec, ConnectionId, EngineError,
    EngineKind, EnvironmentTag, ErrorCategory, ExecutionPhase, ForeignKeySpec, IndexKind,
    IndexSchemaSpec, IndexSortDirection, KnownEffect, SafetyProfile, SchemaRiskLevel, SupportTier,
    TableSchemaSnapshot, TriggerSummary, UncoveredSchemaItem, parse_server_version,
    probe_support_tier_and_features,
};

/// Current serialization format version for `DatabaseSchemaSnapshot`.
pub const DATABASE_SCHEMA_SNAPSHOT_V1: u32 = 1;

/// Capture scope for cross-environment schema comparison (`plan-m5.md §3.1.1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SnapshotScopeKind {
    /// MySQL: all base tables in the target database;
    /// PostgreSQL: all non-system schemas in the target database.
    WholeDatabase,
    /// PostgreSQL: a single named schema (e.g. `"public"`, `"billing"`).
    SingleSchema { schema_name: String },
    /// Quick single-table entry point: captures only the target table initially;
    /// users can expand to `WholeDatabase` / `SingleSchema` on demand.
    SingleTable {
        schema_name: Option<String>,
        table_name: String,
    },
}

/// Pure identity and version anchor for one side of a schema comparison (`ADR-0012`).
/// Display-only metadata is intentionally excluded so renaming a connection or changing
/// visual tags never invalidates a snapshot or alters its structural digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompareEndpointIdentity {
    pub connection_id: ConnectionId,
    pub config_revision: u64,
    pub account_context: String,
    #[serde(alias = "dialect")]
    pub engine_kind: EngineKind,
    #[serde(alias = "dialect_version")]
    pub server_version: String,
    pub database: String,
    pub schema: Option<String>,
}

/// Display and safety guardrail context for one comparison endpoint (`ADR-0012`).
/// Used for UI presentation, export headers, and local SQLite persistence gating;
/// never participates in `schema_digest` or offline byte-parity comparison.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompareEndpointDisplay {
    pub connection_name: String,
    pub environment_tag: EnvironmentTag,
    pub safety_profile: SafetyProfile,
}

/// Explicit permission gap discovered during catalog capture (`blueprint.md §4.2`).
/// Strictly distinguishes "account lacks privilege to inspect" from "object absent".
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SchemaPermissionGap {
    pub scope_label: String,
    pub object_name: Option<String>,
    pub reason: String,
}

/// Whole-database / schema-level strongly-typed schema snapshot (`plan-m5.md §3.1.1`).
/// Serves as both the live comparison input and the offline golden fixture format.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseSchemaSnapshot {
    pub schema_v: u32,
    pub snapshot_id: String,
    pub endpoint: CompareEndpointIdentity,
    pub display: CompareEndpointDisplay,
    pub scope: SnapshotScopeKind,
    pub snapshot_revision: u64,
    pub schema_digest: String,
    pub captured_at: String,
    /// Deterministically sorted by `(schema.unwrap_or(""), table_name)` ascending.
    pub tables: Vec<TableSchemaSnapshot>,
    /// Database- or schema-level uncovered objects (views, functions, extensions, etc.).
    pub uncovered_items: Vec<UncoveredSchemaItem>,
    /// Permission gaps encountered while querying system catalogs.
    pub permission_gaps: Vec<SchemaPermissionGap>,
}

/// Normalized default representation stripped of dialect formatting noise.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NormalizedDefaultKind {
    None,
    Null,
    Literal(String),
    Expression(String),
}

/// Normalized dialect-specific column attributes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NormalizedColumnMeta {
    MySql {
        /// `None` means inherited from the table default charset.
        charset: Option<String>,
        /// `None` means inherited from the table default collation.
        collation: Option<String>,
        auto_increment: bool,
        on_update_expression: Option<String>,
        generation_expression: Option<String>,
        generation_kind: Option<String>,
    },
    Postgres {
        collation: Option<String>,
        identity: Option<String>,
        generation_expression: Option<String>,
        storage: Option<String>,
    },
    Generic {
        extra: Option<String>,
        generation_expression: Option<String>,
        generation_kind: Option<String>,
    },
}

/// Coarse type family used for rename candidate compatibility checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NormalizedTypeFamily {
    Integer,
    Decimal,
    Float,
    Boolean,
    String,
    Binary,
    DateTime,
    Json,
    Uuid,
    EnumOrSet,
    Other,
}

/// Deterministically normalized column specification produced by `DialectNormalizer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedColumnSpec {
    pub ordinal: u32,
    pub name: String,
    pub canonical_type: String,
    pub raw_type: String,
    pub type_family: NormalizedTypeFamily,
    pub char_max_length: Option<u32>,
    pub nullable: bool,
    pub default_value: NormalizedDefaultKind,
    pub is_primary_key: bool,
    pub is_generated: bool,
    pub comment: Option<String>,
    pub dialect_meta: NormalizedColumnMeta,
}

/// Normalized index key part with default sort/nulls semantics collapsed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedIndexKeyPart {
    pub ordinal: u32,
    pub column_name: Option<String>,
    pub expression: Option<String>,
    pub direction: IndexSortDirection,
    pub prefix_length: Option<u32>,
    /// Canonicalized nulls ordering (`None` when matching the default for `direction`).
    pub nulls_order: Option<String>,
}

/// Normalized dialect-specific index attributes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NormalizedIndexMeta {
    MySql {
        is_visible: bool,
    },
    Postgres {
        is_valid: bool,
        partial_predicate: Option<String>,
        tablespace: Option<String>,
    },
    Generic {
        is_unique: bool,
        partial_predicate: Option<String>,
    },
}

/// Deterministically normalized index specification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedIndexSpec {
    pub name: String,
    pub kind: IndexKind,
    pub method: String,
    pub key_parts: Vec<NormalizedIndexKeyPart>,
    pub include_columns: Vec<String>,
    pub comment: Option<String>,
    pub dialect_meta: NormalizedIndexMeta,
    /// False for FULLTEXT, SPATIAL, expression indexes, or partial indexes (surfaced as uncovered).
    pub is_supported_for_migration: bool,
    pub unsupported_reason: Option<String>,
}

/// Normalized dialect-specific table attributes (runtime counters stripped).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NormalizedTableMeta {
    MySql {
        engine: Option<String>,
        charset: Option<String>,
        collation: Option<String>,
        row_format: Option<String>,
        is_partitioned: bool,
    },
    Postgres {
        tablespace: Option<String>,
        relkind: String,
        has_rls: bool,
        is_partitioned: bool,
    },
    Generic {
        storage_engine: Option<String>,
        summary: Option<String>,
    },
}

/// Deterministically normalized table specification produced by `DialectNormalizer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedTableSpec {
    pub schema: Option<String>,
    pub table_name: String,
    pub comment: Option<String>,
    pub columns: Vec<NormalizedColumnSpec>,
    pub indexes: Vec<NormalizedIndexSpec>,
    pub primary_key_columns: Vec<String>,
    pub foreign_keys: Vec<ForeignKeySpec>,
    pub check_constraints: Vec<CheckConstraintSpec>,
    pub triggers: Vec<TriggerSummary>,
    pub table_meta: NormalizedTableMeta,
    pub uncovered_items: Vec<UncoveredSchemaItem>,
}

/// Side of a comparison where an uncovered object originated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum CompareSide {
    Desired,
    Target,
    Both,
}

/// High-level bucket for a schema difference item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum DiffCategory {
    Addition,
    Modification,
    Deletion,
}

/// Distinguishes structural differences from comment/collation metadata-only differences.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiffSignificance {
    Structural,
    MetadataOnly,
}

/// Granular schema object type affected by a diff item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiffObjectKind {
    Table,
    Column,
    Index,
    TableMeta,
}

/// Strongly-typed action payload carried by a `SchemaDiffItem`.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SchemaDiffAction {
    CreateTable {
        desired_table: TableSchemaSnapshot,
    },
    DropTable {
        target_table: TableSchemaSnapshot,
    },
    AlterTableMeta {
        desired_comment: Option<String>,
        target_comment: Option<String>,
        comment_changed: bool,
        desired_engine: Option<String>,
        target_engine: Option<String>,
        engine_changed: bool,
        desired_charset: Option<String>,
        target_charset: Option<String>,
        charset_changed: bool,
        desired_collation: Option<String>,
        target_collation: Option<String>,
        collation_changed: bool,
    },
    AddColumn {
        desired_column: ColumnSchemaSpec,
        desired_normalized: NormalizedColumnSpec,
    },
    DropColumn {
        target_column: ColumnSchemaSpec,
        target_normalized: NormalizedColumnSpec,
    },
    AlterColumn {
        desired_column: ColumnSchemaSpec,
        target_column: ColumnSchemaSpec,
        desired_normalized: NormalizedColumnSpec,
        target_normalized: NormalizedColumnSpec,
        type_changed: bool,
        nullable_changed: bool,
        default_changed: bool,
        comment_changed: bool,
        charset_or_collation_changed: bool,
        extra_changed: bool,
    },
    RenameColumn {
        old_name: String,
        new_name: String,
        desired_column: ColumnSchemaSpec,
        target_column: ColumnSchemaSpec,
        desired_normalized: NormalizedColumnSpec,
        target_normalized: NormalizedColumnSpec,
        also_alters_definition: bool,
        type_changed: bool,
        nullable_changed: bool,
        default_changed: bool,
        comment_changed: bool,
        charset_or_collation_changed: bool,
        extra_changed: bool,
    },
    AddIndex {
        desired_index: IndexSchemaSpec,
        desired_normalized: NormalizedIndexSpec,
    },
    DropIndex {
        target_index: IndexSchemaSpec,
        target_normalized: NormalizedIndexSpec,
    },
    ModifyIndex {
        desired_index: IndexSchemaSpec,
        target_index: IndexSchemaSpec,
        desired_normalized: NormalizedIndexSpec,
        target_normalized: NormalizedIndexSpec,
    },
}

/// Deterministic difference item with stable non-random ID (`plan-m5.md §3.3.1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaDiffItem {
    pub diff_item_id: String,
    pub table_key: String,
    pub schema_name: Option<String>,
    pub table_name: String,
    pub object_name: String,
    pub object_kind: DiffObjectKind,
    pub category: DiffCategory,
    pub significance: DiffSignificance,
    pub risk_level: SchemaRiskLevel,
    pub default_selected: bool,
    pub summary: String,
    pub desired_summary: Option<String>,
    pub target_summary: Option<String>,
    pub risk_reason: Option<String>,
    pub affected_by_rename_candidate_id: Option<String>,
    pub action: SchemaDiffAction,
}

/// Mandatory three-state user adjudication for a `RenameCandidate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RenameDecision {
    Unresolved,
    RenameColumn,
    SeparateDropAndAdd,
}

/// Matched dropped+added column pair requiring explicit user adjudication (`blueprint.md §7.2`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenameCandidate {
    pub candidate_id: String,
    pub table_key: String,
    pub schema_name: Option<String>,
    pub table_name: String,
    pub old_column_name: String,
    pub new_column_name: String,
    pub old_column_summary: String,
    pub new_column_summary: String,
    pub dropped_column: ColumnSchemaSpec,
    pub added_column: ColumnSchemaSpec,
    pub dropped_normalized: NormalizedColumnSpec,
    pub added_normalized: NormalizedColumnSpec,
    pub compatibility_score: u32,
    pub also_alters_definition: bool,
    pub risk_level: SchemaRiskLevel,
    pub affected_index_names: Vec<String>,
}

/// Single uncovered object or unsupported edge-case difference surfaced explicitly.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct UncoveredDiffEntry {
    pub source_side: CompareSide,
    pub table_key: Option<String>,
    pub category: String,
    pub name: String,
    pub reason: String,
}

/// Options governing comparison evaluation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaCompareOptions {
    pub filter_metadata_only: bool,
}

/// Complete deterministic structural diff between two same-dialect same-major.minor snapshots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaDiff {
    pub desired_endpoint: CompareEndpointIdentity,
    pub target_endpoint: CompareEndpointIdentity,
    pub desired_display: CompareEndpointDisplay,
    pub target_display: CompareEndpointDisplay,
    pub desired_snapshot_id: String,
    pub target_snapshot_id: String,
    pub desired_snapshot_revision: u64,
    pub target_snapshot_revision: u64,
    pub desired_schema_digest: String,
    pub target_schema_digest: String,
    pub scope: SnapshotScopeKind,
    pub additions: Vec<SchemaDiffItem>,
    pub modifications: Vec<SchemaDiffItem>,
    pub deletions: Vec<SchemaDiffItem>,
    pub rename_candidates: Vec<RenameCandidate>,
    pub unsupported_or_uncovered: Vec<UncoveredDiffEntry>,
    pub permission_gaps: Vec<SchemaPermissionGap>,
    #[serde(default)]
    pub compatibility_warnings: Vec<String>,
}

impl SchemaDiff {
    /// Returns all regular diff items across additions, modifications, and deletions.
    pub fn all_items(&self) -> impl Iterator<Item = &SchemaDiffItem> {
        self.additions
            .iter()
            .chain(self.modifications.iter())
            .chain(self.deletions.iter())
    }
}

/// Binding mode distinguishing online profile verification vs offline golden snapshot parity (`ADR-0012`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlanBindingMode {
    OnlineProfiles,
    OfflineSnapshots,
}

/// 1.0 cross-environment migration plan action boundary (`PlanOnly`, no direct cross-env apply).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MigrationAllowedAction {
    ExportOnly,
}

/// Nine-phase deterministic dependency ordering for migration DDL (`plan-m5.md §3.4.1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum MigrationStepPhase {
    CreateTable = 1,
    DropIndex = 2,
    RenameColumn = 3,
    AddColumn = 4,
    AlterColumn = 5,
    AlterTableMeta = 6,
    AddIndex = 7,
    DropColumn = 8,
    DropTable = 9,
}

/// Single deterministic migration DDL statement step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationStep {
    pub step_index: u32,
    pub phase: MigrationStepPhase,
    pub diff_item_id: String,
    pub table_key: String,
    pub object_name: String,
    pub summary: String,
    pub sql: String,
    pub risk_level: SchemaRiskLevel,
    pub requires_non_tx: bool,
    pub risk_reason: Option<String>,
}

/// Severity classification for a read-only precheck query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PrecheckSeverity {
    Info,
    Warning,
    Critical,
}

/// Read-only precheck SQL query emitted alongside a `MigrationPlan`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrecheckItem {
    pub id: String,
    pub title: String,
    pub target_table: String,
    pub severity: PrecheckSeverity,
    pub sql: String,
    pub expected_condition: String,
}

/// Export format mode for `export_migration_bundle`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MigrationBundleMode {
    SingleSqlFile,
    DirectoryBundle,
    PrechecksOnly,
}

/// Rendering options for deterministic vs timestamped audit SQL output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationRenderOptions {
    pub include_timestamp: bool,
}

/// User selection & adjudication parameters to freeze an immutable `MigrationPlan`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationPlanRequest {
    pub binding_mode: PlanBindingMode,
    pub selected_item_ids: Vec<String>,
    pub rename_decisions: BTreeMap<String, RenameDecision>,
    pub filter_metadata_only: bool,
    pub pg_index_concurrently: bool,
}

/// Immutable `PlanOnly` cross-environment migration deliverable (`blueprint.md §7.1`, `ADR-0012`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationPlan {
    pub plan_id: String,
    pub allowed_action: MigrationAllowedAction,
    pub binding_mode: PlanBindingMode,
    #[serde(alias = "dialect")]
    pub engine_kind: EngineKind,
    pub desired_endpoint: CompareEndpointIdentity,
    pub target_endpoint: CompareEndpointIdentity,
    pub desired_display: CompareEndpointDisplay,
    pub target_display: CompareEndpointDisplay,
    pub desired_snapshot_id: String,
    pub target_snapshot_id: String,
    pub desired_snapshot_revision: u64,
    pub target_snapshot_revision: u64,
    pub overall_risk: SchemaRiskLevel,
    pub transaction_notice: String,
    pub steps: Vec<MigrationStep>,
    pub prechecks: Vec<PrecheckItem>,
    pub unselected_items: Vec<String>,
    pub unresolved_renames: Vec<String>,
    pub uncovered_items: Vec<UncoveredDiffEntry>,
    pub permission_gaps: Vec<SchemaPermissionGap>,
    #[serde(default)]
    pub compatibility_warnings: Vec<String>,
    #[serde(default)]
    pub target_db_use_hint: Option<String>,
    pub rendered_sql: String,
    pub rendered_sql_deterministic: String,
    pub created_at: String,
    pub persisted_to_local_store: bool,
}

/// Atomic filesystem receipt returned after exporting a migration SQL file or directory bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationBundleReceipt {
    pub plan_id: String,
    pub bundle_mode: MigrationBundleMode,
    pub output_path: String,
    pub written_files: Vec<String>,
    pub total_bytes: u64,
}

/// Single SQL statement emitted by a `DialectSqlEmitter` for one `SchemaDiffItem`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmittedMigrationSql {
    pub sql: String,
    pub summary: String,
    pub requires_non_tx: bool,
    pub risk_reason_extra: Option<String>,
    /// Optional explicit phase override (e.g., splitting `ModifyIndex` into Phase 2 DropIndex + Phase 7 AddIndex,
    /// or scheduling metadata-only index comment/visibility updates in Phase 6).
    pub phase_override: Option<MigrationStepPhase>,
}

/// Pure synchronous SPI for dialect-specific schema normalization (`ADR-0012`).
/// Implemented by `tableray-mysql` and `tableray-postgres`; injected into `tableray-runtime`.
pub trait DialectNormalizer: Send + Sync {
    fn engine_kind(&self) -> EngineKind;

    /// Normalizes a raw `TableSchemaSnapshot` into a deterministic comparable representation.
    fn normalize_table(&self, snapshot: &TableSchemaSnapshot) -> NormalizedTableSpec;

    /// Returns true if a dropped and added column within the same table are type-compatible
    /// candidates for a `RenameCandidate`.
    fn are_columns_rename_compatible(
        &self,
        dropped: &NormalizedColumnSpec,
        added: &NormalizedColumnSpec,
    ) -> bool;

    /// Deterministic compatibility score (higher is stronger match; 0 means incompatible).
    fn column_rename_compatibility_score(
        &self,
        dropped: &NormalizedColumnSpec,
        added: &NormalizedColumnSpec,
    ) -> u32 {
        if !self.are_columns_rename_compatible(dropped, added) {
            return 0;
        }
        let mut score: u32 = 10;
        if dropped.canonical_type == added.canonical_type {
            score += 50;
        } else if dropped.type_family == added.type_family {
            score += 25;
        }
        if dropped.nullable == added.nullable {
            score += 15;
        }
        if dropped.comment.is_some() && dropped.comment == added.comment {
            score += 10;
        }
        let ordinal_delta = dropped.ordinal.abs_diff(added.ordinal);
        score += 10u32.saturating_sub(ordinal_delta.min(10));
        score += compute_column_name_similarity_bonus(&dropped.name, &added.name);
        score
    }
}

/// Deterministic column-name similarity bonus (0..=25) favoring shared snake_case tokens
/// or common prefix/suffix (e.g. `customer_phone` <-> `buyer_phone`).
fn compute_column_name_similarity_bonus(old_name: &str, new_name: &str) -> u32 {
    let a = old_name.trim().to_ascii_lowercase();
    let b = new_name.trim().to_ascii_lowercase();
    if a.is_empty() || b.is_empty() {
        return 0;
    }
    let a_tokens: Vec<&str> = a.split('_').filter(|t| !t.is_empty()).collect();
    let b_tokens: Vec<&str> = b.split('_').filter(|t| !t.is_empty()).collect();
    let shared_tokens = a_tokens.iter().filter(|tok| b_tokens.contains(tok)).count();
    let max_tokens = a_tokens.len().max(b_tokens.len()).max(1);
    let token_bonus = ((shared_tokens * 20) / max_tokens) as u32;

    let same_suffix = a_tokens.last().is_some() && a_tokens.last() == b_tokens.last();
    let suffix_bonus = if same_suffix && a_tokens.len() > 1 && b_tokens.len() > 1 {
        5
    } else {
        0
    };
    (token_bonus + suffix_bonus).min(25)
}

/// Pure synchronous SPI for dialect-specific migration DDL and precheck SQL emission (`ADR-0012`).
pub trait DialectSqlEmitter: Send + Sync {
    fn engine_kind(&self) -> EngineKind;

    /// Emits one or more deterministic DDL statements for a single diff item.
    /// `target_schema_override` provides the target schema name for PostgreSQL cross-schema comparisons.
    fn emit_step_sql(
        &self,
        target_endpoint: &CompareEndpointIdentity,
        target_schema_override: Option<&str>,
        item: &SchemaDiffItem,
        pg_index_concurrently: bool,
    ) -> Result<Vec<EmittedMigrationSql>, EngineError>;

    /// Emits read-only precheck SQL queries relevant to a single selected diff item.
    fn emit_prechecks(
        &self,
        target_endpoint: &CompareEndpointIdentity,
        target_schema_override: Option<&str>,
        item: &SchemaDiffItem,
    ) -> Vec<PrecheckItem>;

    /// Returns a clear human-readable DDL transaction semantics notice for the dialect.
    fn transaction_notice(&self, has_non_tx_steps: bool) -> String;
}

// ============================================================================
// Shared dialect SQL primitives & deterministic helpers (T04 & T05 shared)
// ============================================================================

/// Quotes a MySQL identifier using backticks (escaping embedded backticks).
#[must_use]
pub fn quote_mysql_ident(ident: &str) -> String {
    format!("`{}`", ident.replace('`', "``"))
}

/// Quotes a PostgreSQL identifier using double quotes (escaping embedded double quotes).
#[must_use]
pub fn quote_pg_ident(ident: &str) -> String {
    format!("\"{}\"", ident.replace('"', "\"\""))
}

/// Quotes a SQL string literal using single quotes (escaping embedded single quotes).
#[must_use]
pub fn quote_sql_string(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// Validates a dialect token (engine, charset, collation, row_format, index method).
pub fn validate_dialect_token(value: &str, field: &str) -> Result<String, EngineError> {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    {
        return Err(EngineError::new(
            ErrorCategory::Syntax,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!("无效的 {field} 参数值：`{value}`。"),
            "仅允许使用字母、数字与下划线组成的合法方言关键字。",
        ));
    }
    Ok(trimmed.to_owned())
}

/// Returns true if the SQL data type represents a numeric or boolean column.
#[must_use]
pub fn is_numeric_or_bool_type(data_type: &str) -> bool {
    let base = data_type
        .trim()
        .split(|c: char| c.is_whitespace() || c == '(')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        base.as_str(),
        "tinyint"
            | "smallint"
            | "mediumint"
            | "int"
            | "integer"
            | "bigint"
            | "int2"
            | "int4"
            | "int8"
            | "decimal"
            | "dec"
            | "numeric"
            | "fixed"
            | "float"
            | "float4"
            | "float8"
            | "double"
            | "real"
            | "serial"
            | "smallserial"
            | "bigserial"
            | "bit"
            | "year"
            | "money"
            | "bool"
            | "boolean"
    )
}

/// Checks if a string is already safely single-quoted with doubled internal quotes.
#[must_use]
pub fn is_safely_single_quoted(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() < 2 || bytes[0] != b'\'' || bytes[bytes.len() - 1] != b'\'' {
        return false;
    }
    let inner = &bytes[1..bytes.len() - 1];
    let mut i = 0;
    while i < inner.len() {
        if inner[i] == b'\'' {
            if i + 1 < inner.len() && inner[i + 1] == b'\'' {
                i += 2;
                continue;
            }
            return false;
        }
        i += 1;
    }
    true
}

/// Formats a column `DEFAULT ...` SQL clause using dialect-aware quoting rules.
#[must_use]
pub fn format_column_default_clause(
    engine_kind: EngineKind,
    data_type: &str,
    def: &ColumnDefaultKind,
) -> String {
    match def {
        ColumnDefaultKind::None => String::new(),
        ColumnDefaultKind::Null => " DEFAULT NULL".to_owned(),
        ColumnDefaultKind::Literal(val) => {
            let trimmed = val.trim();
            let already_quoted = is_safely_single_quoted(trimmed);
            let is_pg_cast_literal = matches!(
                engine_kind,
                EngineKind::Postgres | EngineKind::CockroachDb | EngineKind::Redshift
            ) && trimmed.find("::").is_some_and(|idx| {
                let lhs = trimmed[..idx].trim();
                let rhs = trimmed[idx + 2..].trim();
                is_safely_single_quoted(lhs)
                    && !rhs.is_empty()
                    && !rhs.contains(';')
                    && !rhs.contains("--")
            });
            let unquoted_numeric_or_bool = is_numeric_or_bool_type(data_type)
                && (trimmed.eq_ignore_ascii_case("true")
                    || trimmed.eq_ignore_ascii_case("false")
                    || trimmed.parse::<f64>().is_ok());
            if already_quoted || is_pg_cast_literal || unquoted_numeric_or_bool {
                format!(" DEFAULT {trimmed}")
            } else {
                format!(" DEFAULT {}", quote_sql_string(val))
            }
        }
        ColumnDefaultKind::Expression(expr) => {
            let trimmed = expr.trim();
            match engine_kind {
                EngineKind::MySql | EngineKind::MariaDb => {
                    let upper = trimmed.to_ascii_uppercase();
                    if upper == "CURRENT_TIMESTAMP"
                        || upper.starts_with("CURRENT_TIMESTAMP(")
                        || (trimmed.starts_with('(') && trimmed.ends_with(')'))
                    {
                        format!(" DEFAULT {trimmed}")
                    } else {
                        format!(" DEFAULT ({trimmed})")
                    }
                }
                EngineKind::Sqlite | EngineKind::DuckDb | EngineKind::LibSql => {
                    let upper = trimmed.to_ascii_uppercase();
                    if upper == "CURRENT_TIMESTAMP"
                        || upper == "CURRENT_DATE"
                        || upper == "CURRENT_TIME"
                        || (trimmed.starts_with('(') && trimmed.ends_with(')'))
                    {
                        format!(" DEFAULT {trimmed}")
                    } else {
                        format!(" DEFAULT ({trimmed})")
                    }
                }
                EngineKind::Postgres
                | EngineKind::CockroachDb
                | EngineKind::Redshift
                | EngineKind::ClickHouse
                | EngineKind::Mssql => format!(" DEFAULT {trimmed}"),
            }
        }
    }
}

/// Parses `(major, minor)` version key used for same-major.minor comparison gating.
///
/// - MySQL official: `(major, minor)` (e.g. `8.4.4 -> Some((8, 4))`, `5.7.44 -> Some((5, 7))`)
/// - PostgreSQL official (10+): `(major, 0)` (e.g. `17.2 -> Some((17, 0))`, `12.20 -> Some((12, 0))`)
/// - Derivative flavors (e.g. MariaDB, CockroachDB): returns `None`.
#[must_use]
pub fn parse_dialect_major_minor(engine_kind: EngineKind, raw_version: &str) -> Option<(u32, u32)> {
    let parsed = parse_server_version(engine_kind, raw_version)?;
    let (tier, _, _) = probe_support_tier_and_features(engine_kind, Some(&parsed));
    if tier == SupportTier::Tier3ReadOnlyFallback {
        return None;
    }
    match engine_kind {
        EngineKind::MySql | EngineKind::MariaDb => Some((parsed.major, parsed.minor)),
        EngineKind::Postgres
        | EngineKind::CockroachDb
        | EngineKind::Redshift
        | EngineKind::Sqlite
        | EngineKind::DuckDb
        | EngineKind::LibSql
        | EngineKind::ClickHouse
        | EngineKind::Mssql => Some((parsed.major, 0)),
    }
}

/// Hard entry-point gate enforcing same-engine, same-flavor, same-major.minor comparison
/// and Tier 1/2 support (`ADR-0014`, revising `ADR-0012 §3`).
///
/// Returns non-baseline compatibility warnings (empty when both endpoints are `Tier1Verified`).
pub fn validate_compare_compatibility(
    desired: &CompareEndpointIdentity,
    target: &CompareEndpointIdentity,
) -> Result<Vec<String>, EngineError> {
    if desired.engine_kind != target.engine_kind {
        return Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!(
                "跨环境结构比较不支持跨异构引擎比较（源端：{}，目标端：{}）。",
                desired.engine_kind.display_name(),
                target.engine_kind.display_name()
            ),
            "请选择同一引擎家族且同主次版本的两个环境进行比较。",
        ));
    }

    let Some(dv) = parse_server_version(desired.engine_kind, &desired.server_version) else {
        return Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!(
                "无法解析源端服务端版本号 `{}`，已拒绝结构比较以防止目录差异误报。",
                desired.server_version
            ),
            "请确认源端快照来自受支持的 MySQL 或 PostgreSQL 实例。",
        ));
    };
    let Some(tv) = parse_server_version(target.engine_kind, &target.server_version) else {
        return Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!(
                "无法解析目标端服务端版本号 `{}`，已拒绝结构比较以防止目录差异误报。",
                target.server_version
            ),
            "请确认目标端快照来自受支持的 MySQL 或 PostgreSQL 实例。",
        ));
    };

    if dv.flavor != tv.flavor {
        return Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!(
                "跨环境结构比较不支持不同服务端变体交叉比较（源端：{}，目标端：{}）。",
                dv.flavor.display_label(),
                tv.flavor.display_label()
            ),
            "请选择相同服务端发行变体与主次版本的两个实例进行比较。",
        ));
    }

    let (desired_tier, _, desired_reasons) =
        probe_support_tier_and_features(desired.engine_kind, Some(&dv));
    let (target_tier, _, target_reasons) =
        probe_support_tier_and_features(target.engine_kind, Some(&tv));

    if desired_tier == SupportTier::Tier3ReadOnlyFallback
        || target_tier == SupportTier::Tier3ReadOnlyFallback
    {
        let reason = desired_reasons
            .first()
            .or_else(|| target_reasons.first())
            .cloned()
            .unwrap_or_else(|| "存在处于只读兜底模式（Tier 3）的端点。".to_owned());
        return Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!(
                "跨环境结构比较不可用（Tier 3 只读兜底）：{reason}（源端：{}，目标端：{}）。",
                desired.server_version, target.server_version
            ),
            "请仅对受支持的官方 MySQL（5.7 / 8.0 / 8.4 / 9.x）或 PostgreSQL（12–18）同主次版本实例执行结构比较。",
        ));
    }

    let same_family = match desired.engine_kind {
        EngineKind::MySql | EngineKind::MariaDb => (dv.major, dv.minor) == (tv.major, tv.minor),
        EngineKind::Postgres
        | EngineKind::CockroachDb
        | EngineKind::Redshift
        | EngineKind::Sqlite
        | EngineKind::DuckDb
        | EngineKind::LibSql
        | EngineKind::ClickHouse
        | EngineKind::Mssql => dv.major == tv.major,
    };
    if !same_family {
        return Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!(
                "跨环境结构比较仅支持同主次版本（MySQL 同 major.minor，PostgreSQL 同 major），当前版本不兼容（源端：{}，目标端：{}）。",
                desired.server_version, target.server_version
            ),
            "请确认两端实例处于同一主次版本系列后再进行比较。",
        ));
    }

    let mut warnings = Vec::new();
    if desired_tier == SupportTier::Tier2CompatibleDegraded
        || target_tier == SupportTier::Tier2CompatibleDegraded
    {
        warnings.push(format!(
            "非基线版本兼容比较提示（Tier 2）：源端 {} 与目标端 {} 处于兼容降级模式，请务必核对「未覆盖清单」与生成的迁移 SQL。",
            dv.display_summary(),
            tv.display_summary()
        ));
    }
    Ok(warnings)
}

/// Computes a deterministic 32-hex-character structural digest for a `DatabaseSchemaSnapshot`.
/// Intentionally ignores display fields, `captured_at`, and runtime counters (`ADR-0012`).
#[must_use]
pub fn compute_database_schema_digest(
    endpoint: &CompareEndpointIdentity,
    tables: &[TableSchemaSnapshot],
    uncovered_items: &[UncoveredSchemaItem],
    permission_gaps: &[SchemaPermissionGap],
) -> String {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x8422_2325_cbf2_9ce4;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            h1 ^= u64::from(b);
            h1 = h1.wrapping_mul(0x0100_0000_01b3);
            h2 = h2.wrapping_mul(0x0100_0000_01b3);
            h2 ^= u64::from(b).wrapping_add(0x9e);
        }
        h1 ^= 0xff;
        h2 ^= 0x55;
    };

    // ADR-0014 locked V1 domain tags: deliberately keep `MYSQL84`/`PG17` so existing M5 golden
    // fixtures and persisted V1 snapshots preserve byte-identical digests.
    let dynamic_tag;
    feed(match endpoint.engine_kind {
        EngineKind::MySql => b"MYSQL84",
        EngineKind::Postgres => b"PG17",
        other => {
            dynamic_tag = other.as_slug().to_ascii_uppercase();
            dynamic_tag.as_bytes()
        }
    });
    feed(endpoint.database.as_bytes());
    if let Some(schema) = &endpoint.schema {
        feed(schema.as_bytes());
    }

    let mut table_keys: Vec<(&str, &str, &str)> = tables
        .iter()
        .map(|t| {
            (
                t.identity.schema.as_deref().unwrap_or(""),
                t.identity.object_name.as_str(),
                t.schema_digest.as_str(),
            )
        })
        .collect();
    table_keys.sort_unstable();
    for (schema, name, digest) in table_keys {
        feed(b"TBL");
        feed(schema.as_bytes());
        feed(name.as_bytes());
        feed(digest.as_bytes());
    }

    let mut uncovered_sorted: Vec<(&str, &str, &str)> = uncovered_items
        .iter()
        .map(|u| (u.category.as_str(), u.name.as_str(), u.reason.as_str()))
        .collect();
    uncovered_sorted.sort_unstable();
    for (cat, name, reason) in uncovered_sorted {
        feed(b"UNC");
        feed(cat.as_bytes());
        feed(name.as_bytes());
        feed(reason.as_bytes());
    }

    let mut gaps_sorted: Vec<(&str, &str, &str)> = permission_gaps
        .iter()
        .map(|g| {
            (
                g.scope_label.as_str(),
                g.object_name.as_deref().unwrap_or(""),
                g.reason.as_str(),
            )
        })
        .collect();
    gaps_sorted.sort_unstable();
    for (scope, obj, reason) in gaps_sorted {
        feed(b"GAP");
        feed(scope.as_bytes());
        feed(obj.as_bytes());
        feed(reason.as_bytes());
    }

    format!("{h1:016x}{h2:016x}")
}

/// Generates a new ULID-based snapshot identifier (`snap_...`).
#[must_use]
pub fn new_snapshot_id() -> String {
    format!("snap_{}", ulid::Ulid::new())
}

/// Generates a new ULID-based migration plan identifier (`plan_...`).
#[must_use]
pub fn new_plan_id() -> String {
    format!("plan_{}", ulid::Ulid::new())
}

/// Returns true if either comparison endpoint carries a `Protected` or `ReadOnlyGuard` profile,
/// in which case snapshots and migration plans MUST NOT be persisted to local SQLite (`plan-m5.md §3.4.3`).
#[must_use]
pub fn compare_endpoints_forbid_local_persistence(
    desired_display: &CompareEndpointDisplay,
    target_display: &CompareEndpointDisplay,
) -> bool {
    desired_display.safety_profile != SafetyProfile::Standard
        || target_display.safety_profile != SafetyProfile::Standard
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_endpoint(engine_kind: EngineKind, version: &str) -> CompareEndpointIdentity {
        CompareEndpointIdentity {
            connection_id: ConnectionId("conn_test".to_owned()),
            config_revision: 1,
            account_context: "dev".to_owned(),
            engine_kind,
            server_version: version.to_owned(),
            database: "app_db".to_owned(),
            schema: if engine_kind == EngineKind::Postgres {
                Some("public".to_owned())
            } else {
                None
            },
        }
    }

    #[test]
    fn validates_same_engine_flavor_and_major_minor_versions() {
        let mysql_a = sample_endpoint(EngineKind::MySql, "8.4.4");
        let mysql_b = sample_endpoint(EngineKind::MySql, "8.4.6-commercial");
        assert!(
            validate_compare_compatibility(&mysql_a, &mysql_b)
                .expect("8.4 vs 8.4")
                .is_empty()
        );

        let mysql_80a = sample_endpoint(EngineKind::MySql, "8.0.39");
        let mysql_80b = sample_endpoint(EngineKind::MySql, "8.0.40");
        assert!(
            validate_compare_compatibility(&mysql_80a, &mysql_80b)
                .expect("8.0 vs 8.0")
                .is_empty()
        );
        assert!(validate_compare_compatibility(&mysql_a, &mysql_80a).is_err());

        // Tier 2 same major.minor is allowed with non-baseline warning.
        let mysql_57a = sample_endpoint(EngineKind::MySql, "5.7.42");
        let mysql_57b = sample_endpoint(EngineKind::MySql, "5.7.44");
        assert!(
            !validate_compare_compatibility(&mysql_57a, &mysql_57b)
                .expect("5.7 vs 5.7")
                .is_empty()
        );

        // Tier 3 MariaDB is hard rejected even if versions match.
        let maria_a = sample_endpoint(EngineKind::MySql, "11.4.4-MariaDB");
        let maria_b = sample_endpoint(EngineKind::MySql, "11.4.4-MariaDB");
        assert!(validate_compare_compatibility(&maria_a, &maria_b).is_err());

        let pg_a = sample_endpoint(EngineKind::Postgres, "PostgreSQL 17.2 (Debian 17.2)");
        let pg_b = sample_endpoint(EngineKind::Postgres, "17.4");
        assert!(
            validate_compare_compatibility(&pg_a, &pg_b)
                .expect("17 vs 17")
                .is_empty()
        );

        let pg_16a = sample_endpoint(EngineKind::Postgres, "16.4");
        let pg_16b = sample_endpoint(EngineKind::Postgres, "16.6");
        assert!(
            validate_compare_compatibility(&pg_16a, &pg_16b)
                .expect("16 vs 16")
                .is_empty()
        );
        assert!(validate_compare_compatibility(&pg_a, &pg_16a).is_err());

        let pg_12a = sample_endpoint(EngineKind::Postgres, "12.19");
        let pg_12b = sample_endpoint(EngineKind::Postgres, "12.20");
        assert!(
            !validate_compare_compatibility(&pg_12a, &pg_12b)
                .expect("12 vs 12")
                .is_empty()
        );

        assert!(validate_compare_compatibility(&mysql_a, &pg_a).is_err());
    }

    #[test]
    fn database_schema_digest_is_deterministic_and_ignores_display() {
        let ep = sample_endpoint(EngineKind::MySql, "8.4.4");
        let d1 = compute_database_schema_digest(&ep, &[], &[], &[]);
        let d2 = compute_database_schema_digest(&ep, &[], &[], &[]);
        assert_eq!(d1, d2);
        assert_eq!(d1.len(), 32);

        let gaps = vec![SchemaPermissionGap {
            scope_label: "information_schema.TRIGGERS".to_owned(),
            object_name: None,
            reason: "denied".to_owned(),
        }];
        let d3 = compute_database_schema_digest(&ep, &[], &[], &gaps);
        assert_ne!(d1, d3);
    }

    #[test]
    fn persistence_gate_blocks_protected_and_readonly_endpoints() {
        let std_disp = CompareEndpointDisplay {
            connection_name: "dev".to_owned(),
            environment_tag: EnvironmentTag::dev(),
            safety_profile: SafetyProfile::Standard,
        };
        let prot_disp = CompareEndpointDisplay {
            connection_name: "prod".to_owned(),
            environment_tag: EnvironmentTag::prod(),
            safety_profile: SafetyProfile::Protected,
        };
        let ro_disp = CompareEndpointDisplay {
            connection_name: "ro".to_owned(),
            environment_tag: EnvironmentTag::prod(),
            safety_profile: SafetyProfile::ReadOnlyGuard,
        };
        assert!(!compare_endpoints_forbid_local_persistence(
            &std_disp, &std_disp
        ));
        assert!(compare_endpoints_forbid_local_persistence(
            &std_disp, &prot_disp
        ));
        assert!(compare_endpoints_forbid_local_persistence(
            &ro_disp, &std_disp
        ));
    }

    #[test]
    fn shared_sql_primitives_quote_and_format_defaults_safely() {
        assert_eq!(quote_mysql_ident("ord`ers"), "`ord``ers`");
        assert_eq!(quote_pg_ident("ord\"ers"), "\"ord\"\"ers\"");
        assert_eq!(quote_sql_string("it's ok"), "'it''s ok'");
        assert_eq!(
            format_column_default_clause(
                EngineKind::MySql,
                "varchar(64)",
                &ColumnDefaultKind::Literal("hello".to_owned())
            ),
            " DEFAULT 'hello'"
        );
        assert_eq!(
            format_column_default_clause(
                EngineKind::MySql,
                "bigint",
                &ColumnDefaultKind::Literal("0".to_owned())
            ),
            " DEFAULT 0"
        );
        assert_eq!(
            format_column_default_clause(
                EngineKind::MySql,
                "datetime",
                &ColumnDefaultKind::Expression("CURRENT_TIMESTAMP".to_owned())
            ),
            " DEFAULT CURRENT_TIMESTAMP"
        );
        // E-01 regression: PG `'literal'::type` must NEVER be double-quoted.
        assert_eq!(
            format_column_default_clause(
                EngineKind::Postgres,
                "character varying(32)",
                &ColumnDefaultKind::Literal("'pending'::character varying".to_owned())
            ),
            " DEFAULT 'pending'::character varying"
        );
        assert_eq!(
            format_column_default_clause(
                EngineKind::Postgres,
                "character varying(32)",
                &ColumnDefaultKind::Expression("'pending'::character varying".to_owned())
            ),
            " DEFAULT 'pending'::character varying"
        );
        // E-14 regression: reject MariaDB fork version string for MySQL comparison baseline.
        assert_eq!(
            parse_dialect_major_minor(EngineKind::MySql, "8.4.4-MariaDB"),
            None
        );
        // E-14 regression: name similarity bonus favors shared snake_case tokens.
        assert!(
            compute_column_name_similarity_bonus("customer_phone", "buyer_phone")
                > compute_column_name_similarity_bonus("customer_phone", "shipping_city")
        );
    }
}
