use rusqlite::{Connection, OptionalExtension, params};
use tableray_domain::{
    AttentionSummary, ConnectionId, EngineError, ErrorCategory, ExecutionPhase,
    ExecutionReceiptRecord, KnownEffect, RowChangePlan, SingleTableDdlPlan, TaskJobRecord,
    TaskKind, TaskProgress, TaskStatus, VerificationExpectedSummary, VerificationItem,
    VerificationScope, VerificationSourceKind,
};

use super::{LocalStore, map_verification_row, storage_err, utc_rfc3339_now};

impl LocalStore {
    // --- Change Plans (`change_plans`) ---

    pub fn save_row_change_plan(&self, plan: &RowChangePlan) -> Result<(), EngineError> {
        let plan_id = plan.plan_id.clone();
        let target_json = serde_json::to_string(&plan.target)
            .map_err(|e| storage_err(ExecutionPhase::Prepare, e.to_string()))?;
        let risk_summary = serde_json::json!({
            "schema_v": 1,
            "base_schema_digest": plan.base_schema_digest,
            "insert_count": plan.insert_count,
            "update_count": plan.update_count,
            "delete_count": plan.delete_count,
            "changed_cell_count": plan.changed_cell_count,
            "requires_protected_confirmation": plan.requires_protected_confirmation,
        });
        let risk_json = serde_json::to_string(&risk_summary)
            .map_err(|e| storage_err(ExecutionPhase::Prepare, e.to_string()))?;
        let steps_json = serde_json::to_string(plan)
            .map_err(|e| storage_err(ExecutionPhase::Prepare, e.to_string()))?;
        let created_at = plan.created_at.clone();

        self.exec_sync(move |conn| {
            conn.execute(
                "INSERT INTO change_plans (
                    plan_id, plan_kind, target_identity_json, base_snapshot_revision,
                    plan_status, risk_summary_json, steps_json, created_at
                 ) VALUES (?1, 'row_edit', ?2, 0, 'prepared', ?3, ?4, ?5)",
                params![plan_id, target_json, risk_json, steps_json, created_at],
            )
            .map_err(|err| {
                storage_err(
                    ExecutionPhase::Prepare,
                    format!("Failed to persist row change plan: {err}"),
                )
            })?;
            Ok(())
        })
    }

    pub fn get_row_change_plan(
        &self,
        plan_id: &str,
    ) -> Result<Option<(RowChangePlan, String)>, EngineError> {
        let id = plan_id.to_owned();
        self.exec_sync(move |conn| {
            conn.query_row(
                "SELECT steps_json, plan_status FROM change_plans WHERE plan_id = ?1 AND plan_kind = 'row_edit'",
                params![id],
                |row| {
                    let json: String = row.get(0)?;
                    let status: String = row.get(1)?;
                    Ok((json, status))
                },
            )
            .optional()
            .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?
            .map(|(json, status)| {
                let plan: RowChangePlan = serde_json::from_str(&json)
                    .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
                Ok((plan, status))
            })
            .transpose()
        })
    }

    pub fn update_change_plan_status(
        &self,
        plan_id: &str,
        new_status: &str,
    ) -> Result<(), EngineError> {
        let id = plan_id.to_owned();
        let st = new_status.to_owned();
        self.exec_sync(move |conn| {
            conn.execute(
                "UPDATE change_plans SET plan_status = ?2 WHERE plan_id = ?1",
                params![id, st],
            )
            .map_err(|e| storage_err(ExecutionPhase::Execute, e.to_string()))?;
            Ok(())
        })
    }

    pub fn save_ddl_plan(&self, plan: &SingleTableDdlPlan) -> Result<(), EngineError> {
        let plan_id = plan.plan_id.clone();
        let target_json = serde_json::to_string(&plan.target)
            .map_err(|e| storage_err(ExecutionPhase::Prepare, e.to_string()))?;
        let risk_summary = serde_json::json!({
            "schema_v": 1,
            "base_schema_digest": plan.base_schema_digest,
            "eligibility": plan.eligibility,
            "overall_risk": plan.overall_risk,
            "step_count": plan.steps.len(),
        });
        let risk_json = serde_json::to_string(&risk_summary)
            .map_err(|e| storage_err(ExecutionPhase::Prepare, e.to_string()))?;
        let steps_json = serde_json::to_string(plan)
            .map_err(|e| storage_err(ExecutionPhase::Prepare, e.to_string()))?;
        let base_rev = plan.base_snapshot_revision as i64;
        let created_at = utc_rfc3339_now();

        self.exec_sync(move |conn| {
            conn.execute(
                "INSERT INTO change_plans (
                    plan_id, plan_kind, target_identity_json, base_snapshot_revision,
                    plan_status, risk_summary_json, steps_json, created_at
                 ) VALUES (?1, 'ddl', ?2, ?3, 'prepared', ?4, ?5, ?6)",
                params![
                    plan_id,
                    target_json,
                    base_rev,
                    risk_json,
                    steps_json,
                    created_at
                ],
            )
            .map_err(|err| {
                storage_err(
                    ExecutionPhase::Prepare,
                    format!("Failed to persist single-table DDL plan: {err}"),
                )
            })?;
            Ok(())
        })
    }

    pub fn get_ddl_plan(
        &self,
        plan_id: &str,
    ) -> Result<Option<(SingleTableDdlPlan, String)>, EngineError> {
        let id = plan_id.to_owned();
        self.exec_sync(move |conn| {
            conn.query_row(
                "SELECT steps_json, plan_status FROM change_plans WHERE plan_id = ?1 AND plan_kind = 'ddl'",
                params![id],
                |row| {
                    let json: String = row.get(0)?;
                    let status: String = row.get(1)?;
                    Ok((json, status))
                },
            )
            .optional()
            .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?
            .map(|(json, status)| {
                let plan: SingleTableDdlPlan = serde_json::from_str(&json)
                    .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
                Ok((plan, status))
            })
            .transpose()
        })
    }

    // --- Task Jobs (`task_jobs`) ---

    /// Write-before-act creation of a `task_jobs` record.
    ///
    /// When `plan_id` is `Some`, SQLite's `idx_task_jobs_unique_plan_id` guarantees that the
    /// same `plan_id` can NEVER be launched twice (anti-double-submit / anti-replay).
    pub fn create_task_job(
        &self,
        task_kind: TaskKind,
        connection_id: ConnectionId,
        plan_id: Option<String>,
        scope_summary: String,
        initial_progress: TaskProgress,
    ) -> Result<TaskJobRecord, EngineError> {
        self.exec_sync(move |conn| {
            let task_id = format!("task_{}", ulid::Ulid::new());
            let started_at = utc_rfc3339_now();
            let progress_json = serde_json::to_string(&initial_progress)
                .map_err(|e| storage_err(ExecutionPhase::Prepare, e.to_string()))?;

            let res = conn.execute(
                "INSERT INTO task_jobs (
                    task_id, task_kind, connection_id, plan_id, scope_summary,
                    status, progress_json, started_at, finished_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, 'running', ?6, ?7, NULL)",
                params![
                    task_id,
                    task_kind.as_db_str(),
                    connection_id.0,
                    plan_id,
                    scope_summary,
                    progress_json,
                    started_at
                ],
            );

            if let Err(err) = res {
                let msg = err.to_string();
                if msg.contains("UNIQUE constraint failed")
                    || msg.contains("idx_task_jobs_unique_plan_id")
                {
                    return Err(EngineError::new(
                        ErrorCategory::Conflict,
                        ExecutionPhase::Prepare,
                        KnownEffect::Unknown,
                        false,
                        "该变更计划已启动或已终态，拒绝重复提交。",
                        "请查看任务中心或待核实列表，必要时刷新表数据后重新生成新计划。",
                    ));
                }
                return Err(storage_err(
                    ExecutionPhase::Execute,
                    format!("Failed to persist task job: {err}"),
                ));
            }

            Ok(TaskJobRecord {
                task_id,
                task_kind,
                connection_id,
                plan_id,
                scope_summary,
                status: TaskStatus::Running,
                progress: initial_progress,
                started_at,
                finished_at: None,
            })
        })
    }

    pub fn update_task_progress(
        &self,
        task_id: &str,
        progress: TaskProgress,
    ) -> Result<(), EngineError> {
        let id = task_id.to_owned();
        self.exec_sync(move |conn| {
            let progress_json = serde_json::to_string(&progress)
                .map_err(|e| storage_err(ExecutionPhase::Execute, e.to_string()))?;
            conn.execute(
                "UPDATE task_jobs SET progress_json = ?2 WHERE task_id = ?1",
                params![id, progress_json],
            )
            .map_err(|e| storage_err(ExecutionPhase::Execute, e.to_string()))?;
            Ok(())
        })
    }

    pub fn finish_task_job(
        &self,
        task_id: &str,
        status: TaskStatus,
        progress: TaskProgress,
    ) -> Result<(), EngineError> {
        let id = task_id.to_owned();
        self.exec_sync(move |conn| {
            let finished_at = utc_rfc3339_now();
            let progress_json = serde_json::to_string(&progress)
                .map_err(|e| storage_err(ExecutionPhase::Execute, e.to_string()))?;
            conn.execute(
                "UPDATE task_jobs
                 SET status = ?2, progress_json = ?3, finished_at = ?4
                 WHERE task_id = ?1",
                params![id, status.as_db_str(), progress_json, finished_at],
            )
            .map_err(|e| storage_err(ExecutionPhase::Execute, e.to_string()))?;
            Ok(())
        })
    }

    pub fn list_task_jobs(&self, limit: u32) -> Result<Vec<TaskJobRecord>, EngineError> {
        let cap = i64::from(limit.clamp(1, 500));
        self.exec_sync(move |conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT task_id, task_kind, connection_id, plan_id, scope_summary,
                            status, progress_json, started_at, finished_at
                     FROM task_jobs
                     ORDER BY started_at DESC, task_id DESC
                     LIMIT ?1",
                )
                .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
            let rows = stmt
                .query_map(params![cap], map_task_job_row)
                .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row.map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?);
            }
            Ok(out)
        })
    }

    pub fn get_task_job(&self, task_id: &str) -> Result<Option<TaskJobRecord>, EngineError> {
        let id = task_id.to_owned();
        self.exec_sync(move |conn| {
            conn.query_row(
                "SELECT task_id, task_kind, connection_id, plan_id, scope_summary,
                        status, progress_json, started_at, finished_at
                 FROM task_jobs WHERE task_id = ?1",
                params![id],
                map_task_job_row,
            )
            .optional()
            .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))
        })
    }

    // --- Execution Receipts (`execution_receipts`) ---

    #[allow(clippy::too_many_arguments)]
    pub fn record_execution_receipt(
        &self,
        task_id: String,
        step_index: u32,
        phase: String,
        affected_summary: String,
        error_category: Option<ErrorCategory>,
        server_code: Option<u32>,
        sqlstate: Option<String>,
        safe_to_retry: bool,
        verification_guide: Option<String>,
    ) -> Result<ExecutionReceiptRecord, EngineError> {
        self.exec_sync(move |conn| {
            let receipt_id = format!("rcpt_{}", ulid::Ulid::new());
            let recorded_at = utc_rfc3339_now();
            let err_cat_str = error_category.map(error_category_to_str);
            conn.execute(
                "INSERT INTO execution_receipts (
                    receipt_id, task_id, step_index, phase, affected_summary,
                    error_category, server_code, sqlstate, safe_to_retry,
                    verification_guide, recorded_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    receipt_id,
                    task_id,
                    i64::from(step_index),
                    phase,
                    affected_summary,
                    err_cat_str,
                    server_code.map(i64::from),
                    sqlstate,
                    i64::from(safe_to_retry),
                    verification_guide,
                    recorded_at
                ],
            )
            .map_err(|e| {
                storage_err(
                    ExecutionPhase::Execute,
                    format!("Failed to persist execution receipt: {e}"),
                )
            })?;

            Ok(ExecutionReceiptRecord {
                receipt_id,
                task_id,
                step_index,
                phase,
                affected_summary,
                error_category,
                server_code,
                sqlstate,
                safe_to_retry,
                verification_guide,
                recorded_at,
            })
        })
    }

    pub fn list_task_receipts(
        &self,
        task_id: &str,
    ) -> Result<Vec<ExecutionReceiptRecord>, EngineError> {
        let id = task_id.to_owned();
        self.exec_sync(move |conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT receipt_id, task_id, step_index, phase, affected_summary,
                            error_category, server_code, sqlstate, safe_to_retry,
                            verification_guide, recorded_at
                     FROM execution_receipts
                     WHERE task_id = ?1
                     ORDER BY step_index ASC, recorded_at ASC",
                )
                .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
            let rows = stmt
                .query_map(params![id], map_receipt_row)
                .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row.map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?);
            }
            Ok(out)
        })
    }

    pub fn save_import_resume_metadata(
        &self,
        task_id: String,
        payload_json: String,
    ) -> Result<(), EngineError> {
        self.exec_sync(move |conn| {
            let now = utc_rfc3339_now();
            conn.execute(
                "INSERT OR REPLACE INTO import_resume_metadata (task_id, payload_json, updated_at)
                 VALUES (?1, ?2, ?3)",
                params![task_id, payload_json, now],
            )
            .map_err(|e| {
                storage_err(
                    ExecutionPhase::Execute,
                    format!("Failed to persist import resume metadata: {e}"),
                )
            })?;
            Ok(())
        })
    }

    pub fn get_import_resume_metadata(&self, task_id: &str) -> Result<Option<String>, EngineError> {
        let id = task_id.to_owned();
        self.exec_sync(move |conn| {
            conn.query_row(
                "SELECT payload_json FROM import_resume_metadata WHERE task_id = ?1",
                params![id],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))
        })
    }

    // --- Verification Items Extended (M3-03) ---

    pub fn get_verification(
        &self,
        verification_id: &str,
    ) -> Result<Option<VerificationItem>, EngineError> {
        let id = verification_id.to_owned();
        self.exec_sync(move |conn| {
            conn.query_row(
                "SELECT verification_id, source_kind, source_ref_id, scope_target_json,
                        expected_summary_json, status, resolution_note, created_at, resolved_at
                 FROM verification_items WHERE verification_id = ?1",
                params![id],
                map_verification_row,
            )
            .optional()
            .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))
        })
    }

    pub fn list_verifications(
        &self,
        include_resolved: bool,
    ) -> Result<Vec<VerificationItem>, EngineError> {
        self.exec_sync(move |conn| {
            let sql = if include_resolved {
                "SELECT verification_id, source_kind, source_ref_id, scope_target_json,
                        expected_summary_json, status, resolution_note, created_at, resolved_at
                 FROM verification_items ORDER BY created_at DESC"
            } else {
                "SELECT verification_id, source_kind, source_ref_id, scope_target_json,
                        expected_summary_json, status, resolution_note, created_at, resolved_at
                 FROM verification_items WHERE status = 'open' ORDER BY created_at DESC"
            };
            let mut stmt = conn
                .prepare(sql)
                .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
            let rows = stmt
                .query_map([], map_verification_row)
                .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
            let mut items = Vec::new();
            for row in rows {
                items.push(row.map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?);
            }
            Ok(items)
        })
    }

    pub fn resolve_verification_by_readback(
        &self,
        verification_id: &str,
        note: &str,
    ) -> Result<VerificationItem, EngineError> {
        let id = verification_id.to_owned();
        let trimmed = note.trim().to_owned();
        let resolved_note = if trimmed.is_empty() {
            "经只读回读核验确认后消警".to_owned()
        } else {
            trimmed
        };
        self.exec_sync(move |conn| {
            let resolved_at = utc_rfc3339_now();
            let updated = conn
                .execute(
                    "UPDATE verification_items
                     SET status = 'verified_by_readback', resolution_note = ?2, resolved_at = ?3
                     WHERE verification_id = ?1 AND status = 'open'",
                    params![id, resolved_note, resolved_at],
                )
                .map_err(|e| storage_err(ExecutionPhase::Execute, e.to_string()))?;
            if updated == 0 {
                return Err(EngineError::new(
                    ErrorCategory::Conflict,
                    ExecutionPhase::Execute,
                    KnownEffect::None,
                    false,
                    format!("待核实项 {id} 不存在或已消警。"),
                    "请刷新待核实列表。",
                ));
            }
            conn.query_row(
                "SELECT verification_id, source_kind, source_ref_id, scope_target_json,
                        expected_summary_json, status, resolution_note, created_at, resolved_at
                 FROM verification_items WHERE verification_id = ?1",
                params![id],
                map_verification_row,
            )
            .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))
        })
    }

    /// Aggregates menu bar priority counts (`Attention > Busy > Idle`, `DESIGN.md §7`).
    pub fn attention_summary(&self) -> Result<AttentionSummary, EngineError> {
        self.exec_sync(|conn| {
            let open_verifs: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM verification_items WHERE status = 'open'",
                    [],
                    |row| row.get(0),
                )
                .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
            let running_tasks: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM task_jobs WHERE status = 'running'",
                    [],
                    |row| row.get(0),
                )
                .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
            let pending_tasks: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM task_jobs WHERE status = 'pending_verification'",
                    [],
                    |row| row.get(0),
                )
                .map_err(|e| storage_err(ExecutionPhase::Readback, e.to_string()))?;
            Ok(AttentionSummary {
                open_verification_count: open_verifs.max(0) as u32,
                failed_attention_count: pending_tasks.max(0) as u32,
                running_task_count: running_tasks.max(0) as u32,
            })
        })
    }
}

/// Crash-recovery routine run synchronously when `LocalStore::open` initializes SQLite:
/// any write task left in `status = 'running'` from an abrupt process crash is transitioned
/// to `pending_verification` with an `open` `VerificationItem` and is NEVER auto-replayed.
pub(super) fn recover_orphaned_running_write_tasks(
    conn: &mut Connection,
) -> Result<(), EngineError> {
    let mut stmt = conn
        .prepare(
            "SELECT task_id, connection_id, plan_id, scope_summary
             FROM task_jobs
             WHERE status = 'running' AND task_kind IN ('row_apply', 'ddl_apply', 'import')",
        )
        .map_err(|e| storage_err(ExecutionPhase::Connect, e.to_string()))?;

    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, String>(3)?,
            ))
        })
        .map_err(|e| storage_err(ExecutionPhase::Connect, e.to_string()))?;

    let mut orphaned = Vec::new();
    for r in rows {
        orphaned.push(r.map_err(|e| storage_err(ExecutionPhase::Connect, e.to_string()))?);
    }
    drop(stmt);

    if orphaned.is_empty() {
        return Ok(());
    }

    let now = utc_rfc3339_now();
    let tx = conn
        .transaction()
        .map_err(|e| storage_err(ExecutionPhase::Connect, e.to_string()))?;

    for (task_id, connection_id, plan_id, scope_summary) in orphaned {
        tx.execute(
            "UPDATE task_jobs SET status = 'pending_verification', finished_at = ?2 WHERE task_id = ?1",
            params![task_id, now],
        )
        .map_err(|e| storage_err(ExecutionPhase::Connect, e.to_string()))?;

        // Attempt to reconstruct Object scope from change_plans if plan_id is available.
        let mut scope = VerificationScope::Database {
            connection_id: ConnectionId(connection_id.clone()),
            database: scope_summary.clone(),
        };
        let mut expected_summary = VerificationExpectedSummary {
            schema_v: 1,
            target: None,
            sql_preview: Some(format!(
                "应用上次运行期间异常中断，任务 {task_id}（{scope_summary}）提交状态未知"
            )),
            rows: Vec::new(),
        };

        if let Some(pid) = plan_id {
            let plan_json: Option<String> = tx
                .query_row(
                    "SELECT steps_json FROM change_plans WHERE plan_id = ?1",
                    params![pid],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| storage_err(ExecutionPhase::Connect, e.to_string()))?;
            if let Some(json) = plan_json
                && let Ok(plan) = serde_json::from_str::<RowChangePlan>(&json)
            {
                scope = VerificationScope::Object {
                    target: plan.target.clone(),
                };
                expected_summary.target = Some(plan.target);
            }
        }

        let scope_kind_str = match &scope {
            VerificationScope::Object { .. } => "object",
            VerificationScope::Database { .. } => "database",
        };
        let scope_json = serde_json::to_string(&scope)
            .map_err(|e| storage_err(ExecutionPhase::Connect, e.to_string()))?;
        let expected_json = serde_json::to_string(&expected_summary)
            .map_err(|e| storage_err(ExecutionPhase::Connect, e.to_string()))?;

        let existing_verif: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM verification_items WHERE source_kind = 'task_job' AND source_ref_id = ?1",
                params![task_id],
                |row| row.get(0),
            )
            .map_err(|e| storage_err(ExecutionPhase::Connect, e.to_string()))?;

        if existing_verif == 0 {
            let verification_id = format!("verif_{}", ulid::Ulid::new());
            tx.execute(
                "INSERT INTO verification_items (
                    verification_id, source_kind, source_ref_id, scope_kind,
                    scope_target_json, expected_summary_json, status,
                    resolution_note, created_at, resolved_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'open', NULL, ?7, NULL)",
                params![
                    verification_id,
                    match VerificationSourceKind::TaskJob {
                        VerificationSourceKind::TaskJob => "task_job",
                        VerificationSourceKind::QueryRun => "query_run",
                    },
                    task_id,
                    scope_kind_str,
                    scope_json,
                    expected_json,
                    now
                ],
            )
            .map_err(|e| storage_err(ExecutionPhase::Connect, e.to_string()))?;
        }
    }

    tx.commit()
        .map_err(|e| storage_err(ExecutionPhase::Connect, e.to_string()))?;
    Ok(())
}

fn map_task_job_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TaskJobRecord> {
    let kind_str: String = row.get(1)?;
    let status_str: String = row.get(5)?;
    let progress_json: String = row.get(6)?;
    Ok(TaskJobRecord {
        task_id: row.get(0)?,
        task_kind: TaskKind::from_db_str(&kind_str).unwrap_or(TaskKind::Export),
        connection_id: ConnectionId(row.get(2)?),
        plan_id: row.get(3)?,
        scope_summary: row.get(4)?,
        status: TaskStatus::from_db_str(&status_str).unwrap_or(TaskStatus::Failed),
        progress: serde_json::from_str(&progress_json).unwrap_or_default(),
        started_at: row.get(7)?,
        finished_at: row.get(8)?,
    })
}

fn map_receipt_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ExecutionReceiptRecord> {
    let err_cat: Option<String> = row.get(5)?;
    let server_code: Option<i64> = row.get(6)?;
    let safe_flag: i64 = row.get(8)?;
    Ok(ExecutionReceiptRecord {
        receipt_id: row.get(0)?,
        task_id: row.get(1)?,
        step_index: row.get::<_, i64>(2)?.max(0) as u32,
        phase: row.get(3)?,
        affected_summary: row.get(4)?,
        error_category: err_cat.as_deref().and_then(str_to_error_category),
        server_code: server_code.and_then(|v| u32::try_from(v).ok()),
        sqlstate: row.get(7)?,
        safe_to_retry: safe_flag != 0,
        verification_guide: row.get(9)?,
        recorded_at: row.get(10)?,
    })
}

fn error_category_to_str(cat: ErrorCategory) -> &'static str {
    match cat {
        ErrorCategory::Network => "network",
        ErrorCategory::Auth => "auth",
        ErrorCategory::Permission => "permission",
        ErrorCategory::Syntax => "syntax",
        ErrorCategory::Constraint => "constraint",
        ErrorCategory::Conflict => "conflict",
        ErrorCategory::Cancelled => "cancelled",
        ErrorCategory::Protocol => "protocol",
        ErrorCategory::UnknownCommit => "unknown_commit",
        ErrorCategory::Internal => "internal",
    }
}

fn str_to_error_category(s: &str) -> Option<ErrorCategory> {
    match s {
        "network" => Some(ErrorCategory::Network),
        "auth" => Some(ErrorCategory::Auth),
        "permission" => Some(ErrorCategory::Permission),
        "syntax" => Some(ErrorCategory::Syntax),
        "constraint" => Some(ErrorCategory::Constraint),
        "conflict" => Some(ErrorCategory::Conflict),
        "cancelled" => Some(ErrorCategory::Cancelled),
        "protocol" => Some(ErrorCategory::Protocol),
        "unknown_commit" => Some(ErrorCategory::UnknownCommit),
        "internal" => Some(ErrorCategory::Internal),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::MIGRATION_V001_SQL;
    use crate::storage::MIGRATION_V002_SQL;
    use tableray_domain::{ObjectIdentity, ObjectType};

    #[test]
    fn v002_to_v003_migration_creates_backup_and_enforces_unique_plan_id() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = dir.path().join("tableray.db");

        // Seed a V002 database directly.
        {
            let conn = Connection::open(&db_path).expect("open v2");
            conn.execute_batch(MIGRATION_V001_SQL).expect("v1");
            conn.execute_batch(MIGRATION_V002_SQL).expect("v2");
            conn.pragma_update(None, "user_version", 2_u32)
                .expect("set v2");
        }

        let store = LocalStore::open(dir.path()).expect("upgrade v2 -> v3");

        // Verify backup file exists with v2 marker.
        let has_backup = std::fs::read_dir(dir.path())
            .expect("readdir")
            .filter_map(Result::ok)
            .any(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("tableray.db.bak-v2-")
            });
        assert!(has_backup, "expected pre-upgrade V002 backup file");

        // Verify DB-level unique plan_id prevents double submission.
        let plan_id = "plan_01TESTUNIQUE000000000000".to_owned();
        let t1 = store
            .create_task_job(
                TaskKind::RowApply,
                ConnectionId("conn_1".to_owned()),
                Some(plan_id.clone()),
                "sales.orders".to_owned(),
                TaskProgress::default(),
            )
            .expect("first launch succeeds");
        assert_eq!(t1.status, TaskStatus::Running);

        let dup = store.create_task_job(
            TaskKind::RowApply,
            ConnectionId("conn_1".to_owned()),
            Some(plan_id),
            "sales.orders".to_owned(),
            TaskProgress::default(),
        );
        let err = dup.expect_err("second launch of same plan_id must be rejected");
        assert_eq!(err.category, ErrorCategory::Conflict);
        assert!(!err.safe_to_retry);
    }

    #[test]
    fn crash_recovery_promotes_orphaned_running_write_task_to_pending_verification() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = ObjectIdentity {
            connection_id: ConnectionId("conn_crash".to_owned()),
            config_revision: 1,
            account_context: "root@127.0.0.1".to_owned(),
            database: "sales".to_owned(),
            schema: None,
            object_type: ObjectType::Table,
            object_name: "orders".to_owned(),
        };

        {
            let store = LocalStore::open(dir.path()).expect("first boot");
            let plan = RowChangePlan {
                plan_id: "plan_crash_01".to_owned(),
                target: target.clone(),
                base_schema_digest: "abc".to_owned(),
                steps: Vec::new(),
                insert_count: 0,
                update_count: 1,
                delete_count: 0,
                changed_cell_count: 1,
                preview_sql: Vec::new(),
                readable_preview_sql: Vec::new(),
                requires_protected_confirmation: false,
                protected_target_label: "sales".to_owned(),
                unacknowledged_db_verifications: Vec::new(),
                created_at: utc_rfc3339_now(),
            };
            store.save_row_change_plan(&plan).expect("save plan");
            store
                .create_task_job(
                    TaskKind::RowApply,
                    ConnectionId("conn_crash".to_owned()),
                    Some("plan_crash_01".to_owned()),
                    "sales.orders".to_owned(),
                    TaskProgress::default(),
                )
                .expect("create running task");
            // Simulate process crash (drop store while task is still `running`).
        }

        // Reopen store simulating restart.
        let store2 = LocalStore::open(dir.path()).expect("second boot");
        let tasks = store2.list_task_jobs(10).expect("list tasks");
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].status, TaskStatus::PendingVerification);

        let verifs = store2.list_open_verifications().expect("list open verifs");
        assert_eq!(verifs.len(), 1);
        assert_eq!(
            verifs[0].scope,
            VerificationScope::Object {
                target: target.clone()
            }
        );

        let summary = store2.attention_summary().expect("attention summary");
        assert_eq!(summary.open_verification_count, 1);
        assert_eq!(summary.running_task_count, 0);
    }
}
