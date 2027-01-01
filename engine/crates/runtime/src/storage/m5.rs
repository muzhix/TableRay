use rusqlite::{OptionalExtension, params};
use tableray_domain::{
    DatabaseSchemaSnapshot, Dialect, EngineError, ExecutionPhase, MigrationPlan,
};

use super::{LocalStore, storage_err};

impl LocalStore {
    /// Persists a `DatabaseSchemaSnapshot` into `schema_snapshots`.
    /// Callers MUST enforce the `Protected`/`ReadOnlyGuard` non-persistence gate before invoking.
    pub fn save_database_schema_snapshot(
        &self,
        snapshot: &DatabaseSchemaSnapshot,
    ) -> Result<(), EngineError> {
        let snap = snapshot.clone();
        self.exec_sync(move |conn| {
            let dialect_str = match snap.endpoint.dialect {
                Dialect::MySql84 => "mysql84",
                Dialect::Postgres17 => "postgres17",
            };
            let payload_json = serde_json::to_string(&snap).map_err(|err| {
                storage_err(
                    ExecutionPhase::Prepare,
                    format!("Failed to serialize DatabaseSchemaSnapshot: {err}"),
                )
            })?;
            conn.execute(
                "INSERT OR REPLACE INTO schema_snapshots (
                    snapshot_id, connection_id, config_revision, account_context,
                    database_name, schema_name, dialect, dialect_version,
                    snapshot_revision, schema_digest, payload_json, captured_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    snap.snapshot_id,
                    snap.endpoint.connection_id.0,
                    snap.endpoint.config_revision as i64,
                    snap.endpoint.account_context,
                    snap.endpoint.database,
                    snap.endpoint.schema,
                    dialect_str,
                    snap.endpoint.dialect_version,
                    snap.snapshot_revision as i64,
                    snap.schema_digest,
                    payload_json,
                    snap.captured_at,
                ],
            )
            .map_err(|err| {
                storage_err(
                    ExecutionPhase::Execute,
                    format!("Failed to save schema_snapshot: {err}"),
                )
            })?;
            Ok(())
        })
    }

    /// Persists an immutable `MigrationPlan` into `change_plans(plan_kind='migration')`.
    /// Callers MUST enforce the `Protected`/`ReadOnlyGuard` non-persistence gate before invoking.
    pub fn save_migration_plan(&self, plan: &MigrationPlan) -> Result<(), EngineError> {
        let plan = plan.clone();
        self.exec_sync(move |conn| {
            let target_identity_json =
                serde_json::to_string(&plan.target_endpoint).map_err(|err| {
                    storage_err(
                        ExecutionPhase::Prepare,
                        format!("Failed to serialize migration target endpoint: {err}"),
                    )
                })?;
            let risk_summary_json = serde_json::json!({
                "overall_risk": plan.overall_risk,
                "steps": plan.steps.len(),
                "prechecks": plan.prechecks.len(),
                "unselected": plan.unselected_items.len(),
                "unresolved_renames": plan.unresolved_renames.len(),
                "uncovered": plan.uncovered_items.len(),
            })
            .to_string();
            let full_plan_json = serde_json::to_string(&plan).map_err(|err| {
                storage_err(
                    ExecutionPhase::Prepare,
                    format!("Failed to serialize MigrationPlan: {err}"),
                )
            })?;

            conn.execute(
                "INSERT OR REPLACE INTO change_plans (
                    plan_id, plan_kind, target_identity_json, base_snapshot_revision,
                    plan_status, risk_summary_json, steps_json, created_at
                 ) VALUES (?1, 'migration', ?2, ?3, 'export_only', ?4, ?5, ?6)",
                params![
                    plan.plan_id,
                    target_identity_json,
                    plan.target_snapshot_revision as i64,
                    risk_summary_json,
                    full_plan_json,
                    plan.created_at,
                ],
            )
            .map_err(|err| {
                storage_err(
                    ExecutionPhase::Execute,
                    format!("Failed to save migration plan: {err}"),
                )
            })?;
            Ok(())
        })
    }

    /// Loads a previously persisted `MigrationPlan` by `plan_id`.
    pub fn load_migration_plan(&self, plan_id: &str) -> Result<Option<MigrationPlan>, EngineError> {
        let pid = plan_id.to_owned();
        self.exec_sync(move |conn| {
            let json: Option<String> = conn
                .query_row(
                    "SELECT steps_json FROM change_plans WHERE plan_id = ?1 AND plan_kind = 'migration'",
                    params![pid],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|err| {
                    storage_err(
                        ExecutionPhase::Execute,
                        format!("Failed to query migration plan: {err}"),
                    )
                })?;
            match json {
                None => Ok(None),
                Some(raw) => serde_json::from_str::<MigrationPlan>(&raw)
                    .map(Some)
                    .map_err(|err| {
                        storage_err(
                            ExecutionPhase::Execute,
                            format!("Failed to deserialize MigrationPlan: {err}"),
                        )
                    }),
            }
        })
    }

    /// Counts persisted `schema_snapshots` and `change_plans(plan_kind='migration')` rows (test helper).
    pub fn count_m5_compare_records(&self) -> Result<(i64, i64), EngineError> {
        self.exec_sync(|conn| {
            let snap_cnt: i64 = conn
                .query_row("SELECT COUNT(*) FROM schema_snapshots", [], |r| r.get(0))
                .map_err(|e| storage_err(ExecutionPhase::Execute, e.to_string()))?;
            let plan_cnt: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM change_plans WHERE plan_kind = 'migration'",
                    [],
                    |r| r.get(0),
                )
                .map_err(|e| storage_err(ExecutionPhase::Execute, e.to_string()))?;
            Ok((snap_cnt, plan_cnt))
        })
    }

    /// Prunes oldest M5 compare snapshots and migration plans beyond retention caps using V005 indexes (`E-08`).
    pub fn prune_m5_compare_records(
        &self,
        max_snapshots: i64,
        max_plans: i64,
    ) -> Result<(), EngineError> {
        self.exec_sync(move |conn| {
            conn.execute(
                "DELETE FROM schema_snapshots
                 WHERE snapshot_id NOT IN (
                     SELECT snapshot_id FROM schema_snapshots
                     ORDER BY captured_at DESC
                     LIMIT ?1
                 )",
                params![max_snapshots.max(1)],
            )
            .map_err(|e| storage_err(ExecutionPhase::Execute, e.to_string()))?;

            conn.execute(
                "DELETE FROM change_plans
                 WHERE plan_kind = 'migration'
                   AND plan_id NOT IN (
                       SELECT plan_id FROM change_plans
                       WHERE plan_kind = 'migration'
                       ORDER BY created_at DESC
                       LIMIT ?1
                   )",
                params![max_plans.max(1)],
            )
            .map_err(|e| storage_err(ExecutionPhase::Execute, e.to_string()))?;
            Ok(())
        })
    }
}
