use std::collections::HashMap;
use std::time::Instant;

use tableray_domain::{
    ConflictKind, ConflictRecord, ConnectionProfile, DatabaseDriver, EngineError,
    EphemeralCredential, ErrorCategory, ExecutionPhase, KnownEffect, NamedTypedValue,
    RowApplyOutcome, RowChangePlan, RowPlanStep, SafetyProfile, SessionGeneration, SessionPurpose,
    TaskKind, TaskProgress, TaskStatus, TypedValue, VerificationExpectedRow,
    VerificationExpectedRowOp, VerificationExpectedSummary, VerificationScope,
    VerificationSourceKind, WriteApproval,
};

use crate::connection::connect_request_from_profile_with_ssh;
use crate::grid::compare::typed_values_match_for_conflict;
use crate::storage::LocalStore;
use crate::task::verification::check_apply_gates;

/// Applies an immutable `RowChangePlan` inside a dedicated short `Apply` transaction,
/// enforcing ADR-0001 whole-row loaded-column verification and ADR-0002 write-before-act
/// unknown-commit persistence.
#[allow(clippy::too_many_arguments)]
pub async fn apply_row_changes_inner(
    store: &LocalStore,
    driver: &dyn DatabaseDriver,
    profile: &ConnectionProfile,
    plan: &RowChangePlan,
    plan_status: &str,
    approval: &WriteApproval,
    credential: EphemeralCredential,
    ssh_credential: Option<EphemeralCredential>,
) -> Result<RowApplyOutcome, EngineError> {
    // 1. Refuse re-executing any plan that is no longer `prepared`.
    if plan_status != "prepared" {
        return Err(EngineError::new(
            ErrorCategory::Conflict,
            ExecutionPhase::Prepare,
            KnownEffect::Unknown,
            false,
            format!(
                "变更计划 {} 状态为 '{plan_status}'，禁止重复执行。",
                plan.plan_id
            ),
            "如需继续修改，请刷新表数据后生成新的变更计划。",
        ));
    }

    // 2. Verify config_revision & safety profile & ADR-0002 gates.
    if profile.config_revision != approval.expected_config_revision
        || profile.config_revision != plan.target.config_revision
    {
        return Err(EngineError::new(
            ErrorCategory::Conflict,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "连接配置修订号已变化，旧变更计划已作废。",
            "请刷新表数据并重新生成变更计划。",
        ));
    }

    if profile.safety_profile == SafetyProfile::ReadOnlyGuard {
        return Err(EngineError::new(
            ErrorCategory::Permission,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "ReadOnlyGuard 只读护栏禁止提交写入。",
            "请切换连接安全护栏后再试。",
        ));
    }

    check_apply_gates(store, profile, &plan.target, approval)?;

    // 3. Write-before-act: persist task_jobs(running) with DB-level unique plan_id guard.
    let scope_summary = format!(
        "{}.{} (新增 {} · 修改 {} · 删除 {})",
        plan.target.database,
        plan.target.object_name,
        plan.insert_count,
        plan.update_count,
        plan.delete_count
    );
    let started = Instant::now();
    let total_steps = plan.steps.len() as u64;
    let task = store.create_task_job(
        TaskKind::RowApply,
        profile.connection_id.clone(),
        Some(plan.plan_id.clone()),
        scope_summary,
        TaskProgress {
            rows_processed: 0,
            total_rows_estimate: Some(total_steps),
            bytes_written: 0,
            elapsed_ms: 0,
            phase_label: "正在建立独立提交会话".to_owned(),
            output_path: None,
        },
    )?;
    store.update_change_plan_status(&plan.plan_id, "applying")?;

    // 4. Open isolated `SessionPurpose::Apply` connection to the target database.
    let connect_req = connect_request_from_profile_with_ssh(
        profile,
        credential,
        ssh_credential,
        Some(plan.target.database.clone()),
        plan.target.schema.clone(),
        SessionPurpose::Apply,
    );

    let mut apply_sess = match driver.connect(connect_req, SessionGeneration(1)).await {
        Ok(sess) => sess,
        Err(err) => {
            let _ = store.update_change_plan_status(&plan.plan_id, "failed");
            let _ = store.finish_task_job(
                &task.task_id,
                TaskStatus::Failed,
                TaskProgress {
                    rows_processed: 0,
                    total_rows_estimate: Some(total_steps),
                    bytes_written: 0,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    phase_label: "提交会话连接失败".to_owned(),
                    output_path: None,
                },
            );
            let _ = store.record_execution_receipt(
                task.task_id.clone(),
                0,
                "connect".to_owned(),
                "建立 Apply 会话失败，未发送任何写入".to_owned(),
                Some(err.category),
                err.server_code,
                err.sqlstate.clone(),
                false,
                Some(err.next_action.clone()),
            );
            return Err(err);
        }
    };

    // ADR-0014 zero-roundtrip engine write hard-gating: check handshake-cached CapabilityMatrix
    // before issuing `BEGIN` or any DML statement.
    if let Some(caps) = apply_sess.cached_capability_matrix()
        && !caps.row_edit.is_writable()
    {
        let _ = apply_sess.close().await;
        let err = EngineError::new(
            ErrorCategory::Permission,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!(
                "目标服务端 {}（{:?}）禁止图形行编辑写入（row_edit = {:?}）。",
                caps.server_version, caps.support_tier, caps.row_edit
            ),
            "如需排查或应急操作，请在 SQL 编辑器中手动审阅执行。",
        );
        return Err(fail_apply_task(
            store,
            &plan.plan_id,
            &task.task_id,
            started,
            total_steps,
            "capability_gate",
            err,
        ));
    }

    // 5. Begin short transaction.
    if let Err(err) = apply_sess.begin_apply_tx().await {
        let _ = apply_sess.close().await;
        return Err(fail_apply_task(
            store,
            &plan.plan_id,
            &task.task_id,
            started,
            total_steps,
            "begin",
            err,
        ));
    }

    // 6. ADR-0001 Phase 1: Lock & read every updated/deleted row in PK-ascending order,
    //    verifying ALL loaded non-generated columns before mutating a single row.
    let mut conflicts = Vec::new();
    for step in &plan.steps {
        match step {
            RowPlanStep::Update(upd) => {
                let cols_to_read: Vec<String> = upd
                    .loaded_original_cells
                    .iter()
                    .filter(|c| !c.value.is_unloaded())
                    .map(|c| c.column_name.clone())
                    .collect();

                let live_opt = match apply_sess
                    .lock_and_read_row_for_update(&plan.target, &upd.row_identity, &cols_to_read)
                    .await
                {
                    Ok(v) => v,
                    Err(err) => {
                        let _ = apply_sess.rollback_apply_tx().await;
                        let _ = apply_sess.close().await;
                        return Err(fail_apply_task(
                            store,
                            &plan.plan_id,
                            &task.task_id,
                            started,
                            total_steps,
                            "lock_verify",
                            err,
                        ));
                    }
                };

                let Some(live_cells) = live_opt else {
                    conflicts.push(ConflictRecord {
                        row_identity: upd.row_identity.clone(),
                        column_name: upd
                            .row_identity
                            .pk_values
                            .first()
                            .map(|p| p.column_name.clone())
                            .unwrap_or_default(),
                        kind: ConflictKind::RowAlreadyDeleted,
                        original_value: TypedValue::Text("原记录存在".to_owned()),
                        current_value: TypedValue::Null,
                        intended_value: None,
                    });
                    continue;
                };

                let live_map: HashMap<&str, &TypedValue> = live_cells
                    .iter()
                    .map(|c| (c.column_name.as_str(), &c.value))
                    .collect();
                let intended_map: HashMap<&str, &TypedValue> = upd
                    .changed_cells
                    .iter()
                    .map(|c| (c.column_name.as_str(), &c.value))
                    .collect();

                for orig in &upd.loaded_original_cells {
                    if orig.value.is_unloaded() {
                        continue;
                    }
                    let current_val = live_map
                        .get(orig.column_name.as_str())
                        .copied()
                        .unwrap_or(&TypedValue::Null);
                    if !typed_values_match_for_conflict(&orig.value, current_val) {
                        conflicts.push(ConflictRecord {
                            row_identity: upd.row_identity.clone(),
                            column_name: orig.column_name.clone(),
                            kind: ConflictKind::ValueChanged,
                            original_value: orig.value.clone(),
                            current_value: current_val.clone(),
                            intended_value: intended_map
                                .get(orig.column_name.as_str())
                                .map(|v| (*v).clone()),
                        });
                    }
                }
            }
            RowPlanStep::Delete(del) => {
                let cols_to_read: Vec<String> = del
                    .loaded_original_cells
                    .iter()
                    .filter(|c| !c.value.is_unloaded())
                    .map(|c| c.column_name.clone())
                    .collect();

                let live_opt = match apply_sess
                    .lock_and_read_row_for_update(&plan.target, &del.row_identity, &cols_to_read)
                    .await
                {
                    Ok(v) => v,
                    Err(err) => {
                        let _ = apply_sess.rollback_apply_tx().await;
                        let _ = apply_sess.close().await;
                        return Err(fail_apply_task(
                            store,
                            &plan.plan_id,
                            &task.task_id,
                            started,
                            total_steps,
                            "lock_verify",
                            err,
                        ));
                    }
                };

                let Some(live_cells) = live_opt else {
                    conflicts.push(ConflictRecord {
                        row_identity: del.row_identity.clone(),
                        column_name: del
                            .row_identity
                            .pk_values
                            .first()
                            .map(|p| p.column_name.clone())
                            .unwrap_or_default(),
                        kind: ConflictKind::RowAlreadyDeleted,
                        original_value: TypedValue::Text("原记录存在".to_owned()),
                        current_value: TypedValue::Null,
                        intended_value: Some(TypedValue::Text("待删除".to_owned())),
                    });
                    continue;
                };

                let live_map: HashMap<&str, &TypedValue> = live_cells
                    .iter()
                    .map(|c| (c.column_name.as_str(), &c.value))
                    .collect();

                for orig in &del.loaded_original_cells {
                    if orig.value.is_unloaded() {
                        continue;
                    }
                    let current_val = live_map
                        .get(orig.column_name.as_str())
                        .copied()
                        .unwrap_or(&TypedValue::Null);
                    if !typed_values_match_for_conflict(&orig.value, current_val) {
                        conflicts.push(ConflictRecord {
                            row_identity: del.row_identity.clone(),
                            column_name: orig.column_name.clone(),
                            kind: ConflictKind::ValueChanged,
                            original_value: orig.value.clone(),
                            current_value: current_val.clone(),
                            intended_value: Some(TypedValue::Text("待删除".to_owned())),
                        });
                    }
                }
            }
            RowPlanStep::Insert(_) => {}
        }
    }

    if !conflicts.is_empty() {
        let _ = apply_sess.rollback_apply_tx().await;
        let _ = apply_sess.close().await;
        let _ = store.update_change_plan_status(&plan.plan_id, "conflicted");
        let _ = store.finish_task_job(
            &task.task_id,
            TaskStatus::Failed,
            TaskProgress {
                rows_processed: 0,
                total_rows_estimate: Some(total_steps),
                bytes_written: 0,
                elapsed_ms: started.elapsed().as_millis() as u64,
                phase_label: format!("检测到 {} 处并发冲突，整批已回滚", conflicts.len()),
                output_path: None,
            },
        );
        let receipt = store.record_execution_receipt(
            task.task_id.clone(),
            1,
            "conflict_rollback".to_owned(),
            format!(
                "检测到 {} 处并发冲突，整批已回滚（零部分写入）",
                conflicts.len()
            ),
            Some(ErrorCategory::Conflict),
            None,
            None,
            false,
            Some("请审查三值并发冲突，刷新数据后重新修改。".to_owned()),
        )?;

        return Ok(RowApplyOutcome::Conflict {
            task_id: task.task_id,
            receipt_id: receipt.receipt_id,
            conflicts,
        });
    }

    // 7. ADR-0001 Phase 2: All loaded columns verified; execute ONLY changed columns / deletes / inserts.
    let mut inserted: u64 = 0;
    let mut updated: u64 = 0;
    let mut deleted: u64 = 0;

    for step in &plan.steps {
        let exec_res = match step {
            RowPlanStep::Update(upd) => apply_sess
                .execute_row_update(&plan.target, &upd.row_identity, &upd.changed_cells)
                .await
                .map(|n| {
                    updated += n.max(1);
                }),
            RowPlanStep::Delete(del) => apply_sess
                .execute_row_delete(&plan.target, &del.row_identity)
                .await
                .map(|n| {
                    deleted += n.max(1);
                }),
            RowPlanStep::Insert(ins) => apply_sess
                .execute_row_insert(&plan.target, &ins.cells)
                .await
                .map(|n| {
                    inserted += n.max(1);
                }),
        };

        if let Err(err) = exec_res {
            let _ = apply_sess.rollback_apply_tx().await;
            let _ = apply_sess.close().await;
            return Err(fail_apply_task(
                store,
                &plan.plan_id,
                &task.task_id,
                started,
                total_steps,
                "execute_dml",
                err,
            ));
        }
    }

    // 8. Phase 3: Send COMMIT. If transport drops before server ack, enter PendingVerification!
    match apply_sess.commit_apply_tx().await {
        Ok(()) => {
            let _ = apply_sess.close().await;
            store.update_change_plan_status(&plan.plan_id, "applied")?;
            let summary =
                format!("已提交：新增 {inserted} 行 · 修改 {updated} 行 · 删除 {deleted} 行");
            store.finish_task_job(
                &task.task_id,
                TaskStatus::Succeeded,
                TaskProgress {
                    rows_processed: total_steps,
                    total_rows_estimate: Some(total_steps),
                    bytes_written: 0,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    phase_label: summary.clone(),
                    output_path: None,
                },
            )?;
            let receipt = store.record_execution_receipt(
                task.task_id.clone(),
                2,
                "commit".to_owned(),
                summary,
                None,
                None,
                None,
                false,
                None,
            )?;

            Ok(RowApplyOutcome::Committed {
                task_id: task.task_id,
                receipt_id: receipt.receipt_id,
                inserted,
                updated,
                deleted,
            })
        }
        Err(err) if err.category == ErrorCategory::UnknownCommit => {
            let _ = apply_sess.close().await;
            let _ = store.update_change_plan_status(&plan.plan_id, "pending_verification");
            let _ = store.finish_task_job(
                &task.task_id,
                TaskStatus::PendingVerification,
                TaskProgress {
                    rows_processed: total_steps,
                    total_rows_estimate: Some(total_steps),
                    bytes_written: 0,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    phase_label: "提交应答前断线，等待只读核验".to_owned(),
                    output_path: None,
                },
            );

            let expected_summary = build_expected_summary(plan);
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

            let receipt = store.record_execution_receipt(
                task.task_id.clone(),
                2,
                "commit_unknown".to_owned(),
                format!(
                    "发送 COMMIT 后连接断开，已生成对象级待核实项 {}（已锁定本表写入）",
                    verif.verification_id
                ),
                Some(ErrorCategory::UnknownCommit),
                err.server_code,
                err.sqlstate.clone(),
                false,
                Some("请点击「一键只读核验」回读目标表比对实际结果，严禁自动重试。".to_owned()),
            )?;

            Ok(RowApplyOutcome::PendingVerification {
                task_id: task.task_id,
                receipt_id: receipt.receipt_id,
                verification_id: verif.verification_id,
                error: err,
            })
        }
        Err(err) => {
            let _ = apply_sess.rollback_apply_tx().await;
            let _ = apply_sess.close().await;
            Err(fail_apply_task(
                store,
                &plan.plan_id,
                &task.task_id,
                started,
                total_steps,
                "commit_error",
                err,
            ))
        }
    }
}

fn build_expected_summary(plan: &RowChangePlan) -> VerificationExpectedSummary {
    let mut rows = Vec::with_capacity(plan.steps.len());
    for step in &plan.steps {
        match step {
            RowPlanStep::Update(upd) => {
                let changed_names: Vec<&str> = upd
                    .changed_cells
                    .iter()
                    .map(|c| c.column_name.as_str())
                    .collect();
                let original_changed: Vec<NamedTypedValue> = upd
                    .loaded_original_cells
                    .iter()
                    .filter(|c| changed_names.contains(&c.column_name.as_str()))
                    .cloned()
                    .collect();
                rows.push(VerificationExpectedRow {
                    op: VerificationExpectedRowOp::Update,
                    row_identity: Some(upd.row_identity.clone()),
                    original_cells: original_changed,
                    intended_cells: upd.changed_cells.clone(),
                });
            }
            RowPlanStep::Delete(del) => {
                rows.push(VerificationExpectedRow {
                    op: VerificationExpectedRowOp::Delete,
                    row_identity: Some(del.row_identity.clone()),
                    original_cells: del
                        .loaded_original_cells
                        .iter()
                        .filter(|c| !c.value.is_unloaded())
                        .take(4)
                        .cloned()
                        .collect(),
                    intended_cells: Vec::new(),
                });
            }
            RowPlanStep::Insert(ins) => {
                rows.push(VerificationExpectedRow {
                    op: VerificationExpectedRowOp::Insert,
                    row_identity: None,
                    original_cells: Vec::new(),
                    intended_cells: ins.cells.clone(),
                });
            }
        }
    }
    VerificationExpectedSummary {
        schema_v: 1,
        target: Some(plan.target.clone()),
        sql_preview: Some(plan.preview_sql.join("\n")),
        rows,
    }
}

fn fail_apply_task(
    store: &LocalStore,
    plan_id: &str,
    task_id: &str,
    started: Instant,
    total_steps: u64,
    phase: &str,
    err: EngineError,
) -> EngineError {
    let _ = store.update_change_plan_status(plan_id, "failed");
    let _ = store.finish_task_job(
        task_id,
        TaskStatus::Failed,
        TaskProgress {
            rows_processed: 0,
            total_rows_estimate: Some(total_steps),
            bytes_written: 0,
            elapsed_ms: started.elapsed().as_millis() as u64,
            phase_label: format!("阶段 {phase} 失败，事务已回滚"),
            output_path: None,
        },
    );
    let _ = store.record_execution_receipt(
        task_id.to_owned(),
        1,
        phase.to_owned(),
        err.ui_detail.clone(),
        Some(err.category),
        err.server_code,
        err.sqlstate.clone(),
        false,
        Some(err.next_action.clone()),
    );
    err
}
