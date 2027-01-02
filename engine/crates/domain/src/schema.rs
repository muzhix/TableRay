use serde::{Deserialize, Serialize};

use crate::{EngineKind, ExecutionReceiptRecord, ObjectIdentity, TaskJobRecord};

/// Full single-table schema snapshot bound to an `ObjectIdentity` and deterministic digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableSchemaSnapshot {
    pub identity: ObjectIdentity,
    #[serde(alias = "dialect")]
    pub engine_kind: EngineKind,
    #[serde(alias = "dialect_version")]
    pub server_version: String,
    pub snapshot_revision: u64,
    pub schema_digest: String,
    pub captured_at: String,
    pub comment: Option<String>,
    pub columns: Vec<ColumnSchemaSpec>,
    pub indexes: Vec<IndexSchemaSpec>,
    pub foreign_keys: Vec<ForeignKeySpec>,
    pub check_constraints: Vec<CheckConstraintSpec>,
    pub triggers: Vec<TriggerSummary>,
    pub table_meta: DialectTableMeta,
    pub raw_ddl: String,
    pub uncovered_items: Vec<UncoveredSchemaItem>,
}

/// Strongly-typed dialect-specific table attributes (`dev-landing.md §8.5`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DialectTableMeta {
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

/// Explicit distinction between no default, SQL `NULL`, literal default, and expression default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColumnDefaultKind {
    None,
    Null,
    Literal(String),
    Expression(String),
}

/// Full column definition captured from catalog metadata (`COLUMNS.COLUMN_TYPE` / `format_type`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnSchemaSpec {
    pub ordinal: u32,
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
    pub default_value: ColumnDefaultKind,
    pub is_primary_key: bool,
    pub comment: Option<String>,
    pub dialect_meta: DialectColumnMeta,
}

/// Strongly-typed dialect-specific column attributes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DialectColumnMeta {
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

/// Index classification across MySQL 8.4 and PostgreSQL 17.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IndexKind {
    Primary,
    Unique,
    Regular,
    Fulltext,
    Spatial,
}

/// Key part sort ordering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IndexSortDirection {
    Asc,
    Desc,
}

/// Single ordered key entry inside an index definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexKeyPart {
    pub ordinal: u32,
    pub column_name: Option<String>,
    pub expression: Option<String>,
    pub direction: IndexSortDirection,
    pub prefix_length: Option<u32>,
    pub nulls_order: Option<String>,
}

/// Complete index definition captured from `STATISTICS` / `pg_index`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexSchemaSpec {
    pub name: String,
    pub kind: IndexKind,
    pub method: String,
    pub key_parts: Vec<IndexKeyPart>,
    pub include_columns: Vec<String>,
    pub comment: Option<String>,
    pub dialect_meta: DialectIndexMeta,
}

/// Strongly-typed dialect-specific index attributes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DialectIndexMeta {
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

/// Read-only foreign key reference metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForeignKeySpec {
    pub name: String,
    pub columns: Vec<String>,
    pub referenced_schema: Option<String>,
    pub referenced_table: String,
    pub referenced_columns: Vec<String>,
    pub on_update: String,
    pub on_delete: String,
}

/// Read-only CHECK constraint metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckConstraintSpec {
    pub name: String,
    pub expression: String,
}

/// Read-only trigger summary metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerSummary {
    pub name: String,
    pub timing: String,
    pub event: String,
}

/// Explicitly surfaced uncovered schema property (`blueprint.md §7.1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UncoveredSchemaItem {
    pub category: String,
    pub name: String,
    pub reason: String,
}

/// Column placement position when adding a column (MySQL supports `FIRST` / `AFTER`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColumnPosition {
    End,
    First,
    After(String),
}

/// Draft specification for adding a new column.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftAddColumn {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
    pub default_value: ColumnDefaultKind,
    pub auto_increment_or_identity: bool,
    pub charset: Option<String>,
    pub collation: Option<String>,
    pub comment: Option<String>,
    pub position: ColumnPosition,
}

/// Draft specification for altering an existing column (risk-tiered in-place execution).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftAlterColumn {
    pub original_name: String,
    pub new_name: String,
    pub data_type: String,
    pub nullable: bool,
    pub default_value: ColumnDefaultKind,
    pub charset: Option<String>,
    pub collation: Option<String>,
    pub comment: Option<String>,
    /// Explicit per-field diff flags so risk grading and PG/MySQL SQL generation are exact.
    pub data_type_changed: bool,
    pub nullable_changed: bool,
    pub default_changed: bool,
    pub comment_changed: bool,
    #[serde(default)]
    pub charset_or_collation_changed: bool,
    /// Preserved MySQL column attributes so `MODIFY/CHANGE COLUMN` never drops them (fixes A7).
    pub preserve_auto_increment: bool,
    pub preserve_on_update: Option<String>,
    pub is_generated_column: bool,
}

/// Draft key part for adding an index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftIndexKeyPart {
    pub column_name: String,
    pub direction: IndexSortDirection,
    pub prefix_length: Option<u32>,
}

/// Draft specification for adding a new index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftAddIndex {
    pub name: String,
    pub kind: IndexKind,
    pub method: String,
    pub key_parts: Vec<DraftIndexKeyPart>,
    pub comment: Option<String>,
    pub concurrently: bool,
}

/// Draft specification for altering table-level properties (`MySQL 8.4` & `PostgreSQL 17`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftAlterTable {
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

impl DraftAlterTable {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.new_name.is_none()
            && !self.comment_changed
            && self.engine.is_none()
            && self.charset.is_none()
            && self.collation.is_none()
            && self.row_format.is_none()
            && self.auto_increment.is_none()
    }
}

/// Local memory-only single-table schema draft shared across `结构` & `索引` subviews.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableSchemaDraft {
    pub target: ObjectIdentity,
    #[serde(alias = "dialect")]
    pub engine_kind: EngineKind,
    pub base_snapshot_revision: u64,
    pub base_schema_digest: String,
    pub alter_table: Option<DraftAlterTable>,
    pub add_columns: Vec<DraftAddColumn>,
    pub alter_columns: Vec<DraftAlterColumn>,
    pub drop_columns: Vec<String>,
    pub add_indexes: Vec<DraftAddIndex>,
    pub drop_indexes: Vec<String>,
}

/// Risk level for a DDL change step (`blueprint.md §7.1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SchemaRiskLevel {
    Low,
    Medium,
    High,
}

/// Risk-tiered in-place DDL execution eligibility (`blueprint.md §7.2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DdlExecutionEligibility {
    DirectLowRisk,
    ConfirmRequired,
    BlockedByPolicy,
}

/// Sentinel `base_schema_digest` used by `CreateTable` plans (table must not exist prior to apply).
pub const CREATE_TABLE_BASE_DIGEST: &str = "__create_table__";

/// Draft column specification for creating a new simple table (`blueprint.md §7.2`, `M4-03`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftCreateColumn {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
    pub is_primary_key: bool,
    pub auto_increment_or_identity: bool,
    pub default_value: ColumnDefaultKind,
    pub comment: Option<String>,
}

/// Draft specification for creating a new simple table (`MySQL 8.4` & `PostgreSQL 17`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateTableDraft {
    pub target: ObjectIdentity,
    #[serde(alias = "dialect")]
    pub engine_kind: EngineKind,
    pub comment: Option<String>,
    pub engine: Option<String>,
    pub charset: Option<String>,
    pub collation: Option<String>,
    pub columns: Vec<DraftCreateColumn>,
}

/// Target operation category for a single DDL plan step (enables UI locate & single-step revert).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DdlStepTargetKind {
    CreateTable,
    AlterTable,
    AddColumn,
    AlterColumn,
    DropColumn,
    AddIndex,
    DropIndex,
}

/// Single deterministic DDL statement step inside a `SingleTableDdlPlan`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DdlPlanStep {
    pub step_index: u32,
    pub target_kind: DdlStepTargetKind,
    pub target_name: String,
    pub summary: String,
    pub sql: String,
    pub risk_level: SchemaRiskLevel,
    pub requires_confirmation: bool,
    #[serde(default)]
    pub requires_non_tx: bool,
    pub risk_reason: Option<String>,
}

/// Immutable, identity-bound single-table DDL change plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SingleTableDdlPlan {
    pub plan_id: String,
    pub target: ObjectIdentity,
    pub post_apply_target: ObjectIdentity,
    #[serde(alias = "dialect")]
    pub engine_kind: EngineKind,
    pub base_snapshot_revision: u64,
    pub base_schema_digest: String,
    pub eligibility: DdlExecutionEligibility,
    pub overall_risk: SchemaRiskLevel,
    pub transaction_notice: String,
    pub steps: Vec<DdlPlanStep>,
    pub combined_sql: String,
    pub uncovered_warnings: Vec<String>,
}

/// Outcome of executing an approved whitelist `SingleTableDdlPlan`.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DdlApplyOutcome {
    Succeeded {
        task: TaskJobRecord,
        receipt: ExecutionReceiptRecord,
        refreshed_snapshot: TableSchemaSnapshot,
    },
    Drifted {
        latest_snapshot: TableSchemaSnapshot,
        reason: String,
    },
    Failed {
        task: TaskJobRecord,
        receipt: ExecutionReceiptRecord,
        failed_step_index: u32,
        error_summary: String,
    },
    PendingVerification {
        task: TaskJobRecord,
        verification_id: String,
        summary: String,
    },
}

/// Computes a deterministic 32-hex-character digest of a table's structural skeleton
/// (columns, indexes, foreign keys, check constraints, table comment, and structural table meta)
/// for drift checks. Intentionally ignores runtime `auto_increment` counters (`blueprint.md §7.2`).
#[must_use]
pub fn compute_schema_snapshot_digest(
    identity: &ObjectIdentity,
    columns: &[ColumnSchemaSpec],
    indexes: &[IndexSchemaSpec],
    foreign_keys: &[ForeignKeySpec],
    check_constraints: &[CheckConstraintSpec],
    comment: Option<&str>,
    table_meta: &DialectTableMeta,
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

    feed(identity.database.as_bytes());
    if let Some(s) = &identity.schema {
        feed(s.as_bytes());
    }
    feed(identity.object_name.as_bytes());
    if let Some(c) = comment {
        feed(c.as_bytes());
    }
    match table_meta {
        DialectTableMeta::MySql {
            engine,
            charset,
            collation,
            row_format,
            ..
        } => {
            feed(b"META:MYSQL");
            if let Some(v) = engine {
                feed(v.as_bytes());
            }
            if let Some(v) = charset {
                feed(v.as_bytes());
            }
            if let Some(v) = collation {
                feed(v.as_bytes());
            }
            if let Some(v) = row_format {
                feed(v.as_bytes());
            }
        }
        DialectTableMeta::Postgres {
            tablespace,
            relkind,
            has_rls,
            is_partitioned,
        } => {
            feed(b"META:PG");
            if let Some(v) = tablespace {
                feed(v.as_bytes());
            }
            feed(relkind.as_bytes());
            feed(&[u8::from(*has_rls), u8::from(*is_partitioned)]);
        }
        DialectTableMeta::Generic {
            storage_engine,
            summary,
        } => {
            feed(b"META:GENERIC");
            if let Some(v) = storage_engine {
                feed(v.as_bytes());
            }
            if let Some(v) = summary {
                feed(v.as_bytes());
            }
        }
    }

    for col in columns {
        feed(b"COL");
        feed(col.name.as_bytes());
        feed(col.data_type.as_bytes());
        feed(&[u8::from(col.nullable), u8::from(col.is_primary_key)]);
        match &col.default_value {
            ColumnDefaultKind::None => feed(b"DEF:NONE"),
            ColumnDefaultKind::Null => feed(b"DEF:NULL"),
            ColumnDefaultKind::Literal(v) => {
                feed(b"DEF:LIT");
                feed(v.as_bytes());
            }
            ColumnDefaultKind::Expression(v) => {
                feed(b"DEF:EXPR");
                feed(v.as_bytes());
            }
        }
        if let Some(c) = &col.comment {
            feed(c.as_bytes());
        }
    }

    for idx in indexes {
        feed(b"IDX");
        feed(idx.name.as_bytes());
        feed(idx.method.as_bytes());
        feed(&[idx.kind as u8]);
        for kp in &idx.key_parts {
            if let Some(c) = &kp.column_name {
                feed(c.as_bytes());
            }
            if let Some(e) = &kp.expression {
                feed(e.as_bytes());
            }
            feed(&[kp.direction as u8]);
            if let Some(p) = kp.prefix_length {
                feed(&p.to_le_bytes());
            }
        }
        if let Some(c) = &idx.comment {
            feed(c.as_bytes());
        }
    }

    for fk in foreign_keys {
        feed(b"FK");
        feed(fk.name.as_bytes());
        feed(fk.referenced_table.as_bytes());
        for c in &fk.columns {
            feed(c.as_bytes());
        }
    }

    for chk in check_constraints {
        feed(b"CHK");
        feed(chk.name.as_bytes());
        feed(chk.expression.as_bytes());
    }

    format!("{h1:016x}{h2:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ConnectionId, ObjectType};

    #[test]
    fn schema_snapshot_digest_detects_column_or_index_change() {
        let identity = ObjectIdentity {
            connection_id: ConnectionId("conn_1".to_owned()),
            config_revision: 1,
            account_context: "root".to_owned(),
            database: "sales_dev".to_owned(),
            schema: None,
            object_type: ObjectType::Table,
            object_name: "orders".to_owned(),
        };
        let col = ColumnSchemaSpec {
            ordinal: 0,
            name: "id".to_owned(),
            data_type: "bigint unsigned".to_owned(),
            nullable: false,
            default_value: ColumnDefaultKind::None,
            is_primary_key: true,
            comment: None,
            dialect_meta: DialectColumnMeta::MySql {
                charset: None,
                collation: None,
                auto_increment: true,
                on_update_expression: None,
                generation_expression: None,
                generation_kind: None,
                extra_raw: "auto_increment".to_owned(),
            },
        };
        let meta = DialectTableMeta::MySql {
            engine: Some("InnoDB".to_owned()),
            charset: Some("utf8mb4".to_owned()),
            collation: Some("utf8mb4_0900_ai_ci".to_owned()),
            row_format: Some("Dynamic".to_owned()),
            auto_increment: Some(1),
            is_partitioned: false,
        };
        let d1 = compute_schema_snapshot_digest(
            &identity,
            std::slice::from_ref(&col),
            &[],
            &[],
            &[],
            None,
            &meta,
        );
        let idx = IndexSchemaSpec {
            name: "idx_orders_id".to_owned(),
            kind: IndexKind::Regular,
            method: "BTREE".to_owned(),
            key_parts: vec![IndexKeyPart {
                ordinal: 0,
                column_name: Some("id".to_owned()),
                expression: None,
                direction: IndexSortDirection::Asc,
                prefix_length: None,
                nulls_order: None,
            }],
            include_columns: Vec::new(),
            comment: None,
            dialect_meta: DialectIndexMeta::MySql { is_visible: true },
        };
        let d2 = compute_schema_snapshot_digest(&identity, &[col], &[idx], &[], &[], None, &meta);
        assert_ne!(d1, d2);
        assert_eq!(d1.len(), 32);
    }
}
