use std::time::Instant;

use tableray_domain::{
    CREATE_TABLE_BASE_DIGEST, ConnectionProfile, DatabaseDriver, DdlApplyOutcome,
    DdlExecutionEligibility, Dialect, EngineError, EphemeralCredential, ErrorCategory,
    ExecutionPhase, KnownEffect, SafetyProfile, SessionGeneration, SessionPurpose,
    SingleTableDdlPlan, TaskKind, TaskProgress, TaskStatus, VerificationExpectedSummary,
    VerificationScope, VerificationSourceKind, WriteApproval,
};

use crate::connection::connect_request_from_profile;
use crate::storage::LocalStore;
use crate::task::verification::check_apply_gates;

/// Applies an approved `SingleTableDdlPlan` on a dedicated `Apply` session, enforcing
/// `SafetyProfile`, risk confirmation, `VerificationItem` gates, `schema_digest` drift re-check,
/// PG transactional vs `CONCURRENTLY` non-transactional execution, write-before-act persistence,
/// and post-apply snapshot refresh using `post_apply_target` (`blueprint.md §7.2`).
pub async fn apply_single_table_ddl_plan_inner(
    store: &LocalStore,
    driver: &dyn DatabaseDriver,
    profile: &ConnectionProfile,
    plan: &SingleTableDdlPlan,
    plan_status: &str,
    approval: &WriteApproval,
    credential: EphemeralCredential,
) -> Result<DdlApplyOutcome, EngineError> {
    if plan_status != "prepared" {
        return Err(EngineError::new(
            ErrorCategory::Conflict,
            ExecutionPhase::Prepare,
            KnownEffect::Unknown,
            false,
            format!(
                "DDL 计划 {} 状态为 '{plan_status}'，禁止重复执行。",
                plan.plan_id
            ),
            "如需继续修改结构，请刷新表结构后生成新的 DDL 计划。",
        ));
    }

    if plan.eligibility == DdlExecutionEligibility::BlockedByPolicy
        || profile.safety_profile == SafetyProfile::ReadOnlyGuard
    {
        return Err(EngineError::new(
            ErrorCategory::Permission,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "ReadOnlyGuard 只读护栏禁止执行结构变更。",
            "请切换连接安全护栏后再试。",
        ));
    }

    if plan.eligibility == DdlExecutionEligibility::ConfirmRequired && !approval.risk_confirmed {
        return Err(EngineError::new(
            ErrorCategory::Permission,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "该结构变更包含中/高风险步骤，须先核对 DDL 并勾选风险确认后方可原位执行。",
            "请在 DDL 预览或表属性弹窗中勾选风险确认后再提交。",
        ));
    }

    if profile.config_revision != approval.expected_config_revision
        || profile.config_revision != plan.target.config_revision
    {
        return Err(EngineError::new(
            ErrorCategory::Conflict,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "连接配置修订号已变化，旧 DDL 计划已作废。",
            "请刷新表结构后重新生成 DDL 计划。",
        ));
    }

    check_apply_gates(store, profile, &plan.target, approval)?;

    let started = Instant::now();
    let total_steps = plan.steps.len() as u64;
    let scope_summary = format!(
        "{}.{} DDL ({} 步)",
        plan.target.database,
        plan.target.object_name,
        plan.steps.len()
    );

    // Connect isolated Apply session first to perform pre-apply drift check before committing task state.
    let connect_req = connect_request_from_profile(
        profile,
        credential,
        Some(plan.target.database.clone()),
        plan.target.schema.clone(),
        SessionPurpose::Apply,
    );
    let mut apply_sess = driver.connect(connect_req, SessionGeneration(1)).await?;

    // Guard 4: For CreateTable plans, verify table does not already exist;
    // for AlterTable plans, re-capture TableSchemaSnapshot & verify schema_digest has not drifted.
    let pre_snapshot = if plan.base_schema_digest == CREATE_TABLE_BASE_DIGEST {
        if apply_sess
            .capture_table_schema_snapshot(&plan.target)
            .await
            .is_ok()
        {
            let _ = store.update_change_plan_status(&plan.plan_id, "conflict");
            let _ = apply_sess.close().await;
            return Err(EngineError::new(
                ErrorCategory::Conflict,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!(
                    "目标表 {}.{} 已存在，无法重复创建。",
                    plan.target.database, plan.target.object_name
                ),
                "请更换新表名或直接打开已有表进行结构修改。",
            ));
        }
        None
    } else {
        let snap = match apply_sess.capture_table_schema_snapshot(&plan.target).await {
            Ok(snap) => snap,
            Err(err) => {
                let _ = apply_sess.close().await;
                return Err(err);
            }
        };

        if snap.schema_digest != plan.base_schema_digest {
            let _ = store.update_change_plan_status(&plan.plan_id, "drifted");
            let _ = apply_sess.close().await;
            return Ok(DdlApplyOutcome::Drifted {
                latest_snapshot: snap,
                reason: "审查期间目标表结构已被其他会话修改，旧 DDL 计划已作废并已刷新最新结构。"
                    .to_owned(),
            });
        }
        Some(snap)
    };

    // Write-before-act: persist task_jobs(running) with unique plan_id guard.
    let task = store.create_task_job(
        TaskKind::DdlApply,
        profile.connection_id.clone(),
        Some(plan.plan_id.clone()),
        scope_summary,
        TaskProgress {
            rows_processed: 0,
            total_rows_estimate: Some(total_steps),
            bytes_written: 0,
            elapsed_ms: started.elapsed().as_millis() as u64,
            phase_label: "正在执行结构变更".to_owned(),
        },
    )?;
    store.update_change_plan_status(&plan.plan_id, "applying")?;

    if plan.dialect == Dialect::Postgres17 {
        let tx_steps: Vec<_> = plan.steps.iter().filter(|s| !s.requires_non_tx).collect();
        let non_tx_steps: Vec<_> = plan.steps.iter().filter(|s| s.requires_non_tx).collect();

        if !tx_steps.is_empty() {
            if let Err(err) = apply_sess.begin_apply_tx().await {
                return finish_failed(store, &task, plan, 0, err, started, apply_sess).await;
            }
            for step in &tx_steps {
                if let Err(err) = apply_sess.execute_ddl_step(&step.sql).await {
                    if err.category == ErrorCategory::UnknownCommit {
                        return finish_unknown_commit(
                            store,
                            &task,
                            plan,
                            step.step_index,
                            err,
                            started,
                            apply_sess,
                        )
                        .await;
                    }
                    let _ = apply_sess.rollback_apply_tx().await;
                    return finish_failed(
                        store,
                        &task,
                        plan,
                        step.step_index,
                        err,
                        started,
                        apply_sess,
                    )
                    .await;
                }
            }
            if let Err(err) = apply_sess.commit_apply_tx().await {
                let last_idx = tx_steps.last().map(|s| s.step_index).unwrap_or(0);
                if err.category == ErrorCategory::UnknownCommit {
                    return finish_unknown_commit(
                        store, &task, plan, last_idx, err, started, apply_sess,
                    )
                    .await;
                }
                let _ = apply_sess.rollback_apply_tx().await;
                return finish_failed(store, &task, plan, last_idx, err, started, apply_sess).await;
            }
        }

        // PostgreSQL `CONCURRENTLY` index builds run outside any transaction block.
        for step in &non_tx_steps {
            if let Err(err) = apply_sess.execute_ddl_step(&step.sql).await {
                if err.category == ErrorCategory::UnknownCommit {
                    return finish_unknown_commit(
                        store,
                        &task,
                        plan,
                        step.step_index,
                        err,
                        started,
                        apply_sess,
                    )
                    .await;
                }
                return finish_failed(
                    store,
                    &task,
                    plan,
                    step.step_index,
                    err,
                    started,
                    apply_sess,
                )
                .await;
            }
        }
    } else {
        for step in &plan.steps {
            if let Err(err) = apply_sess.execute_ddl_step(&step.sql).await {
                if err.category == ErrorCategory::UnknownCommit {
                    return finish_unknown_commit(
                        store,
                        &task,
                        plan,
                        step.step_index,
                        err,
                        started,
                        apply_sess,
                    )
                    .await;
                }
                return finish_failed(
                    store,
                    &task,
                    plan,
                    step.step_index,
                    err,
                    started,
                    apply_sess,
                )
                .await;
            }
        }
    }

    // Re-capture snapshot after DDL succeeds using `post_apply_target` (handles table renames & create table).
    let refreshed_snapshot = match apply_sess
        .capture_table_schema_snapshot(&plan.post_apply_target)
        .await
    {
        Ok(snap) => snap,
        Err(err) => match pre_snapshot {
            Some(fallback) => fallback,
            None => {
                let _ = apply_sess.close().await;
                return Err(err);
            }
        },
    };
    let _ = apply_sess.close().await;

    let _ = store.update_change_plan_status(&plan.plan_id, "succeeded");
    let final_progress = TaskProgress {
        rows_processed: total_steps,
        total_rows_estimate: Some(total_steps),
        bytes_written: 0,
        elapsed_ms: started.elapsed().as_millis() as u64,
        phase_label: "结构变更已提交并完成快照核验".to_owned(),
    };
    store.finish_task_job(&task.task_id, TaskStatus::Succeeded, final_progress.clone())?;
    let mut finished_task = task;
    finished_task.status = TaskStatus::Succeeded;
    finished_task.progress = final_progress;
    let receipt = store.record_execution_receipt(
        finished_task.task_id.clone(),
        plan.steps.len() as u32,
        "commit".to_owned(),
        format!(
            "已成功执行 {} 条 DDL 语句并刷新表结构快照",
            plan.steps.len()
        ),
        None,
        None,
        None,
        false,
        None,
    )?;

    Ok(DdlApplyOutcome::Succeeded {
        task: finished_task,
        receipt,
        refreshed_snapshot,
    })
}

async fn finish_failed(
    store: &LocalStore,
    task: &tableray_domain::TaskJobRecord,
    plan: &SingleTableDdlPlan,
    failed_step_index: u32,
    err: EngineError,
    started: Instant,
    apply_sess: Box<dyn tableray_domain::DriverSession>,
) -> Result<DdlApplyOutcome, EngineError> {
    let _ = apply_sess.close().await;
    let _ = store.update_change_plan_status(&plan.plan_id, "failed");
    let final_progress = TaskProgress {
        rows_processed: u64::from(failed_step_index),
        total_rows_estimate: Some(plan.steps.len() as u64),
        bytes_written: 0,
        elapsed_ms: started.elapsed().as_millis() as u64,
        phase_label: "DDL 执行失败".to_owned(),
    };
    store.finish_task_job(&task.task_id, TaskStatus::Failed, final_progress.clone())?;
    let mut finished_task = task.clone();
    finished_task.status = TaskStatus::Failed;
    finished_task.progress = final_progress;
    let receipt = store.record_execution_receipt(
        task.task_id.clone(),
        failed_step_index,
        "execute".to_owned(),
        err.ui_detail.clone(),
        Some(err.category),
        err.server_code,
        err.sqlstate.clone(),
        false,
        Some(err.next_action.clone()),
    )?;
    Ok(DdlApplyOutcome::Failed {
        task: finished_task,
        receipt,
        failed_step_index,
        error_summary: err.ui_detail,
    })
}

async fn finish_unknown_commit(
    store: &LocalStore,
    task: &tableray_domain::TaskJobRecord,
    plan: &SingleTableDdlPlan,
    step_index: u32,
    err: EngineError,
    started: Instant,
    apply_sess: Box<dyn tableray_domain::DriverSession>,
) -> Result<DdlApplyOutcome, EngineError> {
    let _ = apply_sess.close().await;
    let _ = store.update_change_plan_status(&plan.plan_id, "pending_verification");
    let final_progress = TaskProgress {
        rows_processed: u64::from(step_index),
        total_rows_estimate: Some(plan.steps.len() as u64),
        bytes_written: 0,
        elapsed_ms: started.elapsed().as_millis() as u64,
        phase_label: "DDL 提交结果待核实".to_owned(),
    };
    store.finish_task_job(
        &task.task_id,
        TaskStatus::PendingVerification,
        final_progress.clone(),
    )?;
    let mut finished_task = task.clone();
    finished_task.status = TaskStatus::PendingVerification;
    finished_task.progress = final_progress;
    let _ = store.record_execution_receipt(
        task.task_id.clone(),
        step_index,
        "commit_unknown".to_owned(),
        err.ui_detail.clone(),
        Some(ErrorCategory::UnknownCommit),
        err.server_code,
        err.sqlstate.clone(),
        false,
        Some("请使用只读核验确认表结构是否已生效，绝不自动重试。".to_owned()),
    )?;
    let expected_summary = VerificationExpectedSummary {
        schema_v: 1,
        target: Some(plan.target.clone()),
        sql_preview: Some(plan.combined_sql.clone()),
        rows: Vec::new(),
    };
    let expected_json =
        serde_json::to_string(&expected_summary).unwrap_or_else(|_| "{}".to_owned());
    let verif = store.create_verification_item(
        VerificationSourceKind::TaskJob,
        task.task_id.clone(),
        VerificationScope::Object {
            target: plan.target.clone(),
        },
        expected_json,
    )?;

    Ok(DdlApplyOutcome::PendingVerification {
        task: finished_task,
        verification_id: verif.verification_id,
        summary: err.ui_detail,
    })
}
