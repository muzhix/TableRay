use tableray_domain::{
    CheckConstraintSpec, ColumnDefaultKind, ColumnPosition, ColumnSchemaSpec, DdlApplyOutcome,
    DdlExecutionEligibility, DdlPlanStep, DdlStepTargetKind, DialectColumnMeta, DialectIndexMeta,
    DialectTableMeta, DraftAddColumn, DraftAddIndex, DraftAlterColumn, DraftAlterTable,
    DraftIndexKeyPart, ForeignKeySpec, IndexKeyPart, IndexKind, IndexSchemaSpec,
    IndexSortDirection, SchemaRiskLevel, SingleTableDdlPlan, TableSchemaDraft, TableSchemaSnapshot,
    TriggerSummary, UncoveredSchemaItem,
};

use crate::m3_types::{FfiExecutionReceiptRecord, FfiTaskJobRecord};
use crate::{FfiEngineKind, FfiObjectIdentity};

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiDialectTableMeta {
    MySql {
        engine: Option<String>,
        charset: Option<String>,
        collation: Option<String>,
        row_format: Option<String>,
        auto_increment: Option<u64>,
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

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiColumnDefaultKind {
    None,
    Null,
    Literal { value: String },
    Expression { value: String },
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiDialectColumnMeta {
    MySql {
        charset: Option<String>,
        collation: Option<String>,
        auto_increment: bool,
        on_update_expression: Option<String>,
        generation_expression: Option<String>,
        generation_kind: Option<String>,
        extra_raw: String,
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

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiColumnSchemaSpec {
    pub ordinal: u32,
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
    pub default_value: FfiColumnDefaultKind,
    pub is_primary_key: bool,
    pub comment: Option<String>,
    pub dialect_meta: FfiDialectColumnMeta,
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiIndexKind {
    Primary,
    Unique,
    Regular,
    Fulltext,
    Spatial,
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiIndexSortDirection {
    Asc,
    Desc,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiIndexKeyPart {
    pub ordinal: u32,
    pub column_name: Option<String>,
    pub expression: Option<String>,
    pub direction: FfiIndexSortDirection,
    pub prefix_length: Option<u32>,
    pub nulls_order: Option<String>,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiDialectIndexMeta {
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

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiIndexSchemaSpec {
    pub name: String,
    pub kind: FfiIndexKind,
    pub method: String,
    pub key_parts: Vec<FfiIndexKeyPart>,
    pub include_columns: Vec<String>,
    pub comment: Option<String>,
    pub dialect_meta: FfiDialectIndexMeta,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiForeignKeySpec {
    pub name: String,
    pub columns: Vec<String>,
    pub referenced_schema: Option<String>,
    pub referenced_table: String,
    pub referenced_columns: Vec<String>,
    pub on_update: String,
    pub on_delete: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiCheckConstraintSpec {
    pub name: String,
    pub expression: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiTriggerSummary {
    pub name: String,
    pub timing: String,
    pub event: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiUncoveredSchemaItem {
    pub category: String,
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiTableSchemaSnapshot {
    pub identity: FfiObjectIdentity,
    pub engine_kind: FfiEngineKind,
    pub server_version: String,
    pub snapshot_revision: u64,
    pub schema_digest: String,
    pub captured_at: String,
    pub comment: Option<String>,
    pub columns: Vec<FfiColumnSchemaSpec>,
    pub indexes: Vec<FfiIndexSchemaSpec>,
    pub foreign_keys: Vec<FfiForeignKeySpec>,
    pub check_constraints: Vec<FfiCheckConstraintSpec>,
    pub triggers: Vec<FfiTriggerSummary>,
    pub table_meta: FfiDialectTableMeta,
    pub raw_ddl: String,
    pub uncovered_items: Vec<FfiUncoveredSchemaItem>,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiColumnPosition {
    End,
    First,
    After { column_name: String },
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDraftAddColumn {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
    pub default_value: FfiColumnDefaultKind,
    pub auto_increment_or_identity: bool,
    pub charset: Option<String>,
    pub collation: Option<String>,
    pub comment: Option<String>,
    pub position: FfiColumnPosition,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDraftAlterColumn {
    pub original_name: String,
    pub new_name: String,
    pub data_type: String,
    pub nullable: bool,
    pub default_value: FfiColumnDefaultKind,
    pub charset: Option<String>,
    pub collation: Option<String>,
    pub comment: Option<String>,
    pub data_type_changed: bool,
    pub nullable_changed: bool,
    pub default_changed: bool,
    pub comment_changed: bool,
    pub charset_or_collation_changed: bool,
    pub preserve_auto_increment: bool,
    pub preserve_on_update: Option<String>,
    pub is_generated_column: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDraftIndexKeyPart {
    pub column_name: String,
    pub direction: FfiIndexSortDirection,
    pub prefix_length: Option<u32>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDraftAddIndex {
    pub name: String,
    pub kind: FfiIndexKind,
    pub method: String,
    pub key_parts: Vec<FfiDraftIndexKeyPart>,
    pub comment: Option<String>,
    pub concurrently: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDraftAlterTable {
    pub new_name: Option<String>,
    pub comment_changed: bool,
    pub comment: Option<String>,
    pub engine: Option<String>,
    pub charset: Option<String>,
    pub collation: Option<String>,
    pub convert_existing_columns: bool,
    pub row_format: Option<String>,
    pub auto_increment: Option<u64>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiTableSchemaDraft {
    pub target: FfiObjectIdentity,
    pub engine_kind: FfiEngineKind,
    pub base_snapshot_revision: u64,
    pub base_schema_digest: String,
    pub alter_table: Option<FfiDraftAlterTable>,
    pub add_columns: Vec<FfiDraftAddColumn>,
    pub alter_columns: Vec<FfiDraftAlterColumn>,
    pub drop_columns: Vec<String>,
    pub add_indexes: Vec<FfiDraftAddIndex>,
    pub drop_indexes: Vec<String>,
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiSchemaRiskLevel {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiDdlExecutionEligibility {
    DirectLowRisk,
    ConfirmRequired,
    BlockedByPolicy,
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum FfiDdlStepTargetKind {
    CreateTable,
    AlterTable,
    AddColumn,
    AlterColumn,
    DropColumn,
    AddIndex,
    DropIndex,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDdlPlanStep {
    pub step_index: u32,
    pub target_kind: FfiDdlStepTargetKind,
    pub target_name: String,
    pub summary: String,
    pub sql: String,
    pub risk_level: FfiSchemaRiskLevel,
    pub requires_confirmation: bool,
    pub requires_non_tx: bool,
    pub risk_reason: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSingleTableDdlPlan {
    pub plan_id: String,
    pub target: FfiObjectIdentity,
    pub post_apply_target: FfiObjectIdentity,
    pub engine_kind: FfiEngineKind,
    pub base_snapshot_revision: u64,
    pub base_schema_digest: String,
    pub eligibility: FfiDdlExecutionEligibility,
    pub overall_risk: FfiSchemaRiskLevel,
    pub transaction_notice: String,
    pub steps: Vec<FfiDdlPlanStep>,
    pub combined_sql: String,
    pub uncovered_warnings: Vec<String>,
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiDdlApplyOutcome {
    Succeeded {
        task: FfiTaskJobRecord,
        receipt: FfiExecutionReceiptRecord,
        refreshed_snapshot: FfiTableSchemaSnapshot,
    },
    Drifted {
        latest_snapshot: FfiTableSchemaSnapshot,
        reason: String,
    },
    Failed {
        task: FfiTaskJobRecord,
        receipt: FfiExecutionReceiptRecord,
        failed_step_index: u32,
        error_summary: String,
    },
    PendingVerification {
        task: FfiTaskJobRecord,
        verification_id: String,
        summary: String,
    },
}

// --- Conversions ---

impl From<DialectTableMeta> for FfiDialectTableMeta {
    fn from(v: DialectTableMeta) -> Self {
        match v {
            DialectTableMeta::MySql {
                engine,
                charset,
                collation,
                row_format,
                auto_increment,
                is_partitioned,
            } => Self::MySql {
                engine,
                charset,
                collation,
                row_format,
                auto_increment,
                is_partitioned,
            },
            DialectTableMeta::Postgres {
                tablespace,
                relkind,
                has_rls,
                is_partitioned,
            } => Self::Postgres {
                tablespace,
                relkind,
                has_rls,
                is_partitioned,
            },
            DialectTableMeta::Generic {
                storage_engine,
                summary,
            } => Self::Generic {
                storage_engine,
                summary,
            },
        }
    }
}

impl From<ColumnDefaultKind> for FfiColumnDefaultKind {
    fn from(v: ColumnDefaultKind) -> Self {
        match v {
            ColumnDefaultKind::None => Self::None,
            ColumnDefaultKind::Null => Self::Null,
            ColumnDefaultKind::Literal(value) => Self::Literal { value },
            ColumnDefaultKind::Expression(value) => Self::Expression { value },
        }
    }
}

impl From<FfiColumnDefaultKind> for ColumnDefaultKind {
    fn from(v: FfiColumnDefaultKind) -> Self {
        match v {
            FfiColumnDefaultKind::None => Self::None,
            FfiColumnDefaultKind::Null => Self::Null,
            FfiColumnDefaultKind::Literal { value } => Self::Literal(value),
            FfiColumnDefaultKind::Expression { value } => Self::Expression(value),
        }
    }
}

impl From<DialectColumnMeta> for FfiDialectColumnMeta {
    fn from(v: DialectColumnMeta) -> Self {
        match v {
            DialectColumnMeta::MySql {
                charset,
                collation,
                auto_increment,
                on_update_expression,
                generation_expression,
                generation_kind,
                extra_raw,
            } => Self::MySql {
                charset,
                collation,
                auto_increment,
                on_update_expression,
                generation_expression,
                generation_kind,
                extra_raw,
            },
            DialectColumnMeta::Postgres {
                collation,
                identity,
                generation_expression,
                storage,
            } => Self::Postgres {
                collation,
                identity,
                generation_expression,
                storage,
            },
            DialectColumnMeta::Generic {
                extra,
                generation_expression,
                generation_kind,
            } => Self::Generic {
                extra,
                generation_expression,
                generation_kind,
            },
        }
    }
}

impl From<ColumnSchemaSpec> for FfiColumnSchemaSpec {
    fn from(v: ColumnSchemaSpec) -> Self {
        Self {
            ordinal: v.ordinal,
            name: v.name,
            data_type: v.data_type,
            nullable: v.nullable,
            default_value: v.default_value.into(),
            is_primary_key: v.is_primary_key,
            comment: v.comment,
            dialect_meta: v.dialect_meta.into(),
        }
    }
}

impl From<IndexKind> for FfiIndexKind {
    fn from(v: IndexKind) -> Self {
        match v {
            IndexKind::Primary => Self::Primary,
            IndexKind::Unique => Self::Unique,
            IndexKind::Regular => Self::Regular,
            IndexKind::Fulltext => Self::Fulltext,
            IndexKind::Spatial => Self::Spatial,
        }
    }
}

impl From<FfiIndexKind> for IndexKind {
    fn from(v: FfiIndexKind) -> Self {
        match v {
            FfiIndexKind::Primary => Self::Primary,
            FfiIndexKind::Unique => Self::Unique,
            FfiIndexKind::Regular => Self::Regular,
            FfiIndexKind::Fulltext => Self::Fulltext,
            FfiIndexKind::Spatial => Self::Spatial,
        }
    }
}

impl From<IndexSortDirection> for FfiIndexSortDirection {
    fn from(v: IndexSortDirection) -> Self {
        match v {
            IndexSortDirection::Asc => Self::Asc,
            IndexSortDirection::Desc => Self::Desc,
        }
    }
}

impl From<FfiIndexSortDirection> for IndexSortDirection {
    fn from(v: FfiIndexSortDirection) -> Self {
        match v {
            FfiIndexSortDirection::Asc => Self::Asc,
            FfiIndexSortDirection::Desc => Self::Desc,
        }
    }
}

impl From<IndexKeyPart> for FfiIndexKeyPart {
    fn from(v: IndexKeyPart) -> Self {
        Self {
            ordinal: v.ordinal,
            column_name: v.column_name,
            expression: v.expression,
            direction: v.direction.into(),
            prefix_length: v.prefix_length,
            nulls_order: v.nulls_order,
        }
    }
}

impl From<DialectIndexMeta> for FfiDialectIndexMeta {
    fn from(v: DialectIndexMeta) -> Self {
        match v {
            DialectIndexMeta::MySql { is_visible } => Self::MySql { is_visible },
            DialectIndexMeta::Postgres {
                is_valid,
                partial_predicate,
                tablespace,
            } => Self::Postgres {
                is_valid,
                partial_predicate,
                tablespace,
            },
            DialectIndexMeta::Generic {
                is_unique,
                partial_predicate,
            } => Self::Generic {
                is_unique,
                partial_predicate,
            },
        }
    }
}

impl From<IndexSchemaSpec> for FfiIndexSchemaSpec {
    fn from(v: IndexSchemaSpec) -> Self {
        Self {
            name: v.name,
            kind: v.kind.into(),
            method: v.method,
            key_parts: v.key_parts.into_iter().map(Into::into).collect(),
            include_columns: v.include_columns,
            comment: v.comment,
            dialect_meta: v.dialect_meta.into(),
        }
    }
}

impl From<ForeignKeySpec> for FfiForeignKeySpec {
    fn from(v: ForeignKeySpec) -> Self {
        Self {
            name: v.name,
            columns: v.columns,
            referenced_schema: v.referenced_schema,
            referenced_table: v.referenced_table,
            referenced_columns: v.referenced_columns,
            on_update: v.on_update,
            on_delete: v.on_delete,
        }
    }
}

impl From<CheckConstraintSpec> for FfiCheckConstraintSpec {
    fn from(v: CheckConstraintSpec) -> Self {
        Self {
            name: v.name,
            expression: v.expression,
        }
    }
}

impl From<TriggerSummary> for FfiTriggerSummary {
    fn from(v: TriggerSummary) -> Self {
        Self {
            name: v.name,
            timing: v.timing,
            event: v.event,
        }
    }
}

impl From<UncoveredSchemaItem> for FfiUncoveredSchemaItem {
    fn from(v: UncoveredSchemaItem) -> Self {
        Self {
            category: v.category,
            name: v.name,
            reason: v.reason,
        }
    }
}

impl From<TableSchemaSnapshot> for FfiTableSchemaSnapshot {
    fn from(v: TableSchemaSnapshot) -> Self {
        Self {
            identity: v.identity.into(),
            engine_kind: v.engine_kind.into(),
            server_version: v.server_version,
            snapshot_revision: v.snapshot_revision,
            schema_digest: v.schema_digest,
            captured_at: v.captured_at,
            comment: v.comment,
            columns: v.columns.into_iter().map(Into::into).collect(),
            indexes: v.indexes.into_iter().map(Into::into).collect(),
            foreign_keys: v.foreign_keys.into_iter().map(Into::into).collect(),
            check_constraints: v.check_constraints.into_iter().map(Into::into).collect(),
            triggers: v.triggers.into_iter().map(Into::into).collect(),
            table_meta: v.table_meta.into(),
            raw_ddl: v.raw_ddl,
            uncovered_items: v.uncovered_items.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<FfiColumnPosition> for ColumnPosition {
    fn from(v: FfiColumnPosition) -> Self {
        match v {
            FfiColumnPosition::End => Self::End,
            FfiColumnPosition::First => Self::First,
            FfiColumnPosition::After { column_name } => Self::After(column_name),
        }
    }
}

impl From<FfiDraftAddColumn> for DraftAddColumn {
    fn from(v: FfiDraftAddColumn) -> Self {
        Self {
            name: v.name,
            data_type: v.data_type,
            nullable: v.nullable,
            default_value: v.default_value.into(),
            auto_increment_or_identity: v.auto_increment_or_identity,
            charset: v.charset,
            collation: v.collation,
            comment: v.comment,
            position: v.position.into(),
        }
    }
}

impl From<FfiDraftAlterColumn> for DraftAlterColumn {
    fn from(v: FfiDraftAlterColumn) -> Self {
        Self {
            original_name: v.original_name,
            new_name: v.new_name,
            data_type: v.data_type,
            nullable: v.nullable,
            default_value: v.default_value.into(),
            charset: v.charset,
            collation: v.collation,
            comment: v.comment,
            data_type_changed: v.data_type_changed,
            nullable_changed: v.nullable_changed,
            default_changed: v.default_changed,
            comment_changed: v.comment_changed,
            charset_or_collation_changed: v.charset_or_collation_changed,
            preserve_auto_increment: v.preserve_auto_increment,
            preserve_on_update: v.preserve_on_update,
            is_generated_column: v.is_generated_column,
        }
    }
}

impl From<FfiDraftIndexKeyPart> for DraftIndexKeyPart {
    fn from(v: FfiDraftIndexKeyPart) -> Self {
        Self {
            column_name: v.column_name,
            direction: v.direction.into(),
            prefix_length: v.prefix_length,
        }
    }
}

impl From<FfiDraftAddIndex> for DraftAddIndex {
    fn from(v: FfiDraftAddIndex) -> Self {
        Self {
            name: v.name,
            kind: v.kind.into(),
            method: v.method,
            key_parts: v.key_parts.into_iter().map(Into::into).collect(),
            comment: v.comment,
            concurrently: v.concurrently,
        }
    }
}

impl From<FfiDraftAlterTable> for DraftAlterTable {
    fn from(v: FfiDraftAlterTable) -> Self {
        Self {
            new_name: v.new_name,
            comment_changed: v.comment_changed,
            comment: v.comment,
            engine: v.engine,
            charset: v.charset,
            collation: v.collation,
            convert_existing_columns: v.convert_existing_columns,
            row_format: v.row_format,
            auto_increment: v.auto_increment,
        }
    }
}

impl From<FfiTableSchemaDraft> for TableSchemaDraft {
    fn from(v: FfiTableSchemaDraft) -> Self {
        Self {
            target: v.target.into(),
            engine_kind: v.engine_kind.into(),
            base_snapshot_revision: v.base_snapshot_revision,
            base_schema_digest: v.base_schema_digest,
            alter_table: v.alter_table.map(Into::into),
            add_columns: v.add_columns.into_iter().map(Into::into).collect(),
            alter_columns: v.alter_columns.into_iter().map(Into::into).collect(),
            drop_columns: v.drop_columns,
            add_indexes: v.add_indexes.into_iter().map(Into::into).collect(),
            drop_indexes: v.drop_indexes,
        }
    }
}

impl From<SchemaRiskLevel> for FfiSchemaRiskLevel {
    fn from(v: SchemaRiskLevel) -> Self {
        match v {
            SchemaRiskLevel::Low => Self::Low,
            SchemaRiskLevel::Medium => Self::Medium,
            SchemaRiskLevel::High => Self::High,
        }
    }
}

impl From<DdlExecutionEligibility> for FfiDdlExecutionEligibility {
    fn from(v: DdlExecutionEligibility) -> Self {
        match v {
            DdlExecutionEligibility::DirectLowRisk => Self::DirectLowRisk,
            DdlExecutionEligibility::ConfirmRequired => Self::ConfirmRequired,
            DdlExecutionEligibility::BlockedByPolicy => Self::BlockedByPolicy,
        }
    }
}

impl From<DdlStepTargetKind> for FfiDdlStepTargetKind {
    fn from(v: DdlStepTargetKind) -> Self {
        match v {
            DdlStepTargetKind::CreateTable => Self::CreateTable,
            DdlStepTargetKind::AlterTable => Self::AlterTable,
            DdlStepTargetKind::AddColumn => Self::AddColumn,
            DdlStepTargetKind::AlterColumn => Self::AlterColumn,
            DdlStepTargetKind::DropColumn => Self::DropColumn,
            DdlStepTargetKind::AddIndex => Self::AddIndex,
            DdlStepTargetKind::DropIndex => Self::DropIndex,
        }
    }
}

impl From<DdlPlanStep> for FfiDdlPlanStep {
    fn from(v: DdlPlanStep) -> Self {
        Self {
            step_index: v.step_index,
            target_kind: v.target_kind.into(),
            target_name: v.target_name,
            summary: v.summary,
            sql: v.sql,
            risk_level: v.risk_level.into(),
            requires_confirmation: v.requires_confirmation,
            requires_non_tx: v.requires_non_tx,
            risk_reason: v.risk_reason,
        }
    }
}

impl From<SingleTableDdlPlan> for FfiSingleTableDdlPlan {
    fn from(v: SingleTableDdlPlan) -> Self {
        Self {
            plan_id: v.plan_id,
            target: v.target.into(),
            post_apply_target: v.post_apply_target.into(),
            engine_kind: v.engine_kind.into(),
            base_snapshot_revision: v.base_snapshot_revision,
            base_schema_digest: v.base_schema_digest,
            eligibility: v.eligibility.into(),
            overall_risk: v.overall_risk.into(),
            transaction_notice: v.transaction_notice,
            steps: v.steps.into_iter().map(Into::into).collect(),
            combined_sql: v.combined_sql,
            uncovered_warnings: v.uncovered_warnings,
        }
    }
}

impl From<DdlApplyOutcome> for FfiDdlApplyOutcome {
    fn from(v: DdlApplyOutcome) -> Self {
        match v {
            DdlApplyOutcome::Succeeded {
                task,
                receipt,
                refreshed_snapshot,
            } => Self::Succeeded {
                task: task.into(),
                receipt: receipt.into(),
                refreshed_snapshot: refreshed_snapshot.into(),
            },
            DdlApplyOutcome::Drifted {
                latest_snapshot,
                reason,
            } => Self::Drifted {
                latest_snapshot: latest_snapshot.into(),
                reason,
            },
            DdlApplyOutcome::Failed {
                task,
                receipt,
                failed_step_index,
                error_summary,
            } => Self::Failed {
                task: task.into(),
                receipt: receipt.into(),
                failed_step_index,
                error_summary,
            },
            DdlApplyOutcome::PendingVerification {
                task,
                verification_id,
                summary,
            } => Self::PendingVerification {
                task: task.into(),
                verification_id,
                summary,
            },
        }
    }
}
