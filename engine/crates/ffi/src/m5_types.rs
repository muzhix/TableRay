use std::collections::BTreeMap;

use tableray_domain::{
    CompareEndpointDisplay, CompareEndpointIdentity, CompareSide, DatabaseSchemaSnapshot,
    DiffCategory, DiffObjectKind, DiffSignificance, EngineError, ErrorCategory, ExecutionPhase,
    KnownEffect, MigrationBundleMode, MigrationBundleReceipt, MigrationPlan, MigrationPlanRequest,
    MigrationStep, MigrationStepPhase, PlanBindingMode, PrecheckItem, PrecheckSeverity,
    RenameCandidate, RenameDecision, SchemaDiff, SchemaDiffItem, SchemaPermissionGap,
    SnapshotScopeKind, UncoveredDiffEntry,
};

use crate::m2_types::FfiEnvironmentTag;
use crate::schema_types::FfiSchemaRiskLevel;
use crate::{FfiEngineKind, FfiError, FfiSafetyProfile};

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiSnapshotScopeKind {
    WholeDatabase,
    SingleSchema {
        schema_name: String,
    },
    SingleTable {
        schema_name: Option<String>,
        table_name: String,
    },
}

impl From<FfiSnapshotScopeKind> for SnapshotScopeKind {
    fn from(v: FfiSnapshotScopeKind) -> Self {
        match v {
            FfiSnapshotScopeKind::WholeDatabase => Self::WholeDatabase,
            FfiSnapshotScopeKind::SingleSchema { schema_name } => {
                Self::SingleSchema { schema_name }
            }
            FfiSnapshotScopeKind::SingleTable {
                schema_name,
                table_name,
            } => Self::SingleTable {
                schema_name,
                table_name,
            },
        }
    }
}

impl From<SnapshotScopeKind> for FfiSnapshotScopeKind {
    fn from(v: SnapshotScopeKind) -> Self {
        match v {
            SnapshotScopeKind::WholeDatabase => Self::WholeDatabase,
            SnapshotScopeKind::SingleSchema { schema_name } => Self::SingleSchema { schema_name },
            SnapshotScopeKind::SingleTable {
                schema_name,
                table_name,
            } => Self::SingleTable {
                schema_name,
                table_name,
            },
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiCompareEndpointIdentity {
    pub connection_id: String,
    pub config_revision: u64,
    pub account_context: String,
    pub engine_kind: FfiEngineKind,
    pub server_version: String,
    pub database: String,
    pub schema: Option<String>,
}

impl From<CompareEndpointIdentity> for FfiCompareEndpointIdentity {
    fn from(v: CompareEndpointIdentity) -> Self {
        Self {
            connection_id: v.connection_id.0,
            config_revision: v.config_revision,
            account_context: v.account_context,
            engine_kind: v.engine_kind.into(),
            server_version: v.server_version,
            database: v.database,
            schema: v.schema,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiCompareEndpointDisplay {
    pub connection_name: String,
    pub environment_tag: FfiEnvironmentTag,
    pub safety_profile: FfiSafetyProfile,
}

impl From<CompareEndpointDisplay> for FfiCompareEndpointDisplay {
    fn from(v: CompareEndpointDisplay) -> Self {
        Self {
            connection_name: v.connection_name,
            environment_tag: v.environment_tag.into(),
            safety_profile: v.safety_profile.into(),
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSchemaPermissionGap {
    pub scope_label: String,
    pub object_name: Option<String>,
    pub reason: String,
}

impl From<SchemaPermissionGap> for FfiSchemaPermissionGap {
    fn from(v: SchemaPermissionGap) -> Self {
        Self {
            scope_label: v.scope_label,
            object_name: v.object_name,
            reason: v.reason,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDatabaseSchemaSnapshot {
    pub snapshot_id: String,
    pub endpoint: FfiCompareEndpointIdentity,
    pub display: FfiCompareEndpointDisplay,
    pub scope: FfiSnapshotScopeKind,
    pub snapshot_revision: u64,
    pub schema_digest: String,
    pub captured_at: String,
    pub table_count: u32,
    pub table_names: Vec<String>,
    pub uncovered_count: u32,
    pub permission_gaps: Vec<FfiSchemaPermissionGap>,
    /// Canonical lossless JSON representation passed back into `diff_schema_snapshots` and
    /// `prepare_migration_plan` so Swift never duplicates structural diff logic.
    pub snapshot_json: String,
}

impl TryFrom<DatabaseSchemaSnapshot> for FfiDatabaseSchemaSnapshot {
    type Error = FfiError;

    fn try_from(v: DatabaseSchemaSnapshot) -> Result<Self, Self::Error> {
        let snapshot_json = serde_json::to_string(&v).map_err(|err| {
            FfiError::from(EngineError::new(
                ErrorCategory::Internal,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!("序列化 DatabaseSchemaSnapshot 失败：{err}"),
                "请重试快照采集。",
            ))
        })?;
        let table_names = v
            .tables
            .iter()
            .map(|t| match &t.identity.schema {
                Some(s) => format!("{s}.{}", t.identity.object_name),
                None => t.identity.object_name.clone(),
            })
            .collect();
        Ok(Self {
            snapshot_id: v.snapshot_id,
            endpoint: v.endpoint.into(),
            display: v.display.into(),
            scope: v.scope.into(),
            snapshot_revision: v.snapshot_revision,
            schema_digest: v.schema_digest,
            captured_at: v.captured_at,
            table_count: v.tables.len() as u32,
            table_names,
            uncovered_count: v.uncovered_items.len() as u32,
            permission_gaps: v.permission_gaps.into_iter().map(Into::into).collect(),
            snapshot_json,
        })
    }
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiCompareSide {
    Desired,
    Target,
    Both,
}

impl From<CompareSide> for FfiCompareSide {
    fn from(v: CompareSide) -> Self {
        match v {
            CompareSide::Desired => Self::Desired,
            CompareSide::Target => Self::Target,
            CompareSide::Both => Self::Both,
        }
    }
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiDiffCategory {
    Addition,
    Modification,
    Deletion,
}

impl From<DiffCategory> for FfiDiffCategory {
    fn from(v: DiffCategory) -> Self {
        match v {
            DiffCategory::Addition => Self::Addition,
            DiffCategory::Modification => Self::Modification,
            DiffCategory::Deletion => Self::Deletion,
        }
    }
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiDiffSignificance {
    Structural,
    MetadataOnly,
}

impl From<DiffSignificance> for FfiDiffSignificance {
    fn from(v: DiffSignificance) -> Self {
        match v {
            DiffSignificance::Structural => Self::Structural,
            DiffSignificance::MetadataOnly => Self::MetadataOnly,
        }
    }
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiDiffObjectKind {
    Table,
    Column,
    Index,
    TableMeta,
}

impl From<DiffObjectKind> for FfiDiffObjectKind {
    fn from(v: DiffObjectKind) -> Self {
        match v {
            DiffObjectKind::Table => Self::Table,
            DiffObjectKind::Column => Self::Column,
            DiffObjectKind::Index => Self::Index,
            DiffObjectKind::TableMeta => Self::TableMeta,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSchemaDiffItem {
    pub diff_item_id: String,
    pub table_key: String,
    pub schema_name: Option<String>,
    pub table_name: String,
    pub object_name: String,
    pub object_kind: FfiDiffObjectKind,
    pub category: FfiDiffCategory,
    pub significance: FfiDiffSignificance,
    pub risk_level: FfiSchemaRiskLevel,
    pub default_selected: bool,
    pub summary: String,
    pub desired_summary: Option<String>,
    pub target_summary: Option<String>,
    pub risk_reason: Option<String>,
    pub affected_by_rename_candidate_id: Option<String>,
}

impl From<SchemaDiffItem> for FfiSchemaDiffItem {
    fn from(v: SchemaDiffItem) -> Self {
        Self {
            diff_item_id: v.diff_item_id,
            table_key: v.table_key,
            schema_name: v.schema_name,
            table_name: v.table_name,
            object_name: v.object_name,
            object_kind: v.object_kind.into(),
            category: v.category.into(),
            significance: v.significance.into(),
            risk_level: v.risk_level.into(),
            default_selected: v.default_selected,
            summary: v.summary,
            desired_summary: v.desired_summary,
            target_summary: v.target_summary,
            risk_reason: v.risk_reason,
            affected_by_rename_candidate_id: v.affected_by_rename_candidate_id,
        }
    }
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiRenameDecision {
    Unresolved,
    RenameColumn,
    SeparateDropAndAdd,
}

impl From<FfiRenameDecision> for RenameDecision {
    fn from(v: FfiRenameDecision) -> Self {
        match v {
            FfiRenameDecision::Unresolved => Self::Unresolved,
            FfiRenameDecision::RenameColumn => Self::RenameColumn,
            FfiRenameDecision::SeparateDropAndAdd => Self::SeparateDropAndAdd,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiRenameCandidate {
    pub candidate_id: String,
    pub table_key: String,
    pub schema_name: Option<String>,
    pub table_name: String,
    pub old_column_name: String,
    pub new_column_name: String,
    pub old_column_summary: String,
    pub new_column_summary: String,
    pub compatibility_score: u32,
    pub also_alters_definition: bool,
    pub risk_level: FfiSchemaRiskLevel,
    pub affected_index_names: Vec<String>,
    /// Deterministic IDs for UI selection binding without Swift string fabrication.
    pub rename_diff_item_id: String,
    pub separate_add_diff_item_id: String,
    pub separate_drop_diff_item_id: String,
}

impl From<RenameCandidate> for FfiRenameCandidate {
    fn from(v: RenameCandidate) -> Self {
        let rename_diff_item_id = format!(
            "tbl::{}::rename_col::{}->{}",
            v.table_key, v.old_column_name, v.new_column_name
        );
        let separate_add_diff_item_id =
            format!("tbl::{}::add_col::{}", v.table_key, v.new_column_name);
        let separate_drop_diff_item_id =
            format!("tbl::{}::drop_col::{}", v.table_key, v.old_column_name);
        Self {
            candidate_id: v.candidate_id,
            table_key: v.table_key,
            schema_name: v.schema_name,
            table_name: v.table_name,
            old_column_name: v.old_column_name,
            new_column_name: v.new_column_name,
            old_column_summary: v.old_column_summary,
            new_column_summary: v.new_column_summary,
            compatibility_score: v.compatibility_score,
            also_alters_definition: v.also_alters_definition,
            risk_level: v.risk_level.into(),
            affected_index_names: v.affected_index_names,
            rename_diff_item_id,
            separate_add_diff_item_id,
            separate_drop_diff_item_id,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiUncoveredDiffEntry {
    pub source_side: FfiCompareSide,
    pub table_key: Option<String>,
    pub category: String,
    pub name: String,
    pub reason: String,
}

impl From<UncoveredDiffEntry> for FfiUncoveredDiffEntry {
    fn from(v: UncoveredDiffEntry) -> Self {
        Self {
            source_side: v.source_side.into(),
            table_key: v.table_key,
            category: v.category,
            name: v.name,
            reason: v.reason,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSchemaDiff {
    pub desired_endpoint: FfiCompareEndpointIdentity,
    pub target_endpoint: FfiCompareEndpointIdentity,
    pub desired_display: FfiCompareEndpointDisplay,
    pub target_display: FfiCompareEndpointDisplay,
    pub desired_snapshot_id: String,
    pub target_snapshot_id: String,
    pub desired_snapshot_revision: u64,
    pub target_snapshot_revision: u64,
    pub desired_schema_digest: String,
    pub target_schema_digest: String,
    pub scope: FfiSnapshotScopeKind,
    pub additions: Vec<FfiSchemaDiffItem>,
    pub modifications: Vec<FfiSchemaDiffItem>,
    pub deletions: Vec<FfiSchemaDiffItem>,
    pub rename_candidates: Vec<FfiRenameCandidate>,
    pub unsupported_or_uncovered: Vec<FfiUncoveredDiffEntry>,
    pub permission_gaps: Vec<FfiSchemaPermissionGap>,
}

impl From<SchemaDiff> for FfiSchemaDiff {
    fn from(v: SchemaDiff) -> Self {
        Self {
            desired_endpoint: v.desired_endpoint.into(),
            target_endpoint: v.target_endpoint.into(),
            desired_display: v.desired_display.into(),
            target_display: v.target_display.into(),
            desired_snapshot_id: v.desired_snapshot_id,
            target_snapshot_id: v.target_snapshot_id,
            desired_snapshot_revision: v.desired_snapshot_revision,
            target_snapshot_revision: v.target_snapshot_revision,
            desired_schema_digest: v.desired_schema_digest,
            target_schema_digest: v.target_schema_digest,
            scope: v.scope.into(),
            additions: v.additions.into_iter().map(Into::into).collect(),
            modifications: v.modifications.into_iter().map(Into::into).collect(),
            deletions: v.deletions.into_iter().map(Into::into).collect(),
            rename_candidates: v.rename_candidates.into_iter().map(Into::into).collect(),
            unsupported_or_uncovered: v
                .unsupported_or_uncovered
                .into_iter()
                .map(Into::into)
                .collect(),
            permission_gaps: v.permission_gaps.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiPlanBindingMode {
    OnlineProfiles,
    OfflineSnapshots,
}

impl From<FfiPlanBindingMode> for PlanBindingMode {
    fn from(v: FfiPlanBindingMode) -> Self {
        match v {
            FfiPlanBindingMode::OnlineProfiles => Self::OnlineProfiles,
            FfiPlanBindingMode::OfflineSnapshots => Self::OfflineSnapshots,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiRenameDecisionEntry {
    pub candidate_id: String,
    pub decision: FfiRenameDecision,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiMigrationPlanRequest {
    pub binding_mode: FfiPlanBindingMode,
    pub selected_item_ids: Vec<String>,
    pub rename_decisions: Vec<FfiRenameDecisionEntry>,
    pub filter_metadata_only: bool,
    pub pg_index_concurrently: bool,
}

impl From<FfiMigrationPlanRequest> for MigrationPlanRequest {
    fn from(v: FfiMigrationPlanRequest) -> Self {
        let mut map = BTreeMap::new();
        for entry in v.rename_decisions {
            map.insert(entry.candidate_id, entry.decision.into());
        }
        Self {
            binding_mode: v.binding_mode.into(),
            selected_item_ids: v.selected_item_ids,
            rename_decisions: map,
            filter_metadata_only: v.filter_metadata_only,
            pg_index_concurrently: v.pg_index_concurrently,
        }
    }
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiPrecheckSeverity {
    Info,
    Warning,
    Critical,
}

impl From<PrecheckSeverity> for FfiPrecheckSeverity {
    fn from(v: PrecheckSeverity) -> Self {
        match v {
            PrecheckSeverity::Info => Self::Info,
            PrecheckSeverity::Warning => Self::Warning,
            PrecheckSeverity::Critical => Self::Critical,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiPrecheckItem {
    pub id: String,
    pub title: String,
    pub target_table: String,
    pub severity: FfiPrecheckSeverity,
    pub sql: String,
    pub expected_condition: String,
}

impl From<PrecheckItem> for FfiPrecheckItem {
    fn from(v: PrecheckItem) -> Self {
        Self {
            id: v.id,
            title: v.title,
            target_table: v.target_table,
            severity: v.severity.into(),
            sql: v.sql,
            expected_condition: v.expected_condition,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiMigrationStep {
    pub step_index: u32,
    pub phase_name: String,
    pub diff_item_id: String,
    pub table_key: String,
    pub object_name: String,
    pub summary: String,
    pub sql: String,
    pub risk_level: FfiSchemaRiskLevel,
    pub requires_non_tx: bool,
    pub risk_reason: Option<String>,
}

impl From<MigrationStep> for FfiMigrationStep {
    fn from(v: MigrationStep) -> Self {
        let phase_name = match v.phase {
            MigrationStepPhase::CreateTable => "CreateTable",
            MigrationStepPhase::DropIndex => "DropIndex",
            MigrationStepPhase::RenameColumn => "RenameColumn",
            MigrationStepPhase::AddColumn => "AddColumn",
            MigrationStepPhase::AlterColumn => "AlterColumn",
            MigrationStepPhase::AlterTableMeta => "AlterTableMeta",
            MigrationStepPhase::AddIndex => "AddIndex",
            MigrationStepPhase::DropColumn => "DropColumn",
            MigrationStepPhase::DropTable => "DropTable",
        }
        .to_owned();
        Self {
            step_index: v.step_index,
            phase_name,
            diff_item_id: v.diff_item_id,
            table_key: v.table_key,
            object_name: v.object_name,
            summary: v.summary,
            sql: v.sql,
            risk_level: v.risk_level.into(),
            requires_non_tx: v.requires_non_tx,
            risk_reason: v.risk_reason,
        }
    }
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiMigrationBundleMode {
    SingleSqlFile,
    DirectoryBundle,
    PrechecksOnly,
}

impl From<FfiMigrationBundleMode> for MigrationBundleMode {
    fn from(v: FfiMigrationBundleMode) -> Self {
        match v {
            FfiMigrationBundleMode::SingleSqlFile => Self::SingleSqlFile,
            FfiMigrationBundleMode::DirectoryBundle => Self::DirectoryBundle,
            FfiMigrationBundleMode::PrechecksOnly => Self::PrechecksOnly,
        }
    }
}

impl From<MigrationBundleMode> for FfiMigrationBundleMode {
    fn from(v: MigrationBundleMode) -> Self {
        match v {
            MigrationBundleMode::SingleSqlFile => Self::SingleSqlFile,
            MigrationBundleMode::DirectoryBundle => Self::DirectoryBundle,
            MigrationBundleMode::PrechecksOnly => Self::PrechecksOnly,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiMigrationPlan {
    pub plan_id: String,
    pub allowed_action: String,
    pub engine_kind: FfiEngineKind,
    pub overall_risk: FfiSchemaRiskLevel,
    pub transaction_notice: String,
    pub compatibility_warnings: Vec<String>,
    pub steps: Vec<FfiMigrationStep>,
    pub prechecks: Vec<FfiPrecheckItem>,
    pub unselected_items: Vec<String>,
    pub unresolved_renames: Vec<String>,
    pub uncovered_items: Vec<FfiUncoveredDiffEntry>,
    pub permission_gaps: Vec<FfiSchemaPermissionGap>,
    pub rendered_sql: String,
    pub rendered_sql_deterministic: String,
    pub rendered_prechecks_sql: String,
    pub created_at: String,
    pub persisted_to_local_store: bool,
    /// Lossless JSON passed into `export_migration_bundle` (supports memory-only Protected/ReadOnlyGuard plans).
    pub plan_json: String,
}

impl TryFrom<MigrationPlan> for FfiMigrationPlan {
    type Error = FfiError;

    fn try_from(v: MigrationPlan) -> Result<Self, Self::Error> {
        let rendered_prechecks_sql = tableray_runtime::CoreEngineFacade::render_prechecks_sql(&v);
        let plan_json = serde_json::to_string(&v).map_err(|err| {
            FfiError::from(EngineError::new(
                ErrorCategory::Internal,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!("序列化 MigrationPlan 失败：{err}"),
                "请重新生成迁移计划。",
            ))
        })?;
        Ok(Self {
            plan_id: v.plan_id,
            allowed_action: "export_only".to_owned(),
            engine_kind: v.engine_kind.into(),
            overall_risk: v.overall_risk.into(),
            transaction_notice: v.transaction_notice,
            compatibility_warnings: v.compatibility_warnings,
            steps: v.steps.into_iter().map(Into::into).collect(),
            prechecks: v.prechecks.into_iter().map(Into::into).collect(),
            unselected_items: v.unselected_items,
            unresolved_renames: v.unresolved_renames,
            uncovered_items: v.uncovered_items.into_iter().map(Into::into).collect(),
            permission_gaps: v.permission_gaps.into_iter().map(Into::into).collect(),
            rendered_sql: v.rendered_sql,
            rendered_sql_deterministic: v.rendered_sql_deterministic,
            rendered_prechecks_sql,
            created_at: v.created_at,
            persisted_to_local_store: v.persisted_to_local_store,
            plan_json,
        })
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiMigrationBundleReceipt {
    pub plan_id: String,
    pub bundle_mode: FfiMigrationBundleMode,
    pub output_path: String,
    pub written_files: Vec<String>,
    pub total_bytes: u64,
}

impl From<MigrationBundleReceipt> for FfiMigrationBundleReceipt {
    fn from(v: MigrationBundleReceipt) -> Self {
        Self {
            plan_id: v.plan_id,
            bundle_mode: v.bundle_mode.into(),
            output_path: v.output_path,
            written_files: v.written_files,
            total_bytes: v.total_bytes,
        }
    }
}

pub(crate) fn parse_snapshot_json(raw: &str) -> Result<DatabaseSchemaSnapshot, FfiError> {
    serde_json::from_str::<DatabaseSchemaSnapshot>(raw).map_err(|err| {
        FfiError::from(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!("解析结构快照 JSON 失败：{err}"),
            "请确认快照文件格式符合 DatabaseSchemaSnapshot v1 契约。",
        ))
    })
}

pub(crate) fn parse_migration_plan_json(raw: &str) -> Result<MigrationPlan, FfiError> {
    serde_json::from_str::<MigrationPlan>(raw).map_err(|err| {
        FfiError::from(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!("解析迁移计划 JSON 失败：{err}"),
            "请重新生成迁移计划后再导出。",
        ))
    })
}
