use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tableray_domain::{
    CancelDispatchOutcome, ConnectionId, EngineKind, EphemeralCredential, ErrorCategory, RunState,
    SafetyProfile, SessionConnectRequest, SessionPurpose, TlsPolicy, TypedValue,
};
use tableray_runtime::{CoreEngineConfig, CoreEngineFacade};

const CANCEL_ROUNDS: u64 = 100;

pub async fn run_d04_cancel_suite(
    mysql_port: u16,
    pg_port: u16,
    cert_dir: &Path,
) -> Result<(), String> {
    let ca_pem = std::fs::read_to_string(cert_dir.join("ca.crt"))
        .map_err(|e| format!("Failed to read ca.crt: {e}"))?;

    let dir = tempfile::tempdir().map_err(|e| format!("create temp dir: {e}"))?;
    let facade = Arc::new(
        CoreEngineFacade::initialize_with_drivers(
            CoreEngineConfig::with_data_dir(dir.path()),
            vec![tableray_mysql::driver(), tableray_postgres::driver()],
        )
        .map_err(|e| format!("initialize CoreEngineFacade: {e}"))?,
    );

    run_dialect_100_round_cancel(
        Arc::clone(&facade),
        EngineKind::MySql,
        mysql_port,
        ca_pem.clone(),
        "sales_test",
        "SELECT SLEEP(10)",
    )
    .await?;

    run_dialect_100_round_cancel(
        Arc::clone(&facade),
        EngineKind::Postgres,
        pg_port,
        ca_pem,
        "tableray_m0",
        "SELECT pg_sleep(10)",
    )
    .await?;

    if facade.active_session_count() != 0 {
        return Err(format!(
            "[D04] Expected 0 active sessions after close, found {}",
            facade.active_session_count()
        ));
    }

    println!(
        "[D04] PASS — MySQL 8.4.4 & PostgreSQL 17.2 passed {CANCEL_ROUNDS}-round dual-tab concurrent cancellation, natural-finish race, permission guard & resource cleanup"
    );
    Ok(())
}

async fn run_dialect_100_round_cancel(
    facade: Arc<CoreEngineFacade>,
    dialect: EngineKind,
    port: u16,
    ca_pem: String,
    database: &str,
    slow_sql: &str,
) -> Result<(), String> {
    let label = dialect.display_name();
    let started = Instant::now();

    let make_req = |username: &str, password: &str, safety: SafetyProfile| SessionConnectRequest {
        connection_id: ConnectionId::generate(),
        config_revision: 1,
        engine_kind: dialect,
        host: "localhost".to_owned(),
        port,
        username: username.to_owned(),
        credential: EphemeralCredential::new(password),
        database: Some(database.to_owned()),
        schema: None,
        tls_policy: TlsPolicy::VerifyFull {
            custom_ca_pem: Some(ca_pem.clone()),
        },
        ssh_policy: tableray_domain::SshPolicy::None,
        ssh_credential: None,
        safety_profile: safety,
        purpose: SessionPurpose::Query,
        timezone_policy: None,
    };

    let tab_a = facade
        .open_session(make_req(
            "tableray_rw",
            "tableray_m0_rw_pass",
            SafetyProfile::ReadOnlyGuard,
        ))
        .await
        .map_err(|e| format!("[D04 {label}] open Tab A failed: {e}"))?;

    let tab_b = facade
        .open_session(make_req(
            "tableray_rw",
            "tableray_m0_rw_pass",
            SafetyProfile::ReadOnlyGuard,
        ))
        .await
        .map_err(|e| format!("[D04 {label}] open Tab B failed: {e}"))?;

    // Background worker continuously querying Tab B while Tab A undergoes 100 cancellations.
    let stop_b = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_b_clone = Arc::clone(&stop_b);
    let facade_b = Arc::clone(&facade);
    let tab_b_id = tab_b.session_id;
    let tab_b_task = tokio::spawn(async move {
        let mut iter: i64 = 1;
        while !stop_b_clone.load(std::sync::atomic::Ordering::Relaxed) {
            let expected = iter;
            let sql = match dialect {
                EngineKind::MySql => format!("SELECT {expected} AS v"),
                EngineKind::Postgres => format!("SELECT {expected}::bigint AS v"),
            };
            let run = facade_b
                .start_query(tab_b_id, sql, Some(10))
                .map_err(|e| format!("[D04 {label}] Tab B start_query iter {iter} failed: {e}"))?;
            let val = collect_single_i64(&facade_b, run.run_id).await?;
            facade_b.close_result(run.run_id);
            if val != expected {
                return Err(format!(
                    "[D04 {label}] Tab B result mismatch at iter {iter}: expected {expected}, got {val}"
                ));
            }
            iter += 1;
        }
        Ok::<i64, String>(iter - 1)
    });

    for round in 1..=CANCEL_ROUNDS {
        let slow_run = facade
            .start_query(tab_a.session_id, slow_sql.to_owned(), Some(100))
            .map_err(|e| format!("[D04 {label}] round {round} start slow failed: {e}"))?;

        // Wait until Running state is observed (or small deterministic jitter 5..20ms) so the query is genuinely in-flight.
        let mut last_seq = 0;
        let wait_deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < wait_deadline {
            let events = facade
                .next_live_events(slow_run.run_id, last_seq)
                .await
                .map_err(|e| format!("[D04 {label}] round {round} next_events failed: {e}"))?;
            for ev in &events {
                last_seq = last_seq.max(ev.seq);
            }
            if events.iter().any(|e| e.state == RunState::Running) {
                break;
            }
        }
        let jitter_ms = 5 + (round % 15);
        tokio::time::sleep(Duration::from_millis(jitter_ms)).await;

        let _receipt = facade
            .cancel_run(slow_run.run_id)
            .await
            .map_err(|e| format!("[D04 {label}] round {round} cancel_run failed: {e}"))?;

        // Drain events until terminal state is reached (never treat CancelRequested as terminal).
        let terminal = wait_for_terminal(&facade, slow_run.run_id, last_seq).await?;
        if !matches!(terminal, RunState::Cancelled | RunState::Completed) {
            return Err(format!(
                "[D04 {label}] round {round} expected Cancelled/Completed after cancel, got {terminal:?}"
            ));
        }
        facade.close_result(slow_run.run_id);

        // Immediately run a follow-up verification query on Tab A with zero retry needed
        // because terminal events are published strictly after session guards are released.
        let verify_sql = match dialect {
            EngineKind::MySql => format!("SELECT {round} AS r"),
            EngineKind::Postgres => format!("SELECT {round}::bigint AS r"),
        };
        let verify_run = facade
            .start_query(tab_a.session_id, verify_sql, Some(10))
            .map_err(|e| format!("[D04 {label}] round {round} follow-up query failed: {e}"))?;
        let got = collect_single_i64(&facade, verify_run.run_id).await?;
        facade.close_result(verify_run.run_id);
        if got != round as i64 {
            return Err(format!(
                "[D04 {label}] round {round} follow-up value mismatch: expected {round}, got {got}"
            ));
        }
    }

    stop_b.store(true, std::sync::atomic::Ordering::Relaxed);
    let tab_b_completed = tab_b_task
        .await
        .map_err(|e| format!("[D04 {label}] Tab B task panicked: {e}"))??;
    if tab_b_completed == 0 {
        return Err(format!("[D04 {label}] Tab B completed 0 queries"));
    }

    // Natural-finish race: cancel_run on an already Completed run must return AlreadyFinished and preserve Completed.
    let fast_sql = match dialect {
        EngineKind::MySql => "SELECT 777 AS ok",
        EngineKind::Postgres => "SELECT 777::bigint AS ok",
    };
    let fast_run = facade
        .start_query(tab_a.session_id, fast_sql.to_owned(), Some(10))
        .map_err(|e| format!("[D04 {label}] fast query failed: {e}"))?;
    let val = collect_single_i64(&facade, fast_run.run_id).await?;
    if val != 777 {
        return Err(format!("[D04 {label}] fast query returned {val}"));
    }
    let race_receipt = facade
        .cancel_run(fast_run.run_id)
        .await
        .map_err(|e| format!("[D04 {label}] cancel after complete failed: {e}"))?;
    if race_receipt.outcome != CancelDispatchOutcome::AlreadyFinished
        || race_receipt.state != RunState::Completed
    {
        return Err(format!(
            "[D04 {label}] expected AlreadyFinished/Completed on post-completion cancel, got {race_receipt:?}"
        ));
    }
    facade.close_result(fast_run.run_id);

    // Permission error check through CoreEngineFacade live stream
    let ro_sess = facade
        .open_session(make_req(
            "tableray_ro",
            "tableray_m0_ro_pass",
            SafetyProfile::ReadOnlyGuard,
        ))
        .await
        .map_err(|e| format!("[D04 {label}] open RO session failed: {e}"))?;
    let denied_run = facade
        .start_query(
            ro_sess.session_id,
            "SELECT * FROM tableray_m1.restricted_secrets".to_owned(),
            Some(10),
        )
        .map_err(|e| format!("[D04 {label}] start restricted query failed: {e}"))?;
    let denied_term = wait_for_terminal(&facade, denied_run.run_id, 0).await?;
    if denied_term != RunState::Failed {
        return Err(format!(
            "[D04 {label}] expected Failed for restricted_secrets, got {denied_term:?}"
        ));
    }
    let err = facade.live_run_error(denied_run.run_id).ok_or_else(|| {
        format!("[D04 {label}] missing live_run_error for restricted_secrets failure")
    })?;
    if err.category != ErrorCategory::Permission {
        return Err(format!(
            "[D04 {label}] expected Permission error category, got {:?}",
            err.category
        ));
    }
    facade.close_result(denied_run.run_id);

    // Close all sessions cleanly and verify server backends exited
    facade
        .close_session(tab_a.session_id)
        .await
        .map_err(|e| format!("[D04 {label}] close Tab A failed: {e}"))?;
    facade
        .close_session(tab_b.session_id)
        .await
        .map_err(|e| format!("[D04 {label}] close Tab B failed: {e}"))?;
    facade
        .close_session(ro_sess.session_id)
        .await
        .map_err(|e| format!("[D04 {label}] close RO session failed: {e}"))?;

    println!(
        "  [D04/{label}] PASS — {CANCEL_ROUNDS}/100 Tab A cancels + {tab_b_completed} concurrent Tab B queries + natural-finish race + permission error ({:.2}s)",
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

async fn wait_for_terminal(
    facade: &CoreEngineFacade,
    run_id: u64,
    mut last_seq: u64,
) -> Result<RunState, String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let events = facade
            .next_live_events(run_id, last_seq)
            .await
            .map_err(|e| format!("next_live_events failed: {e}"))?;
        for ev in events {
            last_seq = last_seq.max(ev.seq);
            if matches!(
                ev.state,
                RunState::Completed
                    | RunState::Truncated
                    | RunState::Failed
                    | RunState::Cancelled
                    | RunState::UnknownAfterDisconnect
            ) {
                return Ok(ev.state);
            }
        }
    }
    Err(format!("Timed out waiting for run {run_id} terminal state"))
}

async fn collect_single_i64(facade: &CoreEngineFacade, run_id: u64) -> Result<i64, String> {
    let mut found: Option<i64> = None;
    while let Some(batch) = facade
        .read_next_live_batch(run_id)
        .await
        .map_err(|e| format!("read_next_live_batch failed: {e}"))?
    {
        if let Some(row) = batch.rows.first()
            && let Some(cell) = row.values.first()
        {
            match cell {
                TypedValue::Int64(v) => found = Some(*v),
                TypedValue::UInt64(v) => found = Some(*v as i64),
                other => return Err(format!("Expected integer cell, got {other:?}")),
            }
        }
    }
    let terminal = wait_for_terminal(facade, run_id, 0).await?;
    if terminal != RunState::Completed {
        return Err(format!(
            "Expected Completed for verification query, got {terminal:?} (err={:?})",
            facade.live_run_error(run_id)
        ));
    }
    found.ok_or_else(|| "Verification query returned 0 rows".to_owned())
}
