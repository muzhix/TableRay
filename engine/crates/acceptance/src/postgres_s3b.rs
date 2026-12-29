use std::path::Path;
use std::time::{Duration, Instant};

use tableray_domain::{
    EphemeralCredential, ErrorCategory, SafetyProfile, SessionGeneration, TlsPolicy,
    TransactionState, TypedValue,
};
use tableray_postgres::{PostgresConnectParams, PostgresSession};

pub async fn run_postgres_s3b_suite(port: u16, cert_dir: &Path) -> Result<(), String> {
    let start = Instant::now();
    let trusted_ca = std::fs::read_to_string(cert_dir.join("ca.crt"))
        .map_err(|e| format!("failed reading ca.crt: {e}"))?;
    let untrusted_ca = std::fs::read_to_string(cert_dir.join("untrusted-ca.crt"))
        .map_err(|e| format!("failed reading untrusted-ca.crt: {e}"))?;

    println!("[S3b] 1/5 Verifying SCRAM-SHA-256 auth, RO account, and 4-tier rustls tls_policy...");
    verify_auth_and_four_tier_tls(port, &trusted_ca, &untrusted_ca).await?;

    println!(
        "[S3b] 2/5 Verifying Extended Query RowStream, NUMERIC/TIMESTAMPTZ/BYTEA/UUID/JSONB, unknown OIDs & multi-schema..."
    );
    verify_extended_query_types_and_schemas(port, &trusted_ca).await?;

    println!(
        "[S3b] 3/5 Verifying protocol CancelToken (20 rounds) + pg_cancel_backend fallback..."
    );
    verify_cancel_token_and_backend_cancel(port, &trusted_ca).await?;

    println!("[S3b] 4/5 Verifying InTransactionAborted (25P02) tracking and ROLLBACK recovery...");
    verify_in_transaction_aborted(port, &trusted_ca).await?;

    println!("[S3b] 5/5 Verifying ReadOnlyGuard server enforcement (25006)...");
    verify_readonly_guard(port, &trusted_ca).await?;

    println!(
        "[S3b] PASS — all 5 PostgreSQL 17.2 verification suites passed in {:.2}s",
        start.elapsed().as_secs_f64()
    );
    Ok(())
}

fn base_params(
    host: &str,
    port: u16,
    user: &str,
    pass: &str,
    tls_policy: TlsPolicy,
    safety_profile: SafetyProfile,
) -> PostgresConnectParams {
    PostgresConnectParams {
        connection_id: tableray_domain::ConnectionId("conn_s3b_pg".to_owned()),
        config_revision: 1,
        host: host.to_owned(),
        port,
        user: user.to_owned(),
        password: EphemeralCredential::new(pass),
        database: "tableray_m0".to_owned(),
        tls_policy,
        ssh_policy: tableray_domain::SshPolicy::None,
        ssh_credential: None,
        safety_profile,
    }
}

async fn verify_auth_and_four_tier_tls(
    port: u16,
    trusted_ca: &str,
    untrusted_ca: &str,
) -> Result<(), String> {
    // Bad SCRAM-SHA-256 credentials -> Auth error
    let bad_auth = PostgresSession::connect(
        base_params(
            "localhost",
            port,
            "tableray_rw",
            "wrong_password_123",
            TlsPolicy::VerifyFull {
                custom_ca_pem: Some(trusted_ca.to_owned()),
            },
            SafetyProfile::Standard,
        ),
        SessionGeneration(1),
    )
    .await;
    match bad_auth {
        Ok(_) => return Err("Expected wrong password to fail SCRAM-SHA-256 auth".to_owned()),
        Err(err) => {
            if err.category != ErrorCategory::Auth {
                return Err(format!(
                    "Expected Auth error category for wrong PG password, got {:?}: {}",
                    err.category, err.ui_detail
                ));
            }
        }
    }

    // RO account SELECT passes, INSERT rejected with Permission (42501)
    let mut ro_sess = PostgresSession::connect(
        base_params(
            "localhost",
            port,
            "tableray_ro",
            "tableray_m0_ro_pass",
            TlsPolicy::VerifyFull {
                custom_ca_pem: Some(trusted_ca.to_owned()),
            },
            SafetyProfile::Standard,
        ),
        SessionGeneration(1),
    )
    .await
    .map_err(|e| format!("RO account failed to connect: {e}"))?;
    let ro_read = ro_sess
        .query_extended("SELECT count(*) FROM public.type_matrix")
        .await
        .map_err(|e| format!("RO SELECT failed: {e}"))?;
    if ro_read.rows.len() != 1 {
        return Err("Expected 1 row from RO count(*)".to_owned());
    }
    match ro_sess
        .query_extended("INSERT INTO public.scratch_runs (run_tag, payload) VALUES ('ro_no', 'x')")
        .await
    {
        Ok(_) => return Err("RO account unexpectedly succeeded on INSERT".to_owned()),
        Err(err) => {
            if err.category != ErrorCategory::Permission {
                return Err(format!(
                    "Expected Permission error for RO write, got {:?}",
                    err.category
                ));
            }
        }
    }
    ro_sess.close().await;

    // 1. VerifyFull(localhost) -> PASS + ssl=true
    let s_full = PostgresSession::connect(
        base_params(
            "localhost",
            port,
            "tableray_rw",
            "tableray_m0_rw_pass",
            TlsPolicy::VerifyFull {
                custom_ca_pem: Some(trusted_ca.to_owned()),
            },
            SafetyProfile::Standard,
        ),
        SessionGeneration(1),
    )
    .await
    .map_err(|e| format!("PG VerifyFull(localhost) failed: {e}"))?;
    let (ssl, cipher) = s_full
        .is_ssl_active()
        .await
        .map_err(|e| format!("pg_stat_ssl failed: {e}"))?;
    if !ssl || cipher.is_empty() {
        return Err("PG VerifyFull connected without active SSL!".to_owned());
    }
    println!("      VerifyFull(localhost): PASS (cipher={cipher})");
    s_full.close().await;

    // 2. VerifyFull(127.0.0.1) -> MUST FAIL (SAN is DNS:localhost only)
    if PostgresSession::connect(
        base_params(
            "127.0.0.1",
            port,
            "tableray_rw",
            "tableray_m0_rw_pass",
            TlsPolicy::VerifyFull {
                custom_ca_pem: Some(trusted_ca.to_owned()),
            },
            SafetyProfile::Standard,
        ),
        SessionGeneration(2),
    )
    .await
    .is_ok()
    {
        return Err("PG VerifyFull(127.0.0.1) MUST reject hostname mismatch!".to_owned());
    }
    println!("      VerifyFull(127.0.0.1 hostname mismatch): BLOCKED as required");

    // 3. VerifyCa(127.0.0.1) with trusted CA -> MUST PASS + ssl=true
    let s_ca = PostgresSession::connect(
        base_params(
            "127.0.0.1",
            port,
            "tableray_rw",
            "tableray_m0_rw_pass",
            TlsPolicy::VerifyCa {
                custom_ca_pem: Some(trusted_ca.to_owned()),
            },
            SafetyProfile::Standard,
        ),
        SessionGeneration(3),
    )
    .await
    .map_err(|e| format!("PG VerifyCa(127.0.0.1) failed: {e}"))?;
    let (ssl, cipher) = s_ca
        .is_ssl_active()
        .await
        .map_err(|e| format!("pg_stat_ssl failed: {e}"))?;
    if !ssl {
        return Err("PG VerifyCa connected without active SSL!".to_owned());
    }
    println!("      VerifyCa(127.0.0.1): PASS (cipher={cipher})");
    s_ca.close().await;

    // 4. VerifyCa(localhost) with untrusted CA -> MUST FAIL
    if PostgresSession::connect(
        base_params(
            "localhost",
            port,
            "tableray_rw",
            "tableray_m0_rw_pass",
            TlsPolicy::VerifyCa {
                custom_ca_pem: Some(untrusted_ca.to_owned()),
            },
            SafetyProfile::Standard,
        ),
        SessionGeneration(4),
    )
    .await
    .is_ok()
    {
        return Err("PG VerifyCa(untrusted CA) MUST reject invalid CA chain!".to_owned());
    }
    println!("      VerifyCa(untrusted CA): BLOCKED as required");

    // 5. RequiredNoVerify(127.0.0.1) -> MUST PASS + ssl=true
    let s_req = PostgresSession::connect(
        base_params(
            "127.0.0.1",
            port,
            "tableray_rw",
            "tableray_m0_rw_pass",
            TlsPolicy::RequiredNoVerify,
            SafetyProfile::Standard,
        ),
        SessionGeneration(5),
    )
    .await
    .map_err(|e| format!("PG RequiredNoVerify failed: {e}"))?;
    let (ssl, cipher) = s_req
        .is_ssl_active()
        .await
        .map_err(|e| format!("pg_stat_ssl failed: {e}"))?;
    if !ssl {
        return Err("PG RequiredNoVerify did not negotiate SSL!".to_owned());
    }
    println!("      RequiredNoVerify(127.0.0.1): PASS (cipher={cipher})");
    s_req.close().await;

    // 6. Disabled -> MUST PASS + ssl=false
    let s_plain = PostgresSession::connect(
        base_params(
            "127.0.0.1",
            port,
            "tableray_rw",
            "tableray_m0_rw_pass",
            TlsPolicy::Disabled,
            SafetyProfile::Standard,
        ),
        SessionGeneration(6),
    )
    .await
    .map_err(|e| format!("PG Disabled TLS failed: {e}"))?;
    let (ssl, _) = s_plain
        .is_ssl_active()
        .await
        .map_err(|e| format!("pg_stat_ssl failed: {e}"))?;
    if ssl {
        return Err("PG Disabled unexpectedly negotiated SSL!".to_owned());
    }
    println!("      Disabled(127.0.0.1): PASS (plaintext verified)");
    s_plain.close().await;

    Ok(())
}

async fn verify_extended_query_types_and_schemas(
    port: u16,
    trusted_ca: &str,
) -> Result<(), String> {
    let mut sess = PostgresSession::connect(
        base_params(
            "localhost",
            port,
            "tableray_rw",
            "tableray_m0_rw_pass",
            TlsPolicy::VerifyFull {
                custom_ca_pem: Some(trusted_ca.to_owned()),
            },
            SafetyProfile::Standard,
        ),
        SessionGeneration(1),
    )
    .await
    .map_err(|e| format!("connect failed: {e}"))?;

    let rs = sess
        .query_extended(
            "SELECT id, i64_col, num_col, txt_col, ts_col, tstz_col, bytea_col, uuid_col, jsonb_col, status_enum, amount_comp, large_txt \
             FROM public.type_matrix ORDER BY id ASC",
        )
        .await
        .map_err(|e| format!("type_matrix query failed: {e}"))?;

    if rs.columns.len() != 12 || rs.rows.len() != 3 {
        return Err(format!(
            "Expected 12 cols x 3 rows, got {} x {}",
            rs.columns.len(),
            rs.rows.len()
        ));
    }

    let r1 = &rs.rows[0].values;
    assert_eq_val(&r1[1], &TypedValue::Int64(i64::MIN), "i64_col row 1")?;
    assert_eq_val(
        &r1[2],
        &TypedValue::Decimal {
            raw: "12345678901234567890.000100".to_owned(),
            scale: 6,
        },
        "num_col row 1",
    )?;
    assert_eq_val(
        &r1[3],
        &TypedValue::Text("TableRay 中文测试 🚀".to_owned()),
        "txt_col row 1",
    )?;
    assert_eq_val(
        &r1[4],
        &TypedValue::Temporal {
            raw: "2026-12-26 12:34:56.654321".to_owned(),
            precision: 6,
            tz_context: "none".to_owned(),
        },
        "ts_col row 1",
    )?;
    match &r1[5] {
        TypedValue::Temporal {
            raw,
            precision,
            tz_context,
        } => {
            if raw != "2026-12-26 04:34:56.123456" || *precision != 6 || tz_context.is_empty() {
                return Err(format!("Unexpected TIMESTAMPTZ(6): {:?}", r1[5]));
            }
        }
        other => return Err(format!("Expected Temporal for tstz_col, got {other:?}")),
    }
    assert_eq_val(
        &r1[6],
        &TypedValue::Blob {
            bytes: vec![0xFF, 0x00, 0xFE, 0x80, 0x01, 0x02, 0x03],
            total_len: 7,
        },
        "bytea_col row 1",
    )?;
    assert_eq_val(
        &r1[7],
        &TypedValue::Text("019402e5-8c4a-7a3b-9f12-1234567890ab".to_owned()),
        "uuid_col row 1",
    )?;
    match &r1[8] {
        TypedValue::Text(s) if s.contains("\"env\"") && s.contains("中文多行") => {}
        other => return Err(format!("Unexpected JSONB value: {other:?}")),
    }
    // Custom enum & composite OIDs must decode cleanly to TypedValue::Unknown preserving raw bytes
    match &r1[9] {
        TypedValue::Unknown {
            raw_bytes,
            dialect_type,
        } if !raw_bytes.is_empty() && dialect_type.contains("order_status_enum") => {}
        other => {
            return Err(format!(
                "Expected Unknown for custom enum OID, got {other:?}"
            ));
        }
    }
    match &r1[10] {
        TypedValue::Unknown {
            raw_bytes,
            dialect_type,
        } if !raw_bytes.is_empty() && dialect_type.contains("money_amount") => {}
        other => return Err(format!("Expected Unknown for composite OID, got {other:?}")),
    }
    match &r1[11] {
        TypedValue::Unloaded { byte_len, preview } if *byte_len == 6000 && preview.is_some() => {}
        other => {
            return Err(format!(
                "Expected Unloaded for 6000-byte text, got {other:?}"
            ));
        }
    }

    // EmptyString vs Null + negative NUMERIC
    assert_eq_val(
        &rs.rows[1].values[3],
        &TypedValue::EmptyString,
        "txt_col row 2",
    )?;
    assert_eq_val(&rs.rows[2].values[3], &TypedValue::Null, "txt_col row 3")?;
    assert_eq_val(
        &rs.rows[2].values[2],
        &TypedValue::Decimal {
            raw: "-99999999999999999999.999999".to_owned(),
            scale: 6,
        },
        "negative num_col row 3",
    )?;

    // Empty table retains full column headers with 0 rows
    let empty_rs = sess
        .query_extended("SELECT id, label, created_at FROM public.empty_table")
        .await
        .map_err(|e| format!("empty_table failed: {e}"))?;
    if empty_rs.columns.len() != 3 || !empty_rs.rows.is_empty() {
        return Err("Expected 3 columns and 0 rows for public.empty_table".to_owned());
    }

    // Multi-schema same table name (`public.orders` vs `audit.orders`)
    let pub_orders = sess
        .query_extended("SELECT origin_schema FROM public.orders WHERE id = 1001")
        .await
        .map_err(|e| format!("public.orders failed: {e}"))?;
    let aud_orders = sess
        .query_extended("SELECT origin_schema FROM audit.orders WHERE id = 1001")
        .await
        .map_err(|e| format!("audit.orders failed: {e}"))?;
    assert_eq_val(
        &pub_orders.rows[0].values[0],
        &TypedValue::Text("public".to_owned()),
        "public.orders",
    )?;
    assert_eq_val(
        &aud_orders.rows[0].values[0],
        &TypedValue::Text("audit".to_owned()),
        "audit.orders",
    )?;

    sess.close().await;
    Ok(())
}

async fn verify_cancel_token_and_backend_cancel(port: u16, trusted_ca: &str) -> Result<(), String> {
    let mut sess_a = PostgresSession::connect(
        base_params(
            "localhost",
            port,
            "tableray_rw",
            "tableray_m0_rw_pass",
            TlsPolicy::VerifyFull {
                custom_ca_pem: Some(trusted_ca.to_owned()),
            },
            SafetyProfile::Standard,
        ),
        SessionGeneration(1),
    )
    .await
    .map_err(|e| format!("connect sess_a: {e}"))?;

    let mut sess_b = PostgresSession::connect(
        base_params(
            "localhost",
            port,
            "tableray_rw",
            "tableray_m0_rw_pass",
            TlsPolicy::VerifyFull {
                custom_ca_pem: Some(trusted_ca.to_owned()),
            },
            SafetyProfile::Standard,
        ),
        SessionGeneration(1),
    )
    .await
    .map_err(|e| format!("connect sess_b: {e}"))?;

    let ctrl = PostgresSession::connect(
        base_params(
            "localhost",
            port,
            "tableray_rw",
            "tableray_m0_rw_pass",
            TlsPolicy::VerifyFull {
                custom_ca_pem: Some(trusted_ca.to_owned()),
            },
            SafetyProfile::Standard,
        ),
        SessionGeneration(1),
    )
    .await
    .map_err(|e| format!("connect ctrl: {e}"))?;

    let cancel_a = sess_a.cancel_handle();
    let pid_a = sess_a.backend_pid();

    // 20 rounds via protocol CancelToken over TLS
    for round in 1..=20_u32 {
        let cancel_fut = async {
            tokio::time::sleep(Duration::from_millis(40)).await;
            cancel_a.cancel_query().await
        };
        let query_a = sess_a.query_extended("SELECT pg_sleep(10)");
        let query_b = sess_b.query_extended("SELECT 42::bigint AS healthy_b");

        let (res_a, res_b, res_cancel) = tokio::join!(query_a, query_b, cancel_fut);
        res_cancel.map_err(|e| format!("round {round} CancelToken failed: {e}"))?;

        let b_out = res_b.map_err(|e| format!("round {round} session B disrupted: {e}"))?;
        assert_eq_val(
            &b_out.rows[0].values[0],
            &TypedValue::Int64(42),
            "session B healthy",
        )?;

        match res_a {
            Ok(_) => return Err(format!("round {round} pg_sleep(10) was not cancelled!")),
            Err(err) => {
                if err.category != ErrorCategory::Cancelled
                    || err.sqlstate.as_deref() != Some("57014")
                {
                    return Err(format!(
                        "round {round} expected Cancelled/57014, got {:?}/{:?}",
                        err.category, err.sqlstate
                    ));
                }
            }
        }

        // Verify session A recovers cleanly for subsequent queries.
        let follow_up = sess_a
            .query_extended("SELECT 100::bigint AS post_cancel_ok")
            .await
            .map_err(|e| format!("round {round} post-cancel reuse failed: {e}"))?;
        assert_eq_val(
            &follow_up.rows[0].values[0],
            &TypedValue::Int64(100),
            "post-cancel reuse",
        )?;
    }

    // Also verify independent Control session `pg_cancel_backend(pid_a)` fallback once.
    let backend_cancel = async {
        tokio::time::sleep(Duration::from_millis(40)).await;
        ctrl.pg_cancel_backend(pid_a).await
    };
    let (res_a, res_ctrl) =
        tokio::join!(sess_a.query_extended("SELECT pg_sleep(10)"), backend_cancel);
    let signaled = res_ctrl.map_err(|e| format!("pg_cancel_backend failed: {e}"))?;
    if !signaled {
        return Err("pg_cancel_backend returned false".to_owned());
    }
    match res_a {
        Err(err) if err.sqlstate.as_deref() == Some("57014") => {}
        other => {
            return Err(format!(
                "Expected 57014 from pg_cancel_backend, got {other:?}"
            ));
        }
    }

    sess_a.close().await;
    sess_b.close().await;
    ctrl.close().await;
    Ok(())
}

async fn verify_in_transaction_aborted(port: u16, trusted_ca: &str) -> Result<(), String> {
    let mut sess = PostgresSession::connect(
        base_params(
            "localhost",
            port,
            "tableray_rw",
            "tableray_m0_rw_pass",
            TlsPolicy::VerifyFull {
                custom_ca_pem: Some(trusted_ca.to_owned()),
            },
            SafetyProfile::Standard,
        ),
        SessionGeneration(1),
    )
    .await
    .map_err(|e| format!("connect failed: {e}"))?;

    if sess.transaction_state() != TransactionState::AutoCommit {
        return Err("Expected initial TransactionState::AutoCommit".to_owned());
    }

    sess.query_extended("BEGIN")
        .await
        .map_err(|e| format!("BEGIN failed: {e}"))?;
    if sess.transaction_state() != TransactionState::InTransaction {
        return Err("Expected TransactionState::InTransaction after BEGIN".to_owned());
    }

    // Trigger division by zero inside transaction -> enters InTransactionAborted
    let err1 = sess.query_extended("SELECT 1 / 0").await;
    if err1.is_ok() {
        return Err("Expected SELECT 1/0 to fail".to_owned());
    }
    if sess.transaction_state() != TransactionState::InTransactionAborted {
        return Err(format!(
            "Expected InTransactionAborted after failed stmt in tx, got {:?}",
            sess.transaction_state()
        ));
    }

    // Subsequent statement inside aborted tx must fail with SQLSTATE 25P02
    match sess.query_extended("SELECT 1").await {
        Ok(_) => return Err("Expected SELECT 1 inside aborted tx to fail with 25P02".to_owned()),
        Err(err) => {
            if err.sqlstate.as_deref() != Some("25P02") {
                return Err(format!("Expected SQLSTATE 25P02, got {:?}", err.sqlstate));
            }
        }
    }

    // Explicit ROLLBACK returns cleanly to AutoCommit
    sess.query_extended("ROLLBACK")
        .await
        .map_err(|e| format!("ROLLBACK failed: {e}"))?;
    if sess.transaction_state() != TransactionState::AutoCommit {
        return Err("Expected AutoCommit after ROLLBACK".to_owned());
    }

    let ok_res = sess
        .query_extended("SELECT 7::bigint")
        .await
        .map_err(|e| format!("Post-rollback SELECT failed: {e}"))?;
    assert_eq_val(
        &ok_res.rows[0].values[0],
        &TypedValue::Int64(7),
        "post-rollback select",
    )?;

    sess.close().await;
    Ok(())
}

async fn verify_readonly_guard(port: u16, trusted_ca: &str) -> Result<(), String> {
    let mut sess = PostgresSession::connect(
        base_params(
            "localhost",
            port,
            "tableray_rw",
            "tableray_m0_rw_pass",
            TlsPolicy::VerifyFull {
                custom_ca_pem: Some(trusted_ca.to_owned()),
            },
            SafetyProfile::ReadOnlyGuard,
        ),
        SessionGeneration(1),
    )
    .await
    .map_err(|e| format!("ReadOnlyGuard connect failed: {e}"))?;

    match sess
        .query_extended(
            "INSERT INTO public.scratch_runs (run_tag, payload) VALUES ('pg_ro_guard_blocked', 'x')",
        )
        .await
    {
        Ok(_) => return Err("ReadOnlyGuard unexpectedly allowed INSERT on PostgreSQL!".to_owned()),
        Err(err) => {
            if err.sqlstate.as_deref() != Some("25006") || err.category != ErrorCategory::Permission
            {
                return Err(format!(
                    "Expected SQLSTATE 25006 / Permission under ReadOnlyGuard, got {:?}/{:?}",
                    err.sqlstate, err.category
                ));
            }
        }
    }

    sess.close().await;
    Ok(())
}

fn assert_eq_val(actual: &TypedValue, expected: &TypedValue, label: &str) -> Result<(), String> {
    if actual != expected {
        return Err(format!(
            "TypedValue mismatch for {label}:\n  expected: {expected:?}\n  actual:   {actual:?}"
        ));
    }
    Ok(())
}
