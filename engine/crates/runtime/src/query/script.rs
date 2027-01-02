use std::sync::atomic::Ordering;
use std::time::Instant;

use tableray_domain::{
    EngineError, EngineKind, ErrorCategory, ExecScope, ExecutionPhase, KnownEffect, SafetyProfile,
    ScriptFailedStatement, ScriptRunReport, ScriptSkippedStatement, ScriptStatementOutcome,
    SqlStatementSpan, TaskKind, TaskProgress, TaskStatus, TransactionState,
    VerificationExpectedSummary, VerificationScope, VerificationSourceKind,
    split_sql_statements_with_profile,
};

use crate::CoreEngineFacade;

fn sql_preview_snippet(sql: &str) -> String {
    let compact: String = sql.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for (idx, ch) in compact.chars().enumerate() {
        if idx >= 120 {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

fn to_skipped(spans: &[SqlStatementSpan], start_idx: usize) -> Vec<ScriptSkippedStatement> {
    spans[start_idx..]
        .iter()
        .enumerate()
        .map(|(offset, span)| ScriptSkippedStatement {
            index: (start_idx + offset + 1) as u32,
            sql_preview: sql_preview_snippet(&span.text),
            start_line: span.start.line,
            start_col: span.start.column,
        })
        .collect()
}

/// Runs a multi-statement SQL script statement-by-statement on an existing `Query` session
/// (`blueprint.md §5.2`, `M4-05`).
///
/// Hard invariants:
/// - NEVER wraps the script in an implicit `BEGIN...COMMIT`.
/// - Stops immediately on the first statement error (fail-fast).
/// - Produces an honest three-part report: `executed`, `failed`, `skipped`.
/// - On disconnect without terminal acknowledgement, persists a `Database`-level `VerificationItem`.
pub async fn execute_script_run(
    facade: &CoreEngineFacade,
    session_id: u64,
    connection_id: tableray_domain::ConnectionId,
    engine_kind: EngineKind,
    full_sql: &str,
    row_cap: Option<u64>,
) -> Result<ScriptRunReport, EngineError> {
    let profile = facade.lexer_profile(engine_kind)?;
    let spans = split_sql_statements_with_profile(profile, full_sql, ExecScope::AllStatements)?;
    if spans.is_empty() {
        return Err(EngineError::new(
            ErrorCategory::Syntax,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "脚本中没有可执行的 SQL 语句。",
            "请输入至少一条有效 SQL 语句后再运行整份脚本。",
        ));
    }

    let status_snap = facade.sessions.session_status(session_id).await?;
    let safety_profile = facade
        .store
        .get_profile(&connection_id.0)?
        .map(|p| p.safety_profile)
        .unwrap_or(SafetyProfile::Standard);
    let mut active_database = status_snap.current_database.clone().unwrap_or_default();
    let total_statements = spans.len() as u32;
    let started = Instant::now();
    let scope_summary = format!(
        "SQL 脚本执行（{} 条语句，数据库 {}）",
        total_statements,
        if active_database.is_empty() {
            "(default)"
        } else {
            active_database.as_str()
        }
    );

    let task = facade.store.create_task_job(
        TaskKind::ScriptRun,
        connection_id.clone(),
        None,
        scope_summary,
        TaskProgress {
            rows_processed: 0,
            total_rows_estimate: Some(u64::from(total_statements)),
            bytes_written: 0,
            elapsed_ms: 0,
            phase_label: format!("正在执行第 1 / {total_statements} 条语句"),
            output_path: None,
        },
    )?;
    let cancel_flag = facade.tasks.register_cancellable(task.task_id.clone());

    let mut executed: Vec<ScriptStatementOutcome> = Vec::with_capacity(spans.len());
    let mut last_tx_state = status_snap.transaction_state;

    for (idx, span) in spans.iter().enumerate() {
        let stmt_index = (idx + 1) as u32;

        if cancel_flag.load(Ordering::SeqCst) {
            facade.tasks.unregister(&task.task_id);
            let skipped = to_skipped(&spans, idx);
            let elapsed = started.elapsed().as_millis() as u64;
            let _ = facade.store.finish_task_job(
                &task.task_id,
                TaskStatus::Cancelled,
                TaskProgress {
                    rows_processed: executed.len() as u64,
                    total_rows_estimate: Some(u64::from(total_statements)),
                    bytes_written: 0,
                    elapsed_ms: elapsed,
                    phase_label: format!(
                        "已取消（已执行 {} 条，未执行 {} 条）",
                        executed.len(),
                        skipped.len()
                    ),
                    output_path: None,
                },
            );
            let _ = facade.store.record_execution_receipt(
                task.task_id.clone(),
                stmt_index,
                "script_cancelled".to_owned(),
                format!("已执行 {} 条，未执行 {} 条", executed.len(), skipped.len()),
                Some(ErrorCategory::Cancelled),
                None,
                None,
                false,
                None,
            );
            return Ok(ScriptRunReport {
                task_id: task.task_id,
                total_statements,
                executed,
                failed: None,
                skipped,
                cancelled: true,
                unknown_after_disconnect: false,
                verification_id: None,
                final_transaction_state: last_tx_state,
                total_duration_ms: elapsed,
            });
        }

        let stmt_started = Instant::now();
        let exec_res = facade
            .sessions
            .execute_sql_multi(session_id, vec![span.clone()], row_cap)
            .await;

        match exec_res {
            Ok(multi) => {
                last_tx_state = multi.transaction_state;
                if let Some(ref db) = multi.current_database
                    && !db.is_empty()
                {
                    active_database = db.clone();
                }
                if let Some(err) = multi.error {
                    let is_unknown =
                        multi.disconnected_unknown || err.category == ErrorCategory::UnknownCommit;
                    return finish_script_error(
                        facade,
                        &task.task_id,
                        &connection_id,
                        &active_database,
                        safety_profile,
                        total_statements,
                        executed,
                        &spans,
                        idx,
                        err,
                        is_unknown,
                        multi.created_verification_id,
                        last_tx_state,
                        started,
                    );
                }

                let affected_rows = multi
                    .result_sets
                    .iter()
                    .filter_map(|rs| rs.rows_affected)
                    .reduce(|a, b| a + b);
                let result_row_count = if multi.result_sets.is_empty() {
                    None
                } else {
                    Some(
                        multi
                            .result_sets
                            .iter()
                            .map(|rs| rs.rows.len() as u64)
                            .sum(),
                    )
                };

                executed.push(ScriptStatementOutcome {
                    index: stmt_index,
                    sql_preview: sql_preview_snippet(&span.text),
                    start_line: span.start.line,
                    start_col: span.start.column,
                    duration_ms: stmt_started.elapsed().as_millis() as u64,
                    affected_rows,
                    result_row_count,
                });

                let _ = facade.store.update_task_progress(
                    &task.task_id,
                    TaskProgress {
                        rows_processed: executed.len() as u64,
                        total_rows_estimate: Some(u64::from(total_statements)),
                        bytes_written: 0,
                        elapsed_ms: started.elapsed().as_millis() as u64,
                        phase_label: format!(
                            "已执行 {} / {total_statements} 条语句",
                            executed.len()
                        ),
                        output_path: None,
                    },
                );
            }
            Err(err) => {
                let is_unknown = err.category == ErrorCategory::UnknownCommit
                    || err.category == ErrorCategory::Network;
                return finish_script_error(
                    facade,
                    &task.task_id,
                    &connection_id,
                    &active_database,
                    safety_profile,
                    total_statements,
                    executed,
                    &spans,
                    idx,
                    err,
                    is_unknown,
                    None,
                    TransactionState::Unknown,
                    started,
                );
            }
        }
    }

    facade.tasks.unregister(&task.task_id);
    let elapsed = started.elapsed().as_millis() as u64;
    let _ = facade.store.finish_task_job(
        &task.task_id,
        TaskStatus::Succeeded,
        TaskProgress {
            rows_processed: executed.len() as u64,
            total_rows_estimate: Some(u64::from(total_statements)),
            bytes_written: 0,
            elapsed_ms: elapsed,
            phase_label: format!("脚本执行完成（共 {total_statements} 条语句）"),
            output_path: None,
        },
    );
    let _ = facade.store.record_execution_receipt(
        task.task_id.clone(),
        total_statements,
        "script_completed".to_owned(),
        format!("共执行 {total_statements} 条语句全部成功"),
        None,
        None,
        None,
        false,
        None,
    );

    Ok(ScriptRunReport {
        task_id: task.task_id,
        total_statements,
        executed,
        failed: None,
        skipped: Vec::new(),
        cancelled: false,
        unknown_after_disconnect: false,
        verification_id: None,
        final_transaction_state: last_tx_state,
        total_duration_ms: elapsed,
    })
}

#[allow(clippy::too_many_arguments)]
fn finish_script_error(
    facade: &CoreEngineFacade,
    task_id: &str,
    connection_id: &tableray_domain::ConnectionId,
    active_database: &str,
    safety_profile: SafetyProfile,
    total_statements: u32,
    executed: Vec<ScriptStatementOutcome>,
    spans: &[SqlStatementSpan],
    failed_idx: usize,
    error: EngineError,
    unknown_after_disconnect: bool,
    existing_verification_id: Option<String>,
    final_tx_state: TransactionState,
    started: Instant,
) -> Result<ScriptRunReport, EngineError> {
    facade.tasks.unregister(task_id);
    let span = &spans[failed_idx];
    let stmt_index = (failed_idx + 1) as u32;
    let skipped = to_skipped(spans, failed_idx + 1);
    let elapsed = started.elapsed().as_millis() as u64;

    let verification_id = if unknown_after_disconnect {
        let vid = if let Some(existing) = existing_verification_id {
            existing
        } else {
            let preview = if safety_profile == SafetyProfile::Standard {
                format!(
                    "脚本第 {stmt_index}/{total_statements} 条语句（行 {} 列 {}）在收到终态前断线：{}",
                    span.start.line,
                    span.start.column,
                    sql_preview_snippet(&span.text)
                )
            } else {
                let kw = span.leading_keyword.as_deref().unwrap_or("SQL");
                format!(
                    "脚本第 {stmt_index}/{total_statements} 条语句（行 {} 列 {}，首词 {kw}）在收到终态前断线（受保护档位已脱敏原文）",
                    span.start.line, span.start.column
                )
            };
            let expected = VerificationExpectedSummary {
                schema_v: 1,
                target: None,
                sql_preview: Some(preview),
                rows: Vec::new(),
            };
            let expected_json = serde_json::to_string(&expected).unwrap_or_default();
            let verif = facade.store.create_verification_item(
                VerificationSourceKind::TaskJob,
                task_id.to_owned(),
                VerificationScope::Database {
                    connection_id: connection_id.clone(),
                    database: active_database.to_owned(),
                },
                expected_json,
            )?;
            verif.verification_id
        };
        let _ = facade.store.finish_task_job(
            task_id,
            TaskStatus::PendingVerification,
            TaskProgress {
                rows_processed: executed.len() as u64,
                total_rows_estimate: Some(u64::from(total_statements)),
                bytes_written: 0,
                elapsed_ms: elapsed,
                phase_label: format!("第 {stmt_index} 条语句断线，状态待核实"),
                output_path: None,
            },
        );
        Some(vid)
    } else {
        let _ = facade.store.finish_task_job(
            task_id,
            TaskStatus::Failed,
            TaskProgress {
                rows_processed: executed.len() as u64,
                total_rows_estimate: Some(u64::from(total_statements)),
                bytes_written: 0,
                elapsed_ms: elapsed,
                phase_label: format!(
                    "第 {stmt_index} 条语句失败（已执行 {} 条，未执行 {} 条）",
                    executed.len(),
                    skipped.len()
                ),
                output_path: None,
            },
        );
        None
    };

    let _ = facade.store.record_execution_receipt(
        task_id.to_owned(),
        stmt_index,
        if unknown_after_disconnect {
            "script_pending_verification".to_owned()
        } else {
            "script_failed".to_owned()
        },
        format!(
            "已执行 {} 条，第 {stmt_index} 条失败，未执行 {} 条",
            executed.len(),
            skipped.len()
        ),
        Some(error.category),
        error.server_code,
        error.sqlstate.clone(),
        false,
        None,
    );

    Ok(ScriptRunReport {
        task_id: task_id.to_owned(),
        total_statements,
        executed,
        failed: Some(ScriptFailedStatement {
            index: stmt_index,
            sql_preview: sql_preview_snippet(&span.text),
            start_line: span.start.line,
            start_col: span.start.column,
            error,
        }),
        skipped,
        cancelled: false,
        unknown_after_disconnect,
        verification_id,
        final_transaction_state: final_tx_state,
        total_duration_ms: elapsed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sql_preview_snippet_compacts_whitespace_and_truncates() {
        let long_sql = format!("SELECT   {}\nFROM   orders", "a,".repeat(80));
        let preview = sql_preview_snippet(&long_sql);
        assert!(preview.starts_with("SELECT a,"));
        assert!(preview.ends_with('…'));
        assert!(preview.chars().count() <= 121);
    }

    #[test]
    fn to_skipped_preserves_one_based_indices_and_coordinates() {
        let spans = tableray_domain::split_sql_statements(
            EngineKind::Postgres,
            "SELECT 1;\nINSERT INTO t VALUES (2);\nSELECT 3;",
            ExecScope::AllStatements,
        )
        .expect("split");
        let skipped = to_skipped(&spans, 1);
        assert_eq!(skipped.len(), 2);
        assert_eq!(skipped[0].index, 2);
        assert_eq!(skipped[0].start_line, 2);
        assert_eq!(skipped[1].index, 3);
        assert_eq!(skipped[1].start_line, 3);
    }
}
