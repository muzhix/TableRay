use std::path::Path;
use std::time::{Duration, Instant};

use tableray_domain::{
    EphemeralCredential, ErrorCategory, SafetyProfile, SessionGeneration, TlsPolicy, TypedValue,
};
use tableray_mysql::{MySqlConnectParams, MySqlSession};

pub async fn run_mysql_s3a_suite(port: u16, cert_dir: &Path) -> Result<(), String> {
    let start = Instant::now();
    let trusted_ca = std::fs::read_to_string(cert_dir.join("ca.crt"))
        .map_err(|e| format!("failed reading ca.crt: {e}"))?;
    let untrusted_ca = std::fs::read_to_string(cert_dir.join("untrusted-ca.crt"))
        .map_err(|e| format!("failed reading untrusted-ca.crt: {e}"))?;

    println!("[S3a] 1/5 Verifying caching_sha2_password auth & negative error mapping...");
    verify_auth_and_errors(port, &trusted_ca).await?;

    println!("[S3a] 2/5 Verifying 4-tier rustls tls_policy (zero silent downgrade)...");
    verify_four_tier_tls(port, &trusted_ca, &untrusted_ca).await?;

    println!("[S3a] 3/5 Verifying TypedValue precision, empty table, and multi-resultsets...");
    verify_types_and_multi_result(port, &trusted_ca).await?;

    println!(
        "[S3a] 4/5 Verifying KILL QUERY isolation across 20 rounds with parallel session B..."
    );
    verify_kill_query_20_rounds(port, &trusted_ca).await?;

    println!("[S3a] 5/5 Verifying ReadOnlyGuard server enforcement and RO account...");
    verify_readonly_guard(port, &trusted_ca).await?;

    println!(
        "[S3a] PASS — all 5 MySQL 8.4.4 verification suites passed in {:.2}s",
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
) -> MySqlConnectParams {
    MySqlConnectParams {
        connection_id: tableray_domain::ConnectionId("conn_s3a_mysql".to_owned()),
        config_revision: 1,
        host: host.to_owned(),
        port,
        user: user.to_owned(),
        password: EphemeralCredential::new(pass),
        database: Some("tableray_m0".to_owned()),
        tls_policy,
        ssh_policy: tableray_domain::SshPolicy::None,
        ssh_credential: None,
        safety_profile,
    }
}

async fn verify_auth_and_errors(port: u16, trusted_ca: &str) -> Result<(), String> {
    // Bad credentials must map to ErrorCategory::Auth
    let bad_auth = MySqlSession::connect(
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
        Ok(_) => return Err("Expected wrong password to fail authentication".to_owned()),
        Err(err) => {
            if err.category != ErrorCategory::Auth {
                return Err(format!(
                    "Expected Auth error category for wrong password, got {:?}: {}",
                    err.category, err.ui_detail
                ));
            }
        }
    }

    // Read-only account connects cleanly and can SELECT but cannot INSERT
    let mut ro_sess = MySqlSession::connect(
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

    let read_res = ro_sess
        .query_multi("SELECT COUNT(*) FROM type_matrix")
        .await
        .map_err(|e| format!("RO SELECT failed: {e}"))?;
    if read_res.result_sets.len() != 1 || read_res.result_sets[0].rows.len() != 1 {
        return Err("Expected 1 row from RO COUNT(*)".to_owned());
    }

    let write_res = ro_sess
        .query_multi("INSERT INTO scratch_runs (run_tag, payload) VALUES ('ro_denied', 'x')")
        .await;
    match write_res {
        Ok(_) => return Err("RO account unexpectedly succeeded on INSERT".to_owned()),
        Err(err) => {
            if err.category != ErrorCategory::Permission {
                return Err(format!(
                    "Expected Permission category for RO write denial, got {:?}",
                    err.category
                ));
            }
        }
    }
    ro_sess
        .close()
        .await
        .map_err(|e| format!("close ro_sess: {e}"))?;
    Ok(())
}

async fn verify_four_tier_tls(
    port: u16,
    trusted_ca: &str,
    untrusted_ca: &str,
) -> Result<(), String> {
    // 1. VerifyFull + trusted CA + 'localhost' (matches SAN DNS:localhost) -> PASS + cipher non-empty
    let mut s_full_ok = MySqlSession::connect(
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
    .map_err(|e| format!("VerifyFull(localhost) should succeed: {e}"))?;
    let cipher = s_full_ok
        .ssl_cipher()
        .await
        .map_err(|e| format!("ssl_cipher failed: {e}"))?;
    if cipher.is_empty() {
        return Err("VerifyFull connected without active TLS cipher!".to_owned());
    }
    println!("      VerifyFull(localhost): PASS (cipher={cipher})");
    s_full_ok
        .close()
        .await
        .map_err(|e| format!("close s_full_ok: {e}"))?;

    // 2. VerifyFull + trusted CA + '127.0.0.1' (SAN only has DNS:localhost) -> MUST FAIL
    let s_full_bad_host = MySqlSession::connect(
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
    .await;
    if s_full_bad_host.is_ok() {
        return Err(
            "VerifyFull(127.0.0.1) MUST reject cert whose SAN is DNS:localhost only!".to_owned(),
        );
    }
    println!("      VerifyFull(127.0.0.1 hostname mismatch): BLOCKED as required");

    // 3. VerifyCa + trusted CA + '127.0.0.1' -> MUST PASS (skips hostname check, checks CA)
    let mut s_ca_ok = MySqlSession::connect(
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
    .map_err(|e| format!("VerifyCa(127.0.0.1) should succeed: {e}"))?;
    let ca_cipher = s_ca_ok
        .ssl_cipher()
        .await
        .map_err(|e| format!("ssl_cipher failed: {e}"))?;
    if ca_cipher.is_empty() {
        return Err("VerifyCa connected without active TLS cipher!".to_owned());
    }
    println!("      VerifyCa(127.0.0.1): PASS (cipher={ca_cipher})");
    s_ca_ok
        .close()
        .await
        .map_err(|e| format!("close s_ca_ok: {e}"))?;

    // 4. VerifyCa + untrusted CA + 'localhost' -> MUST FAIL
    let s_ca_bad = MySqlSession::connect(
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
    .await;
    if s_ca_bad.is_ok() {
        return Err("VerifyCa with untrusted CA MUST reject server certificate!".to_owned());
    }
    println!("      VerifyCa(untrusted CA): BLOCKED as required");

    // 5. RequiredNoVerify + '127.0.0.1' (no custom CA) -> MUST PASS with active TLS cipher
    let mut s_req = MySqlSession::connect(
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
    .map_err(|e| format!("RequiredNoVerify should succeed: {e}"))?;
    let req_cipher = s_req
        .ssl_cipher()
        .await
        .map_err(|e| format!("ssl_cipher failed: {e}"))?;
    if req_cipher.is_empty() {
        return Err("RequiredNoVerify did not negotiate TLS!".to_owned());
    }
    println!("      RequiredNoVerify(127.0.0.1): PASS (cipher={req_cipher})");
    s_req
        .close()
        .await
        .map_err(|e| format!("close s_req: {e}"))?;

    // 6. Disabled -> MUST PASS with empty Ssl_cipher
    let mut s_plain = MySqlSession::connect(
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
    .map_err(|e| {
        format!("Disabled TLS should succeed against require_secure_transport=OFF: {e}")
    })?;
    let plain_cipher = s_plain
        .ssl_cipher()
        .await
        .map_err(|e| format!("ssl_cipher failed: {e}"))?;
    if !plain_cipher.is_empty() {
        return Err(format!(
            "Disabled TLS unexpectedly negotiated cipher '{plain_cipher}'"
        ));
    }
    println!("      Disabled(127.0.0.1): PASS (plaintext verified)");
    s_plain
        .close()
        .await
        .map_err(|e| format!("close s_plain: {e}"))?;

    Ok(())
}

async fn verify_types_and_multi_result(port: u16, trusted_ca: &str) -> Result<(), String> {
    let mut sess = MySqlSession::connect(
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

    // 1. Type matrix lossless precision check
    let res = sess
        .query_multi(
            "SELECT id, u64_col, i64_col, dec_col, txt_col, dt_col, ts_col, json_col, blob_col, large_txt \
             FROM type_matrix ORDER BY id ASC",
        )
        .await
        .map_err(|e| format!("type_matrix query failed: {e}"))?;

    if res.error.is_some() || res.result_sets.len() != 1 {
        return Err(format!("Unexpected type_matrix result: {res:?}"));
    }
    let rs = &res.result_sets[0];
    if rs.columns.len() != 10 || rs.rows.len() != 3 {
        return Err(format!(
            "Expected 10 cols x 3 rows, got {} x {}",
            rs.columns.len(),
            rs.rows.len()
        ));
    }

    let r1 = &rs.rows[0].values;
    assert_eq_val(&r1[1], &TypedValue::UInt64(u64::MAX), "u64_col row 1")?;
    assert_eq_val(&r1[2], &TypedValue::Int64(i64::MIN), "i64_col row 1")?;
    assert_eq_val(
        &r1[3],
        &TypedValue::Decimal {
            raw: "12345678901234567890.000100".to_owned(),
            scale: 6,
        },
        "dec_col row 1",
    )?;
    assert_eq_val(
        &r1[4],
        &TypedValue::Text("TableRay 中文测试 🚀".to_owned()),
        "txt_col row 1",
    )?;
    match &r1[5] {
        TypedValue::Temporal {
            raw,
            precision,
            tz_context,
        } => {
            if raw != "2026-12-26 12:34:56.654321" || *precision != 6 || tz_context != "none" {
                return Err(format!("Unexpected DATETIME(6) value: {:?}", r1[5]));
            }
        }
        other => return Err(format!("Expected Temporal for dt_col, got {other:?}")),
    }
    assert_eq_val(
        &r1[8],
        &TypedValue::Blob {
            bytes: vec![0xFF, 0x00, 0xFE, 0x80, 0x01, 0x02, 0x03],
            total_len: 7,
        },
        "blob_col row 1",
    )?;
    match &r1[9] {
        TypedValue::Unloaded { byte_len, preview } => {
            if *byte_len != 6000 || preview.is_none() {
                return Err(format!(
                    "Unexpected Unloaded value for large_txt: {:?}",
                    r1[9]
                ));
            }
        }
        other => {
            return Err(format!(
                "Expected Unloaded for 6000-byte text, got {other:?}"
            ));
        }
    }

    // Row 2: empty string vs Row 3: NULL
    assert_eq_val(
        &rs.rows[1].values[4],
        &TypedValue::EmptyString,
        "txt_col row 2 empty string",
    )?;
    assert_eq_val(
        &rs.rows[2].values[4],
        &TypedValue::Null,
        "txt_col row 3 NULL",
    )?;

    // 2. Empty table returns full column headers with 0 rows
    let empty_res = sess
        .query_multi("SELECT id, label, created_at FROM empty_table")
        .await
        .map_err(|e| format!("empty_table query failed: {e}"))?;
    if empty_res.result_sets.len() != 1
        || empty_res.result_sets[0].columns.len() != 3
        || !empty_res.result_sets[0].rows.is_empty()
    {
        return Err(format!(
            "Expected 3 columns and 0 rows for empty_table, got {:?}",
            empty_res.result_sets
        ));
    }

    // 3. Multi-resultset procedure (both result sets succeed)
    let multi_ok = sess
        .query_multi("CALL sp_multi_result_ok()")
        .await
        .map_err(|e| format!("sp_multi_result_ok failed: {e}"))?;
    if multi_ok.error.is_some() || multi_ok.result_sets.len() != 2 {
        return Err(format!(
            "Expected 2 result sets from sp_multi_result_ok, got {} (err={:?})",
            multi_ok.result_sets.len(),
            multi_ok.error
        ));
    }

    // 4. Multi-resultset partial failure preserves first result set AND captures error
    let multi_partial = sess
        .query_multi("CALL sp_multi_result_partial_err()")
        .await
        .map_err(|e| format!("sp_multi_result_partial_err initial execute failed: {e}"))?;
    if multi_partial.result_sets.len() != 1 || multi_partial.error.is_none() {
        return Err(format!(
            "Expected 1 preserved result set + error on 2nd set, got sets={} err={:?}",
            multi_partial.result_sets.len(),
            multi_partial.error
        ));
    }

    sess.close().await.map_err(|e| format!("close sess: {e}"))?;
    Ok(())
}

async fn verify_kill_query_20_rounds(port: u16, trusted_ca: &str) -> Result<(), String> {
    let mut sess_a = MySqlSession::connect(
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

    let mut sess_b = MySqlSession::connect(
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

    let mut ctrl = MySqlSession::connect(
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

    let pid_a = sess_a.connection_id();
    let pid_b = sess_b.connection_id();
    if pid_a == pid_b {
        return Err("Session A and B unexpectedly share the same CONNECTION_ID()".to_owned());
    }

    for round in 1..=20_u32 {
        // Run slow query on A, concurrent probe on B, and KILL QUERY pid_a via ctrl.
        let cancel_handle = async {
            tokio::time::sleep(Duration::from_millis(40)).await;
            ctrl.kill_query(pid_a).await
        };

        let query_a = sess_a.query_multi("SELECT SLEEP(10)");
        let query_b = sess_b.query_multi("SELECT 42 AS healthy_b");

        let (res_a, res_b, res_ctrl) = tokio::join!(query_a, query_b, cancel_handle);
        res_ctrl.map_err(|e| format!("round {round} KILL QUERY failed: {e}"))?;

        let b_out = res_b.map_err(|e| format!("round {round} session B disrupted: {e}"))?;
        if b_out.result_sets.len() != 1
            || b_out.result_sets[0].rows[0].values[0] != TypedValue::Int64(42)
        {
            return Err(format!("round {round} session B returned wrong result"));
        }

        // MySQL SLEEP() returns 1 when interrupted by KILL QUERY, OR errors with 1317 (Query execution was interrupted).
        match res_a {
            Ok(mr) => {
                let sleep_ret = mr
                    .result_sets
                    .first()
                    .and_then(|s| s.rows.first())
                    .and_then(|r| r.values.first());
                if sleep_ret != Some(&TypedValue::Int64(1))
                    && sleep_ret != Some(&TypedValue::UInt64(1))
                {
                    return Err(format!(
                        "round {round} expected SLEEP(10) to return 1 (interrupted), got {sleep_ret:?}"
                    ));
                }
            }
            Err(err) => {
                if err.category != ErrorCategory::Cancelled {
                    return Err(format!(
                        "round {round} expected Cancelled error, got {:?}: {}",
                        err.category, err.ui_detail
                    ));
                }
            }
        }

        // Verify session A protocol stream is clean and reusable immediately after cancel.
        let follow_up = sess_a
            .query_multi("SELECT 100 AS post_cancel_ok")
            .await
            .map_err(|e| format!("round {round} post-cancel reuse failed: {e}"))?;
        if follow_up.result_sets.len() != 1
            || follow_up.result_sets[0].rows[0].values[0] != TypedValue::Int64(100)
        {
            return Err(format!(
                "round {round} post-cancel follow-up returned unexpected row"
            ));
        }
    }

    sess_a.close().await.map_err(|e| format!("close a: {e}"))?;
    sess_b.close().await.map_err(|e| format!("close b: {e}"))?;
    ctrl.close().await.map_err(|e| format!("close ctrl: {e}"))?;
    Ok(())
}

async fn verify_readonly_guard(port: u16, trusted_ca: &str) -> Result<(), String> {
    let mut sess = MySqlSession::connect(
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

    // Even using tableray_rw credentials, MySQL must reject writes under ReadOnlyGuard (code 1792).
    let write_res = sess
        .query_multi("INSERT INTO scratch_runs (run_tag, payload) VALUES ('ro_guard_blocked', 'x')")
        .await;
    match write_res {
        Ok(_) => return Err("ReadOnlyGuard unexpectedly allowed INSERT on MySQL!".to_owned()),
        Err(err) => {
            if err.server_code != Some(1792) || err.category != ErrorCategory::Permission {
                return Err(format!(
                    "Expected MySQL error 1792 / Permission under ReadOnlyGuard, got code={:?} cat={:?}",
                    err.server_code, err.category
                ));
            }
        }
    }

    sess.close()
        .await
        .map_err(|e| format!("close ro_guard: {e}"))?;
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
