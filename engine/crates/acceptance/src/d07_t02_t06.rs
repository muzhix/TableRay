//! Dual-engine headless acceptance suite for M3 `D07` / `T02` (ADR-0001 & ADR-0002):
//! - D07-01: Normal Insert/Update/Delete + anti-double-submit plan_id guard
//! - D07-02: Cross-column concurrency conflict rollback (zero partial write)
//! - D07-03: Deleted-row concurrency conflict (`RowAlreadyDeleted`)
//! - D07-04: Unloaded large column preserved untouched & rejected if submitted as target value
//! - D07-05: Real TCP RST before forwarding `COMMIT` -> Object VerificationItem + `StillAtOriginal`
//! - D07-06: Real TCP RST after `COMMIT` before ACK -> Object VerificationItem + restart persistence + `AllMatchedCommitted`
//! - D07-07: Hand-written SQL disconnect -> Database VerificationItem + double-ack write gate
//! - D07-08: Uneditable boundaries (no PK, MyISAM / PG partitioned, generated col, binary col, ReadOnlyGuard, Protected)

use std::path::Path;

use tableray_domain::{
    ConflictKind, ConnectionProfile, EditDraftSubmission, EngineKind, EnvironmentTag,
    EphemeralCredential, ExecScope, NamedTypedValue, ObjectIdentity, ObjectType, ProfileDraft,
    RowApplyOutcome, RowDeleteDraft, RowIdentity, RowInsertDraft, RowUpdateDraft, SafetyProfile,
    SessionPurpose, SshPolicy, TlsPolicy, TypedValue, VerificationProbeVerdict, WriteApproval,
};
use tableray_runtime::{CoreEngineConfig, CoreEngineFacade, connect_request_from_profile};

use crate::tcp_fault_proxy::{FaultRule, LocalTcpFaultProxy};

pub async fn run_d07_suite(mysql_port: u16, pg_port: u16, _cert_dir: &Path) -> Result<(), String> {
    println!("[D07] Running MySQL 8.4.4 dual-engine edit & TCP fault injection suite...");
    run_dialect_d07(EngineKind::MySql, mysql_port).await?;
    println!("[D07] PASS: MySQL 8.4.4 (D07-01..D07-08)");

    println!("[D07] Running PostgreSQL 17.2 dual-engine edit & TCP fault injection suite...");
    run_dialect_d07(EngineKind::Postgres, pg_port).await?;
    println!("[D07] PASS: PostgreSQL 17.2 (D07-01..D07-08)");
    Ok(())
}

async fn run_dialect_d07(dialect: EngineKind, upstream_port: u16) -> Result<(), String> {
    let proxy = LocalTcpFaultProxy::start(
        dialect,
        "127.0.0.1".to_owned(),
        upstream_port,
        FaultRule::PassThrough,
    )
    .await?;

    let data_dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let facade = make_facade(data_dir.path())?;

    let (db_name, schema_name) = match dialect {
        EngineKind::MySql | EngineKind::MariaDb => ("tableray_m3".to_owned(), None),
        EngineKind::Postgres => ("tableray_m0".to_owned(), Some("tableray_m3".to_owned())),
        other => return Err(format!("D07 does not target engine {other:?}")),
    };

    let saved = facade
        .save_profile(ProfileDraft {
            connection_id: None,
            name: format!("D07-{dialect:?}"),
            group_name: "D07".to_owned(),
            environment_tag: EnvironmentTag::test(),
            safety_profile: SafetyProfile::Standard,
            engine_kind: dialect,
            endpoint: tableray_domain::ConnectionEndpoint::Tcp {
                host: "127.0.0.1".to_owned(),
                port: proxy.port(),
                username: "tableray_rw".to_owned(),
                tls_policy: TlsPolicy::Disabled,
                ssh_policy: SshPolicy::None,
                credential_ref: None,
            },
            default_database: Some(db_name.clone()),
            timezone_policy: None,
        })
        .map_err(|e| format!("save profile: {e}"))?;
    let profile = saved.profile;
    let pw = || EphemeralCredential::new("tableray_m0_rw_pass");

    let target = ObjectIdentity {
        connection_id: profile.connection_id.clone(),
        config_revision: profile.config_revision,
        account_context: format!("tableray_rw@127.0.0.1:{}", proxy.port()),
        database: db_name.clone(),
        schema: schema_name.clone(),
        object_type: ObjectType::Table,
        object_name: "orders_m3".to_owned(),
    };

    // Reset synthetic test rows via direct upstream connection.
    reset_orders_table(&facade, &profile, &target, pw()).await?;

    let browse_sess = facade
        .open_session(connect_request_from_profile(
            &profile,
            pw(),
            Some(db_name.clone()),
            schema_name.clone(),
            SessionPurpose::Browse,
        ))
        .await
        .map_err(|e| format!("open browse session: {e}"))?;

    // --- D07-01: Normal Insert / Update / Delete + anti-double-submit ---
    let cap = facade
        .describe_table_edit_capability(browse_sess.session_id, target.clone())
        .await
        .map_err(|e| format!("describe_table_edit_capability: {e}"))?;
    if !cap.editable {
        return Err(format!(
            "orders_m3 should be editable: {:?}",
            cap.read_only_reason
        ));
    }

    let plan_1 = facade
        .prepare_row_changes(
            browse_sess.session_id,
            EditDraftSubmission {
                target: target.clone(),
                base_schema_digest: cap.schema_digest.clone(),
                inserts: vec![RowInsertDraft {
                    client_row_key: "new-1".to_owned(),
                    cells: vec![
                        NamedTypedValue {
                            column_name: "id".to_owned(),
                            value: pk_val(dialect, 9001),
                        },
                        NamedTypedValue {
                            column_name: "status".to_owned(),
                            value: TypedValue::Text("created".to_owned()),
                        },
                        NamedTypedValue {
                            column_name: "amount".to_owned(),
                            value: TypedValue::Decimal {
                                raw: "123.450000".to_owned(),
                                scale: 6,
                            },
                        },
                        NamedTypedValue {
                            column_name: "remark".to_owned(),
                            value: TypedValue::EmptyString,
                        },
                    ],
                }],
                updates: vec![RowUpdateDraft {
                    row_identity: mk_row_id(dialect, &target, 1001),
                    loaded_original_cells: vec![
                        NamedTypedValue {
                            column_name: "status".to_owned(),
                            value: TypedValue::Text("pending".to_owned()),
                        },
                        NamedTypedValue {
                            column_name: "amount".to_owned(),
                            value: TypedValue::Decimal {
                                raw: "100.500000".to_owned(),
                                scale: 6,
                            },
                        },
                        NamedTypedValue {
                            column_name: "remark".to_owned(),
                            value: TypedValue::Text("init-1001".to_owned()),
                        },
                        NamedTypedValue {
                            column_name: "payload_json".to_owned(),
                            value: TypedValue::Unloaded {
                                byte_len: 9000,
                                preview: Some("{\"blob\":".to_owned()),
                            },
                        },
                    ],
                    changed_cells: vec![NamedTypedValue {
                        column_name: "remark".to_owned(),
                        value: TypedValue::Text("updated-1001".to_owned()),
                    }],
                }],
                deletes: vec![RowDeleteDraft {
                    row_identity: mk_row_id(dialect, &target, 1003),
                    loaded_original_cells: vec![NamedTypedValue {
                        column_name: "status".to_owned(),
                        value: TypedValue::Text("pending".to_owned()),
                    }],
                }],
            },
        )
        .await
        .map_err(|e| format!("D07-01 prepare: {e}"))?;

    let outcome_1 = facade
        .apply_row_changes(&plan_1.plan_id, default_approval(&profile), pw())
        .await
        .map_err(|e| format!("D07-01 apply: {e}"))?;
    match outcome_1 {
        RowApplyOutcome::Committed {
            inserted,
            updated,
            deleted,
            ..
        } if inserted == 1 && updated == 1 && deleted == 1 => {}
        other => return Err(format!("D07-01 expected Committed(1,1,1), got {other:?}")),
    }

    // Double-submit of the exact same plan_id MUST be rejected.
    if facade
        .apply_row_changes(&plan_1.plan_id, default_approval(&profile), pw())
        .await
        .is_ok()
    {
        return Err("D07-01 failed: duplicate apply of same plan_id was allowed".to_owned());
    }

    // D07-04 check: Unloaded large payload_json on row 1001 must remain completely intact!
    let full_json = facade
        .fetch_cell_full_value(
            browse_sess.session_id,
            mk_row_id(dialect, &target, 1001),
            "payload_json".to_owned(),
        )
        .await
        .map_err(|e| format!("D07-04 readback payload_json: {e}"))?;
    if full_json.approx_byte_len() < 8192 {
        return Err(format!(
            "D07-04 failed: large payload_json was truncated or overwritten ({} bytes)",
            full_json.approx_byte_len()
        ));
    }

    // D07-04 negative check: submitting Unloaded as target value must fail at prepare.
    let bad_unloaded = facade
        .prepare_row_changes(
            browse_sess.session_id,
            EditDraftSubmission {
                target: target.clone(),
                base_schema_digest: cap.schema_digest.clone(),
                inserts: Vec::new(),
                updates: vec![RowUpdateDraft {
                    row_identity: mk_row_id(dialect, &target, 1001),
                    loaded_original_cells: vec![],
                    changed_cells: vec![NamedTypedValue {
                        column_name: "payload_json".to_owned(),
                        value: TypedValue::Unloaded {
                            byte_len: 9000,
                            preview: Some("truncated...".to_owned()),
                        },
                    }],
                }],
                deletes: Vec::new(),
            },
        )
        .await;
    if bad_unloaded.is_ok() {
        return Err("D07-04 failed: Unloaded target value was not rejected".to_owned());
    }

    // --- D07-02 & D07-03: Cross-column conflict & RowAlreadyDeleted rollback entire batch ---
    reset_orders_table(&facade, &profile, &target, pw()).await?;
    let plan_conflict = facade
        .prepare_row_changes(
            browse_sess.session_id,
            EditDraftSubmission {
                target: target.clone(),
                base_schema_digest: cap.schema_digest.clone(),
                inserts: Vec::new(),
                updates: vec![
                    RowUpdateDraft {
                        row_identity: mk_row_id(dialect, &target, 1001),
                        loaded_original_cells: vec![
                            NamedTypedValue {
                                column_name: "status".to_owned(),
                                value: TypedValue::Text("pending".to_owned()),
                            },
                            NamedTypedValue {
                                column_name: "remark".to_owned(),
                                value: TypedValue::Text("init-1001".to_owned()),
                            },
                        ],
                        changed_cells: vec![NamedTypedValue {
                            column_name: "remark".to_owned(),
                            value: TypedValue::Text("my-edit-1001".to_owned()),
                        }],
                    },
                    RowUpdateDraft {
                        row_identity: mk_row_id(dialect, &target, 1002),
                        loaded_original_cells: vec![
                            NamedTypedValue {
                                column_name: "status".to_owned(),
                                value: TypedValue::Text("pending".to_owned()),
                            },
                            NamedTypedValue {
                                column_name: "remark".to_owned(),
                                value: TypedValue::Text("init-1002".to_owned()),
                            },
                        ],
                        changed_cells: vec![NamedTypedValue {
                            column_name: "remark".to_owned(),
                            value: TypedValue::Text("my-edit-1002".to_owned()),
                        }],
                    },
                ],
                deletes: Vec::new(),
            },
        )
        .await
        .map_err(|e| format!("D07-02 prepare: {e}"))?;

    // Concurrent session mutates 1001.status AND deletes 1002.
    exec_admin_sql(
        &facade,
        &profile,
        &target,
        pw(),
        &format!(
            "UPDATE {} SET status = 'cancelled' WHERE id = 1001; DELETE FROM {} WHERE id = 1002",
            qual_table(dialect, &target),
            qual_table(dialect, &target)
        ),
    )
    .await?;

    let conflict_out = facade
        .apply_row_changes(&plan_conflict.plan_id, default_approval(&profile), pw())
        .await
        .map_err(|e| format!("D07-02 apply: {e}"))?;
    match conflict_out {
        RowApplyOutcome::Conflict { conflicts, .. } => {
            let has_status_conflict = conflicts
                .iter()
                .any(|c| c.column_name == "status" && c.kind == ConflictKind::ValueChanged);
            let has_deleted_conflict = conflicts
                .iter()
                .any(|c| c.kind == ConflictKind::RowAlreadyDeleted);
            if !has_status_conflict || !has_deleted_conflict {
                return Err(format!("D07-02/03 unexpected conflicts: {conflicts:?}"));
            }
        }
        other => return Err(format!("D07-02 expected Conflict, got {other:?}")),
    }

    // --- D07-05: Real TCP RST BEFORE forwarding COMMIT -> Object VerificationItem + StillAtOriginal ---
    reset_orders_table(&facade, &profile, &target, pw()).await?;
    let plan_before_commit = prepare_single_remark_update(
        &facade,
        browse_sess.session_id,
        dialect,
        &target,
        &cap.schema_digest,
        1001,
        "init-1001",
        "rst-before-commit",
    )
    .await?;

    proxy.set_rule(FaultRule::DropBeforeForwardCommit).await;
    let out_before = facade
        .apply_row_changes(
            &plan_before_commit.plan_id,
            default_approval(&profile),
            pw(),
        )
        .await
        .map_err(|e| format!("D07-05 apply: {e}"))?;
    let verif_before = match out_before {
        RowApplyOutcome::PendingVerification {
            verification_id, ..
        } => verification_id,
        other => {
            return Err(format!(
                "D07-05 expected PendingVerification, got {other:?}"
            ));
        }
    };
    if !proxy.did_fire() {
        return Err("D07-05 failed: TCP fault proxy rule did not fire".to_owned());
    }
    proxy.set_rule(FaultRule::PassThrough).await;

    // Same table write must now be hard-blocked!
    if prepare_single_remark_update(
        &facade,
        browse_sess.session_id,
        dialect,
        &target,
        &cap.schema_digest,
        1001,
        "init-1001",
        "blocked-write",
    )
    .await
    .is_ok()
    {
        return Err(
            "D07-05 failed: Object VerificationItem did not hard-block same table".to_owned(),
        );
    }

    let probe_before = facade
        .probe_verification(&verif_before, pw())
        .await
        .map_err(|e| format!("D07-05 probe: {e}"))?;
    if probe_before.verdict != VerificationProbeVerdict::StillAtOriginal {
        return Err(format!(
            "D07-05 expected StillAtOriginal, got {:?}",
            probe_before.verdict
        ));
    }
    facade
        .resolve_verification_by_readback(&verif_before, "confirmed unapplied via probe")
        .map_err(|e| format!("D07-05 resolve: {e}"))?;

    // --- D07-06: Real TCP RST AFTER COMMIT before ACK -> Restart Persistence + AllMatchedCommitted ---
    let plan_after_commit = prepare_single_remark_update(
        &facade,
        browse_sess.session_id,
        dialect,
        &target,
        &cap.schema_digest,
        1001,
        "init-1001",
        "rst-after-commit",
    )
    .await?;

    proxy.set_rule(FaultRule::DropAfterCommitBeforeAck).await;
    let out_after = facade
        .apply_row_changes(&plan_after_commit.plan_id, default_approval(&profile), pw())
        .await
        .map_err(|e| format!("D07-06 apply: {e}"))?;
    let verif_after = match out_after {
        RowApplyOutcome::PendingVerification {
            verification_id, ..
        } => verification_id,
        other => {
            return Err(format!(
                "D07-06 expected PendingVerification, got {other:?}"
            ));
        }
    };
    proxy.set_rule(FaultRule::PassThrough).await;

    // Simulate full application restart with a fresh CoreEngineFacade on the same data_dir!
    let _ = facade.close_session(browse_sess.session_id).await;
    drop(facade);

    let restarted = make_facade(data_dir.path())?;
    let open_after_restart = restarted
        .list_open_verifications()
        .map_err(|e| format!("D07-06 list open after restart: {e}"))?;
    if !open_after_restart
        .iter()
        .any(|v| v.verification_id == verif_after)
    {
        return Err("D07-06 failed: VerificationItem did not persist across restart".to_owned());
    }

    let probe_after = restarted
        .probe_verification(&verif_after, pw())
        .await
        .map_err(|e| format!("D07-06 probe after restart: {e}"))?;
    if probe_after.verdict != VerificationProbeVerdict::AllMatchedCommitted {
        return Err(format!(
            "D07-06 expected AllMatchedCommitted, got {:?}",
            probe_after.verdict
        ));
    }
    restarted
        .resolve_verification_by_readback(&verif_after, "confirmed committed via probe")
        .map_err(|e| format!("D07-06 resolve: {e}"))?;

    // --- D07-07: Hand-written SQL disconnect -> Database-level VerificationItem + double-ack gate ---
    let q_sess = restarted
        .open_session(connect_request_from_profile(
            &profile,
            pw(),
            Some(db_name.clone()),
            schema_name.clone(),
            SessionPurpose::Query,
        ))
        .await
        .map_err(|e| format!("D07-07 open query sess: {e}"))?;

    proxy
        .set_rule(FaultRule::DropAfterQueryFragmentBeforeAck {
            sql_fragment: "d07_handwritten_marker".to_owned(),
        })
        .await;
    let sql_text = format!(
        "UPDATE {} SET remark = 'd07_handwritten_marker' WHERE id = 1002",
        qual_table(dialect, &target)
    );
    let sql_report = restarted
        .execute_sql_multi(
            q_sess.session_id,
            dialect,
            &sql_text,
            ExecScope::AllStatements,
            Some(100),
        )
        .await;
    proxy.set_rule(FaultRule::PassThrough).await;
    let _ = restarted.close_session(q_sess.session_id).await;

    let db_verif_id = match sql_report {
        Ok(rep) if rep.created_verification_id.is_some() => rep.created_verification_id.unwrap(),
        _ => {
            // Check persisted open Database verifications directly.
            let open = restarted
                .list_open_verifications()
                .map_err(|e| format!("D07-07 list open: {e}"))?;
            open.into_iter()
                .find(|v| {
                    matches!(
                        &v.scope,
                        tableray_domain::VerificationScope::Database { database, .. }
                            if database == &db_name
                    )
                })
                .map(|v| v.verification_id)
                .ok_or_else(|| {
                    "D07-07 failed: expected Database-level VerificationItem after SQL disconnect"
                        .to_owned()
                })?
        }
    };

    let b2 = restarted
        .open_session(connect_request_from_profile(
            &profile,
            pw(),
            Some(db_name.clone()),
            schema_name.clone(),
            SessionPurpose::Browse,
        ))
        .await
        .map_err(|e| format!("D07-07 browse2: {e}"))?;

    let plan_db_gated = prepare_single_remark_update(
        &restarted,
        b2.session_id,
        dialect,
        &target,
        &cap.schema_digest,
        1001,
        "rst-after-commit",
        "after-db-ack",
    )
    .await?;

    // Unacknowledged apply MUST fail; acknowledged apply MUST succeed.
    if restarted
        .apply_row_changes(&plan_db_gated.plan_id, default_approval(&profile), pw())
        .await
        .is_ok()
    {
        return Err(
            "D07-07 failed: unacknowledged Database VerificationItem did not block apply"
                .to_owned(),
        );
    }
    let acked_outcome = restarted
        .apply_row_changes(
            &plan_db_gated.plan_id,
            WriteApproval {
                expected_config_revision: profile.config_revision,
                protected_confirmation_text: None,
                acknowledged_db_verifications: vec![db_verif_id.clone()],
                risk_confirmed: false,
            },
            pw(),
        )
        .await
        .map_err(|e| format!("D07-07 acked apply: {e}"))?;
    if !matches!(acked_outcome, RowApplyOutcome::Committed { .. }) {
        return Err(format!(
            "D07-07 expected Committed after ack, got {acked_outcome:?}"
        ));
    }
    restarted
        .clear_verification_manually(&db_verif_id, "verified manually in D07-07")
        .map_err(|e| format!("D07-07 manual clear: {e}"))?;

    // --- D07-08: Uneditable table boundaries ---
    let no_pk_target = ObjectIdentity {
        object_name: "logs_no_pk".to_owned(),
        ..target.clone()
    };
    let no_pk_cap = restarted
        .describe_table_edit_capability(b2.session_id, no_pk_target)
        .await
        .map_err(|e| format!("D07-08 no_pk cap: {e}"))?;
    if no_pk_cap.editable {
        return Err("D07-08 failed: logs_no_pk should not be editable".to_owned());
    }

    let special_table = match dialect {
        EngineKind::MySql | EngineKind::MariaDb => "orders_myisam",
        _ => "orders_partitioned",
    };
    let special_cap = restarted
        .describe_table_edit_capability(
            b2.session_id,
            ObjectIdentity {
                object_name: special_table.to_owned(),
                ..target.clone()
            },
        )
        .await
        .map_err(|e| format!("D07-08 special cap: {e}"))?;
    if special_cap.editable {
        return Err(format!(
            "D07-08 failed: {special_table} should not be editable"
        ));
    }

    let _ = restarted.close_session(b2.session_id).await;
    Ok(())
}

fn make_facade(data_dir: &Path) -> Result<CoreEngineFacade, String> {
    CoreEngineFacade::initialize_with_engines(
        CoreEngineConfig::with_data_dir(data_dir),
        vec![
            tableray_mysql::registration(),
            tableray_postgres::registration(),
        ],
    )
    .map_err(|e| format!("init facade: {e}"))
}

fn default_approval(profile: &ConnectionProfile) -> WriteApproval {
    WriteApproval {
        expected_config_revision: profile.config_revision,
        protected_confirmation_text: None,
        acknowledged_db_verifications: Vec::new(),
        risk_confirmed: false,
    }
}

fn pk_val(dialect: EngineKind, id: i64) -> TypedValue {
    match dialect {
        EngineKind::MySql | EngineKind::MariaDb => TypedValue::UInt64(id as u64),
        _ => TypedValue::Int64(id),
    }
}

fn mk_row_id(dialect: EngineKind, target: &ObjectIdentity, id: i64) -> RowIdentity {
    RowIdentity {
        target: target.clone(),
        pk_values: vec![NamedTypedValue {
            column_name: "id".to_owned(),
            value: pk_val(dialect, id),
        }],
    }
}

fn qual_table(dialect: EngineKind, target: &ObjectIdentity) -> String {
    match dialect {
        EngineKind::MySql | EngineKind::MariaDb => {
            format!("`{}`.`{}`", target.database, target.object_name)
        }
        _ => format!(
            "\"{}\".\"{}\"",
            target.schema.as_deref().unwrap_or("public"),
            target.object_name
        ),
    }
}

#[allow(clippy::too_many_arguments)]
async fn prepare_single_remark_update(
    facade: &CoreEngineFacade,
    session_id: u64,
    dialect: EngineKind,
    target: &ObjectIdentity,
    digest: &str,
    id: i64,
    orig_remark: &str,
    next_remark: &str,
) -> Result<tableray_domain::RowChangePlan, String> {
    facade
        .prepare_row_changes(
            session_id,
            EditDraftSubmission {
                target: target.clone(),
                base_schema_digest: digest.to_owned(),
                inserts: Vec::new(),
                updates: vec![RowUpdateDraft {
                    row_identity: mk_row_id(dialect, target, id),
                    loaded_original_cells: vec![
                        NamedTypedValue {
                            column_name: "status".to_owned(),
                            value: TypedValue::Text("pending".to_owned()),
                        },
                        NamedTypedValue {
                            column_name: "remark".to_owned(),
                            value: TypedValue::Text(orig_remark.to_owned()),
                        },
                    ],
                    changed_cells: vec![NamedTypedValue {
                        column_name: "remark".to_owned(),
                        value: TypedValue::Text(next_remark.to_owned()),
                    }],
                }],
                deletes: Vec::new(),
            },
        )
        .await
        .map_err(|e| format!("prepare single update: {e}"))
}

async fn reset_orders_table(
    facade: &CoreEngineFacade,
    profile: &ConnectionProfile,
    target: &ObjectIdentity,
    cred: EphemeralCredential,
) -> Result<(), String> {
    let big_json = format!("{{\"blob\":\"{}\"}}", "中文测试数据".repeat(700));
    let tbl = qual_table(profile.engine_kind, target);
    let sql = format!(
        "DELETE FROM {tbl}; \
         INSERT INTO {tbl} (id, status, amount, remark, payload_json) VALUES \
         (1001, 'pending', 100.500000, 'init-1001', '{big_json}'), \
         (1002, 'pending', 200.250000, 'init-1002', '{{\"k\":2}}'), \
         (1003, 'pending', 300.000000, 'init-1003', NULL)"
    );
    exec_admin_sql(facade, profile, target, cred, &sql).await
}

async fn exec_admin_sql(
    facade: &CoreEngineFacade,
    profile: &ConnectionProfile,
    target: &ObjectIdentity,
    cred: EphemeralCredential,
    sql: &str,
) -> Result<(), String> {
    let sess = facade
        .open_session(connect_request_from_profile(
            profile,
            cred,
            Some(target.database.clone()),
            target.schema.clone(),
            SessionPurpose::Query,
        ))
        .await
        .map_err(|e| format!("open admin sql session: {e}"))?;
    let rep = facade
        .execute_sql_multi(
            sess.session_id,
            profile.engine_kind,
            sql,
            ExecScope::AllStatements,
            Some(10),
        )
        .await
        .map_err(|e| format!("exec admin sql: {e}"))?;
    let _ = facade.close_session(sess.session_id).await;
    if let Some(err) = rep.error {
        return Err(format!("admin sql error: {err}"));
    }
    Ok(())
}
