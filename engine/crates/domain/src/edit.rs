use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

use crate::{ColumnMeta, EngineError, NamedTypedValue, ObjectIdentity, RowIdentity, TypedValue};

/// Hard cap on rows per single GUI commit batch (`blueprint.md §6.2`, `dev-landing.md §5.4`).
pub const MAX_ROWS_PER_COMMIT_BATCH: usize = 200;

/// Column-level editing policy enforcing `blueprint.md §6.1` safety boundaries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColumnEditMode {
    /// Editable inline (and supports `NULL` when nullable or `DbDefault` on insert).
    Editable,
    /// Binary / geometry / unknown OID types: inline text editing is forbidden;
    /// only explicit `NULL` is allowed when the column is nullable.
    NullOnlyWhenNullable { reason: String },
    /// Primary key (on existing rows), generated column, or missing write privilege.
    ReadOnly { reason: String },
}

/// Structural and editability metadata for a single table column.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnEditInfo {
    pub meta: ColumnMeta,
    pub is_primary_key: bool,
    pub is_generated: bool,
    pub is_auto_increment_or_identity: bool,
    pub has_default: bool,
    pub edit_mode: ColumnEditMode,
}

/// Table-level editability capability probed from live metadata (`M3-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableEditCapability {
    pub target: ObjectIdentity,
    pub schema_digest: String,
    pub editable: bool,
    pub read_only_reason: Option<String>,
    pub primary_key_columns: Vec<String>,
    pub columns: Vec<ColumnEditInfo>,
}

/// Computes a deterministic canonical fingerprint for table editability metadata so schema drift
/// between browsing and committing invalidates stale edit drafts.
#[must_use]
pub fn compute_table_schema_digest(
    target: &ObjectIdentity,
    primary_key_columns: &[String],
    columns: &[ColumnEditInfo],
) -> String {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x8422_2325_cbf2_9ce4;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            h1 ^= u64::from(b);
            h1 = h1.wrapping_mul(0x0000_0100_0000_01b3);
            h2 = h2.wrapping_mul(0x0000_0100_0000_01b3) ^ u64::from(b);
        }
        h1 ^= 0xff;
        h2 ^= 0xfe;
    };

    feed(target.database.as_bytes());
    if let Some(schema) = &target.schema {
        feed(schema.as_bytes());
    }
    feed(target.object_name.as_bytes());
    for pk in primary_key_columns {
        feed(pk.as_bytes());
    }
    for col in columns {
        feed(col.meta.name.as_bytes());
        feed(col.meta.dialect_type.as_bytes());
        feed(&[
            u8::from(col.meta.nullable),
            u8::from(col.is_primary_key),
            u8::from(col.is_generated),
            u8::from(col.is_auto_increment_or_identity),
            u8::from(col.has_default),
        ]);
        match &col.edit_mode {
            ColumnEditMode::Editable => feed(b"E"),
            ColumnEditMode::NullOnlyWhenNullable { .. } => feed(b"N"),
            ColumnEditMode::ReadOnly { .. } => feed(b"R"),
        }
    }

    format!("{h1:016x}{h2:016x}")
}

/// Kind of row-level change in a `RowChangePlan`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RowChangeKind {
    Insert,
    Update,
    Delete,
}

/// Draft for inserting a new row (`TypedValue::DbDefault` explicitly requests column default).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowInsertDraft {
    pub client_row_key: String,
    pub cells: Vec<NamedTypedValue>,
}

/// Draft for updating an existing row, carrying all loaded non-generated baseline cells for ADR-0001.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowUpdateDraft {
    pub row_identity: RowIdentity,
    pub loaded_original_cells: Vec<NamedTypedValue>,
    pub changed_cells: Vec<NamedTypedValue>,
}

/// Draft for deleting an existing row, carrying all loaded non-generated baseline cells for ADR-0001.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowDeleteDraft {
    pub row_identity: RowIdentity,
    pub loaded_original_cells: Vec<NamedTypedValue>,
}

/// Complete client-staged edit draft submitted for lock-free plan preparation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditDraftSubmission {
    pub target: ObjectIdentity,
    pub base_schema_digest: String,
    pub inserts: Vec<RowInsertDraft>,
    pub updates: Vec<RowUpdateDraft>,
    pub deletes: Vec<RowDeleteDraft>,
}

/// Single deterministic execution step inside a frozen `RowChangePlan`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RowPlanStep {
    Insert(RowInsertDraft),
    Update(RowUpdateDraft),
    Delete(RowDeleteDraft),
}

/// Immutable, target-bound row change plan persisted before execution (`blueprint.md §6.1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowChangePlan {
    pub plan_id: String,
    pub target: ObjectIdentity,
    pub base_schema_digest: String,
    pub steps: Vec<RowPlanStep>,
    pub insert_count: u32,
    pub update_count: u32,
    pub delete_count: u32,
    pub changed_cell_count: u32,
    pub preview_sql: Vec<String>,
    #[serde(default)]
    pub readable_preview_sql: Vec<String>,
    pub requires_protected_confirmation: bool,
    pub protected_target_label: String,
    pub unacknowledged_db_verifications: Vec<String>,
    pub created_at: String,
}

/// Explicit approval payload passed when applying a prepared plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteApproval {
    pub expected_config_revision: u64,
    pub protected_confirmation_text: Option<String>,
    pub acknowledged_db_verifications: Vec<String>,
    #[serde(default)]
    pub risk_confirmed: bool,
}

/// Conflict classification returned by ADR-0001 whole-row verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ConflictKind {
    ValueChanged,
    RowAlreadyDeleted,
}

/// Three-value concurrency conflict record (`original`, `current`, `intended`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictRecord {
    pub row_identity: RowIdentity,
    pub column_name: String,
    pub kind: ConflictKind,
    pub original_value: TypedValue,
    pub current_value: TypedValue,
    pub intended_value: Option<TypedValue>,
}

/// Terminal outcome of `apply_row_changes`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum RowApplyOutcome {
    Committed {
        task_id: String,
        receipt_id: String,
        inserted: u64,
        updated: u64,
        deleted: u64,
    },
    CommittedReadbackFailed {
        task_id: String,
        receipt_id: String,
        inserted: u64,
        updated: u64,
        deleted: u64,
        readback_error: EngineError,
    },
    Conflict {
        task_id: String,
        receipt_id: String,
        conflicts: Vec<ConflictRecord>,
    },
    PendingVerification {
        task_id: String,
        receipt_id: String,
        verification_id: String,
        error: EngineError,
    },
}

/// Deterministic total ordering on `TypedValue` used to sort primary keys ascending before locking
/// rows with `SELECT ... FOR UPDATE`, preventing cross-transaction deadlock cycles.
#[must_use]
pub fn compare_typed_value_for_sort(lhs: &TypedValue, rhs: &TypedValue) -> Ordering {
    let rank = |v: &TypedValue| -> u8 {
        match v {
            TypedValue::Null => 0,
            TypedValue::DbDefault => 1,
            TypedValue::EmptyString => 2,
            TypedValue::Int64(_) | TypedValue::UInt64(_) => 3,
            TypedValue::Decimal { .. } => 4,
            TypedValue::Text(_) => 5,
            TypedValue::Temporal { .. } => 6,
            TypedValue::Blob { .. } => 7,
            TypedValue::Unknown { .. } => 8,
            TypedValue::Unloaded { .. } => 9,
        }
    };

    let r_cmp = rank(lhs).cmp(&rank(rhs));
    if r_cmp != Ordering::Equal {
        return r_cmp;
    }

    match (lhs, rhs) {
        (TypedValue::Int64(a), TypedValue::Int64(b)) => a.cmp(b),
        (TypedValue::UInt64(a), TypedValue::UInt64(b)) => a.cmp(b),
        (TypedValue::Int64(a), TypedValue::UInt64(b)) => {
            if *a < 0 {
                Ordering::Less
            } else {
                (*a as u64).cmp(b)
            }
        }
        (TypedValue::UInt64(a), TypedValue::Int64(b)) => {
            if *b < 0 {
                Ordering::Greater
            } else {
                a.cmp(&(*b as u64))
            }
        }
        (TypedValue::Decimal { raw: a, .. }, TypedValue::Decimal { raw: b, .. }) => a.cmp(b),
        (TypedValue::Text(a), TypedValue::Text(b)) => a.cmp(b),
        (TypedValue::Temporal { raw: a, .. }, TypedValue::Temporal { raw: b, .. }) => a.cmp(b),
        (TypedValue::Blob { bytes: a, .. }, TypedValue::Blob { bytes: b, .. }) => a.cmp(b),
        (TypedValue::Unknown { raw_bytes: a, .. }, TypedValue::Unknown { raw_bytes: b, .. }) => {
            a.cmp(b)
        }
        (
            TypedValue::Unloaded {
                byte_len: a,
                preview: pa,
            },
            TypedValue::Unloaded {
                byte_len: b,
                preview: pb,
            },
        ) => a.cmp(b).then_with(|| pa.cmp(pb)),
        _ => Ordering::Equal,
    }
}

/// Deterministic ascending comparison of two `RowIdentity` primary-key tuples.
#[must_use]
pub fn compare_row_identity(lhs: &RowIdentity, rhs: &RowIdentity) -> Ordering {
    for (a, b) in lhs.pk_values.iter().zip(rhs.pk_values.iter()) {
        let name_cmp = a.column_name.cmp(&b.column_name);
        if name_cmp != Ordering::Equal {
            return name_cmp;
        }
        let val_cmp = compare_typed_value_for_sort(&a.value, &b.value);
        if val_cmp != Ordering::Equal {
            return val_cmp;
        }
    }
    lhs.pk_values.len().cmp(&rhs.pk_values.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ConnectionId, ObjectType};

    fn sample_target() -> ObjectIdentity {
        ObjectIdentity {
            connection_id: ConnectionId("conn_test".to_owned()),
            config_revision: 1,
            account_context: "root@127.0.0.1".to_owned(),
            database: "sales".to_owned(),
            schema: None,
            object_type: ObjectType::Table,
            object_name: "orders".to_owned(),
        }
    }

    #[test]
    fn row_identity_sorts_numerically_by_primary_key() {
        let mk = |id: i64| RowIdentity {
            target: sample_target(),
            pk_values: vec![NamedTypedValue {
                column_name: "id".to_owned(),
                value: TypedValue::Int64(id),
            }],
        };
        let mut ids = vec![mk(100), mk(2), mk(20), mk(-5)];
        ids.sort_by(compare_row_identity);
        let ordered: Vec<i64> = ids
            .into_iter()
            .map(|r| match r.pk_values[0].value {
                TypedValue::Int64(v) => v,
                _ => panic!("expected Int64"),
            })
            .collect();
        assert_eq!(ordered, vec![-5, 2, 20, 100]);
    }

    #[test]
    fn schema_digest_changes_on_column_drift() {
        let target = sample_target();
        let col_a = ColumnEditInfo {
            meta: ColumnMeta {
                ordinal: 0,
                name: "id".to_owned(),
                dialect_type: "bigint".to_owned(),
                nullable: false,
            },
            is_primary_key: true,
            is_generated: false,
            is_auto_increment_or_identity: true,
            has_default: false,
            edit_mode: ColumnEditMode::ReadOnly {
                reason: "PK".to_owned(),
            },
        };
        let mut col_b = col_a.clone();
        col_b.meta.nullable = true;

        let d1 = compute_table_schema_digest(&target, &["id".to_owned()], &[col_a]);
        let d2 = compute_table_schema_digest(&target, &["id".to_owned()], &[col_b]);
        assert_ne!(d1, d2);
        assert_eq!(d1.len(), 32);
    }
}
