use std::collections::{HashMap, HashSet};

use tableray_domain::{
    ConnectionProfile, DatabaseDriver, EngineError, EphemeralCredential, ErrorCategory,
    ExecutionPhase, KnownEffect, ObjectIdentity, SafetyProfile, SessionGeneration, SessionPurpose,
    TypedValue, VerificationExpectedRowOp, VerificationExpectedSummary, VerificationProbeResult,
    VerificationProbeVerdict, VerificationRowProbeDetail, VerificationRowProbeStatus,
    VerificationScope, VerificationStatus, WriteApproval,
};

use crate::connection::connect_request_from_profile_with_ssh;
use crate::grid::compare::typed_values_match_for_conflict;
use crate::storage::LocalStore;

/// Checks ADR-0002 tiered write gates during lock-free plan preparation:
/// - `Object` scope matching `target` -> HARD BLOCK.
/// - `Database` scope matching `(connection_id, database)` -> returns open verification IDs
///   that MUST be explicitly acknowledged before `apply`.
pub fn check_prepare_gates(
    store: &LocalStore,
    target: &ObjectIdentity,
) -> Result<Vec<String>, EngineError> {
    let open = store.list_open_verifications()?;
    let mut db_ids = Vec::new();

    for item in open {
        match &item.scope {
            VerificationScope::Object { target: blocked } => {
                if same_object_scope(blocked, target) {
                    return Err(EngineError::new(
                        ErrorCategory::Conflict,
                        ExecutionPhase::Prepare,
                        KnownEffect::Unknown,
                        false,
                        format!(
                            "目标表 `{}` 存在未核实的待核实项（{}），已硬阻断同表写入。",
                            format_object_label(target),
                            item.verification_id
                        ),
                        "请先在任务中心或顶部横幅完成「一键只读核验」或带原因手动消警后再修改本表。",
                    ));
                }
            }
            VerificationScope::Database {
                connection_id,
                database,
            } => {
                if *connection_id == target.connection_id && *database == target.database {
                    db_ids.push(item.verification_id);
                }
            }
        }
    }

    Ok(db_ids)
}

/// Checks ADR-0002 tiered write gates AND `SafetyProfile::Protected` confirmation right before apply.
pub fn check_apply_gates(
    store: &LocalStore,
    profile: &ConnectionProfile,
    target: &ObjectIdentity,
    approval: &WriteApproval,
) -> Result<(), EngineError> {
    let open_db_ids = check_prepare_gates(store, target)?;

    if !open_db_ids.is_empty() {
        let acked: HashSet<&str> = approval
            .acknowledged_db_verifications
            .iter()
            .map(String::as_str)
            .collect();
        let missing: Vec<String> = open_db_ids
            .into_iter()
            .filter(|id| !acked.contains(id.as_str()))
            .collect();
        if !missing.is_empty() {
            return Err(EngineError::new(
                ErrorCategory::Conflict,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!(
                    "当前库 `{}` 存在 {} 项未决手写 SQL 待核实项（{}），须经二次知情确认后方可发起写入。",
                    target.database,
                    missing.len(),
                    missing.join(", ")
                ),
                "请在审查面板勾选已知晓未决库级待核实项，或先完成核验消警。",
            ));
        }
    }

    if profile.safety_profile == SafetyProfile::Protected {
        let provided = approval
            .protected_confirmation_text
            .as_deref()
            .map(str::trim)
            .unwrap_or("");
        let matches_db = !target.database.is_empty() && provided == target.database;
        let matches_name = !profile.name.is_empty() && provided == profile.name;
        if !matches_db && !matches_name {
            return Err(EngineError::new(
                ErrorCategory::Permission,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!(
                    "受保护环境（Protected）：请输入目标库名 `{}`（或连接名 `{}`）确认提交。",
                    target.database, profile.name
                ),
                "请在审查面板准确输入目标库名后再提交。",
            ));
        }
    }

    Ok(())
}

/// Executes a read-only verification probe against the live target database using a dedicated
/// `SessionPurpose::Browse` connection (never holds write locks) and compares actual values
/// against `expected_summary_json` (`ADR-0002`).
pub async fn probe_verification_inner(
    store: &LocalStore,
    driver: &dyn DatabaseDriver,
    profile: &ConnectionProfile,
    verification_id: &str,
    credential: EphemeralCredential,
    ssh_credential: Option<EphemeralCredential>,
) -> Result<VerificationProbeResult, EngineError> {
    let item = store.get_verification(verification_id)?.ok_or_else(|| {
        EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Readback,
            KnownEffect::None,
            false,
            format!("未找到待核实项 {verification_id}。"),
            "请刷新待核实列表。",
        )
    })?;

    if item.status != VerificationStatus::Open {
        return Ok(VerificationProbeResult {
            verification_id: item.verification_id,
            verdict: VerificationProbeVerdict::MixedOrNeedsManualCheck,
            summary: "该待核实项已消警，无需重复核验。".to_owned(),
            row_details: Vec::new(),
        });
    }

    let expected: VerificationExpectedSummary = serde_json::from_str(&item.expected_summary_json)
        .unwrap_or(VerificationExpectedSummary {
            schema_v: 1,
            target: None,
            sql_preview: Some(item.expected_summary_json.clone()),
            rows: Vec::new(),
        });

    let Some(target) = expected.target.clone().or_else(|| match &item.scope {
        VerificationScope::Object { target } => Some(target.clone()),
        VerificationScope::Database { .. } => None,
    }) else {
        return Ok(VerificationProbeResult {
            verification_id: item.verification_id,
            verdict: VerificationProbeVerdict::MixedOrNeedsManualCheck,
            summary: "该项为手写 SQL 产生的库级待核实项，无法自动定位单表行，请结合 SQL 上下文执行只读查询确认后手动消警。".to_owned(),
            row_details: Vec::new(),
        });
    };

    if expected.rows.is_empty() {
        return Ok(VerificationProbeResult {
            verification_id: item.verification_id,
            verdict: VerificationProbeVerdict::MixedOrNeedsManualCheck,
            summary: "缺少逐行预期主键摘要，请直接刷新目标表确认数据现状后再手动消警。".to_owned(),
            row_details: Vec::new(),
        });
    }

    let connect_req = connect_request_from_profile_with_ssh(
        profile,
        credential,
        ssh_credential,
        Some(target.database.clone()),
        target.schema.clone(),
        SessionPurpose::Browse,
    );
    let mut browse_sess = driver.connect(connect_req, SessionGeneration(1)).await?;

    let mut details = Vec::with_capacity(expected.rows.len());
    let mut matched_intended_count = 0_usize;
    let mut matched_original_count = 0_usize;

    for row in &expected.rows {
        let Some(row_id) = &row.row_identity else {
            details.push(VerificationRowProbeDetail {
                op: row.op,
                row_identity: None,
                status: VerificationRowProbeStatus::NeedsManualCheck,
                expected_cells: row.intended_cells.clone(),
                actual_cells: Vec::new(),
                note: "新增行未指定显式主键，请按业务字段只读查询确认是否已插入。".to_owned(),
            });
            continue;
        };

        let mut cols: Vec<String> = row_id
            .pk_values
            .iter()
            .map(|p| p.column_name.clone())
            .collect();
        for c in row.original_cells.iter().chain(row.intended_cells.iter()) {
            if !c.value.is_unloaded() && !cols.contains(&c.column_name) {
                cols.push(c.column_name.clone());
            }
        }

        let live_opt = browse_sess
            .read_row_by_pk_readonly(&target, row_id, &cols)
            .await?;

        match row.op {
            VerificationExpectedRowOp::Update => match live_opt {
                Some(actual_cells) => {
                    let live_map: HashMap<&str, &TypedValue> = actual_cells
                        .iter()
                        .map(|c| (c.column_name.as_str(), &c.value))
                        .collect();
                    let all_match_intended = row.intended_cells.iter().all(|c| {
                        live_map
                            .get(c.column_name.as_str())
                            .is_some_and(|v| typed_values_match_for_conflict(&c.value, v))
                    });
                    let all_match_original = !row.original_cells.is_empty()
                        && row.original_cells.iter().all(|c| {
                            live_map
                                .get(c.column_name.as_str())
                                .is_some_and(|v| typed_values_match_for_conflict(&c.value, v))
                        });

                    if all_match_intended {
                        matched_intended_count += 1;
                        details.push(VerificationRowProbeDetail {
                            op: row.op,
                            row_identity: Some(row_id.clone()),
                            status: VerificationRowProbeStatus::MatchedIntended,
                            expected_cells: row.intended_cells.clone(),
                            actual_cells,
                            note: "当前数据库值与拟修改目标一致（已生效）。".to_owned(),
                        });
                    } else if all_match_original {
                        matched_original_count += 1;
                        details.push(VerificationRowProbeDetail {
                            op: row.op,
                            row_identity: Some(row_id.clone()),
                            status: VerificationRowProbeStatus::MatchedOriginal,
                            expected_cells: row.intended_cells.clone(),
                            actual_cells,
                            note: "当前数据库值仍为修改前原值（未生效）。".to_owned(),
                        });
                    } else {
                        details.push(VerificationRowProbeDetail {
                            op: row.op,
                            row_identity: Some(row_id.clone()),
                            status: VerificationRowProbeStatus::Diverged,
                            expected_cells: row.intended_cells.clone(),
                            actual_cells,
                            note: "当前数据库值既非原值也非拟修改值（可能已被其他会话改动）。"
                                .to_owned(),
                        });
                    }
                }
                None => {
                    details.push(VerificationRowProbeDetail {
                        op: row.op,
                        row_identity: Some(row_id.clone()),
                        status: VerificationRowProbeStatus::Diverged,
                        expected_cells: row.intended_cells.clone(),
                        actual_cells: Vec::new(),
                        note: "目标记录当前已不存在（可能已被删除）。".to_owned(),
                    });
                }
            },
            VerificationExpectedRowOp::Delete => match live_opt {
                None => {
                    matched_intended_count += 1;
                    details.push(VerificationRowProbeDetail {
                        op: row.op,
                        row_identity: Some(row_id.clone()),
                        status: VerificationRowProbeStatus::MatchedIntended,
                        expected_cells: Vec::new(),
                        actual_cells: Vec::new(),
                        note: "目标记录已不存在（删除已生效）。".to_owned(),
                    });
                }
                Some(actual_cells) => {
                    matched_original_count += 1;
                    details.push(VerificationRowProbeDetail {
                        op: row.op,
                        row_identity: Some(row_id.clone()),
                        status: VerificationRowProbeStatus::MatchedOriginal,
                        expected_cells: Vec::new(),
                        actual_cells,
                        note: "目标记录依然存在（删除未生效）。".to_owned(),
                    });
                }
            },
            VerificationExpectedRowOp::Insert => match live_opt {
                Some(actual_cells) => {
                    matched_intended_count += 1;
                    details.push(VerificationRowProbeDetail {
                        op: row.op,
                        row_identity: Some(row_id.clone()),
                        status: VerificationRowProbeStatus::MatchedIntended,
                        expected_cells: row.intended_cells.clone(),
                        actual_cells,
                        note: "目标主键记录已存在（新增已生效）。".to_owned(),
                    });
                }
                None => {
                    matched_original_count += 1;
                    details.push(VerificationRowProbeDetail {
                        op: row.op,
                        row_identity: Some(row_id.clone()),
                        status: VerificationRowProbeStatus::MatchedOriginal,
                        expected_cells: row.intended_cells.clone(),
                        actual_cells: Vec::new(),
                        note: "目标主键记录不存在（新增未生效）。".to_owned(),
                    });
                }
            },
        }
    }

    let _ = browse_sess.close().await;

    let total = details.len();
    let (verdict, summary) = if total > 0 && matched_intended_count == total {
        (
            VerificationProbeVerdict::AllMatchedCommitted,
            format!(
                "只读回读核验完成：{total}/{total} 行均与拟提交结果一致，上次提交已在服务端生效，请勿重复提交；确认后可消警解锁。"
            ),
        )
    } else if total > 0 && matched_original_count == total {
        (
            VerificationProbeVerdict::StillAtOriginal,
            format!(
                "只读回读核验完成：{total}/{total} 行均保持修改前原值，上次提交未在服务端生效；确认消警后可重新核对并提交。"
            ),
        )
    } else {
        (
            VerificationProbeVerdict::MixedOrNeedsManualCheck,
            "只读回读显示部分行存在偏差或无显式主键，请逐行人工核对后再决定消警。".to_owned(),
        )
    };

    Ok(VerificationProbeResult {
        verification_id: item.verification_id,
        verdict,
        summary,
        row_details: details,
    })
}

fn same_object_scope(a: &ObjectIdentity, b: &ObjectIdentity) -> bool {
    a.connection_id == b.connection_id
        && a.database == b.database
        && a.schema == b.schema
        && a.object_name == b.object_name
}

fn format_object_label(target: &ObjectIdentity) -> String {
    match &target.schema {
        Some(schema) => format!("{}.{}.{}", target.database, schema, target.object_name),
        None => format!("{}.{}", target.database, target.object_name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tableray_domain::{
        ConnectionId, EngineKind, EnvironmentTag, ObjectType, SshPolicy, TlsPolicy,
        VerificationSourceKind,
    };

    fn sample_profile(safety: SafetyProfile) -> ConnectionProfile {
        ConnectionProfile {
            connection_id: ConnectionId("conn_gate".to_owned()),
            name: "Staging PG".to_owned(),
            group_name: "Test".to_owned(),
            environment_tag: EnvironmentTag::staging(),
            safety_profile: safety,
            engine_kind: EngineKind::Postgres,
            endpoint: tableray_domain::ConnectionEndpoint::Tcp {
                host: "127.0.0.1".to_owned(),
                port: 15432,
                username: "tableray".to_owned(),
                tls_policy: TlsPolicy::Disabled,
                ssh_policy: SshPolicy::None,
                credential_ref: None,
            },
            default_database: Some("sales".to_owned()),
            timezone_policy: None,
            config_revision: 1,
            updated_at: "2026-12-27T00:00:00Z".to_owned(),
        }
    }

    fn sample_target(table: &str) -> ObjectIdentity {
        ObjectIdentity {
            connection_id: ConnectionId("conn_gate".to_owned()),
            config_revision: 1,
            account_context: "tableray@127.0.0.1".to_owned(),
            database: "sales".to_owned(),
            schema: Some("public".to_owned()),
            object_type: ObjectType::Table,
            object_name: table.to_owned(),
        }
    }

    #[test]
    fn object_verification_hard_blocks_same_table_only_and_database_requires_acknowledgement() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LocalStore::open(dir.path()).expect("open");
        let profile = sample_profile(SafetyProfile::Protected);
        let orders = sample_target("orders");
        let customers = sample_target("customers");

        // 1. Object verification on `orders` hard-blocks `orders` but not `customers`.
        let obj_v = store
            .create_verification_item(
                VerificationSourceKind::TaskJob,
                "task_1".to_owned(),
                VerificationScope::Object {
                    target: orders.clone(),
                },
                "{}".to_owned(),
            )
            .expect("create obj verif");

        assert!(check_prepare_gates(&store, &orders).is_err());
        assert!(check_prepare_gates(&store, &customers).is_ok());

        // 2. Database verification on `sales` requires explicit acknowledgement token.
        let db_v = store
            .create_verification_item(
                VerificationSourceKind::QueryRun,
                "run_9".to_owned(),
                VerificationScope::Database {
                    connection_id: profile.connection_id.clone(),
                    database: "sales".to_owned(),
                },
                "{}".to_owned(),
            )
            .expect("create db verif");

        let unacked = WriteApproval {
            expected_config_revision: 1,
            protected_confirmation_text: Some("sales".to_owned()),
            acknowledged_db_verifications: Vec::new(),
            risk_confirmed: false,
        };
        assert!(check_apply_gates(&store, &profile, &customers, &unacked).is_err());

        // 3. Protected environment rejects mismatched confirmation text even if db verif is acked.
        let wrong_protected = WriteApproval {
            expected_config_revision: 1,
            protected_confirmation_text: Some("wrong_db".to_owned()),
            acknowledged_db_verifications: vec![db_v.verification_id.clone()],
            risk_confirmed: false,
        };
        assert!(check_apply_gates(&store, &profile, &customers, &wrong_protected).is_err());

        // 4. Acked db verif + exact Protected db name passes for `customers`, still hard-blocks `orders`.
        let valid_approval = WriteApproval {
            expected_config_revision: 1,
            protected_confirmation_text: Some("sales".to_owned()),
            acknowledged_db_verifications: vec![db_v.verification_id.clone()],
            risk_confirmed: false,
        };
        assert!(check_apply_gates(&store, &profile, &customers, &valid_approval).is_ok());
        assert!(check_apply_gates(&store, &profile, &orders, &valid_approval).is_err());

        // 5. Resolving Object verification by readback immediately unblocks `orders`.
        store
            .resolve_verification_by_readback(&obj_v.verification_id, "confirmed")
            .expect("resolve");
        assert!(check_apply_gates(&store, &profile, &orders, &valid_approval).is_ok());
    }
}
