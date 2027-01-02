use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use tableray_domain::{
    ConnectionId, EngineKind, EphemeralCredential, NamedTypedValue, ObjectIdentity, ObjectType,
    RowIdentity, SafetyProfile, SessionConnectRequest, SessionPurpose, TlsPolicy, TypedValue,
};
use tableray_runtime::{CoreEngineConfig, CoreEngineFacade};

const TARGET_EXPORT_ROWS: u64 = 1_000_000;

/// 1,000,000 rows (~256 B/row) generated server-side in MySQL 8.4 via 10^6 cross-join.
const MYSQL_1M_SQL: &str = "\
WITH d AS (
    SELECT 0 AS n UNION ALL SELECT 1 UNION ALL SELECT 2 UNION ALL SELECT 3 UNION ALL SELECT 4
    UNION ALL SELECT 5 UNION ALL SELECT 6 UNION ALL SELECT 7 UNION ALL SELECT 8 UNION ALL SELECT 9
),
nums AS (
    SELECT (a.n + b.n*10 + c.n*100 + d.n*1000 + e.n*10000 + f.n*100000 + 1) AS id
    FROM d a CROSS JOIN d b CROSS JOIN d c CROSS JOIN d d CROSS JOIN d e CROSS JOIN d f
)
SELECT
    id,
    CONCAT('ORD-2026-', LPAD(id, 7, '0')) AS order_no,
    CAST(CONCAT(1000 + (id MOD 99999), '.000100') AS DECIMAL(20,6)) AS amount,
    CASE id MOD 4
        WHEN 1 THEN NULL
        WHEN 2 THEN ''
        WHEN 3 THEN CONCAT('中文,\"引用\",行内\n换行 #', id)
        ELSE CONCAT('normal-row-', id)
    END AS note,
    REPEAT('P', 190) AS pad_payload
FROM nums";

/// 1,000,000 rows (~256 B/row) generated server-side in PostgreSQL 17 via `generate_series`.
const PG_1M_SQL: &str = "\
SELECT
    g AS id,
    'ORD-2026-' || lpad(g::text, 7, '0') AS order_no,
    ((1000 + (g % 99999))::text || '.000100')::numeric(20,6) AS amount,
    CASE g % 4
        WHEN 1 THEN NULL
        WHEN 2 THEN ''
        WHEN 3 THEN '中文,\"引用\",行内' || E'\\n' || '换行 #' || g::text
        ELSE 'normal-row-' || g::text
    END AS note,
    repeat('P', 190) AS pad_payload
FROM generate_series(1, 1000000) AS g";

pub async fn run_d05_export_1m_suite(
    dialect_filter: Option<EngineKind>,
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

    if dialect_filter.is_none() || dialect_filter == Some(EngineKind::MySql) {
        run_single_dialect_1m(
            Arc::clone(&facade),
            EngineKind::MySql,
            mysql_port,
            &ca_pem,
            "sales_test",
            MYSQL_1M_SQL,
        )
        .await?;
    }

    if dialect_filter.is_none() || dialect_filter == Some(EngineKind::Postgres) {
        run_single_dialect_1m(
            Arc::clone(&facade),
            EngineKind::Postgres,
            pg_port,
            &ca_pem,
            "tableray_m0",
            PG_1M_SQL,
        )
        .await?;
    }

    println!(
        "[D05-Export-1M] PASS — 1,000,000-row streaming export & atomic cancel safety verified"
    );
    Ok(())
}

async fn run_single_dialect_1m(
    facade: Arc<CoreEngineFacade>,
    dialect: EngineKind,
    port: u16,
    ca_pem: &str,
    database: &str,
    sql_1m: &str,
) -> Result<(), String> {
    let label = dialect.display_name();
    let export_dir = tempfile::tempdir().map_err(|e| format!("create export dir: {e}"))?;
    let target_csv = export_dir.path().join("export_1m.csv");

    let session = facade
        .open_session(SessionConnectRequest {
            connection_id: ConnectionId::generate(),
            config_revision: 1,
            engine_kind: dialect,
            host: "localhost".to_owned(),
            port,
            username: "tableray_ro".to_owned(),
            credential: EphemeralCredential::new("tableray_m0_ro_pass"),
            database: Some(database.to_owned()),
            schema: None,
            tls_policy: TlsPolicy::VerifyFull {
                custom_ca_pem: Some(ca_pem.to_owned()),
            },
            ssh_policy: tableray_domain::SshPolicy::None,
            ssh_credential: None,
            safety_profile: SafetyProfile::ReadOnlyGuard,
            purpose: SessionPurpose::Browse,
            timezone_policy: None,
        })
        .await
        .map_err(|e| format!("[D05 {label}] open session failed: {e}"))?;

    // 1. Full 1,000,000-row streaming export
    let t0 = Instant::now();
    let summary = facade
        .export_query_to_csv_atomic(session.session_id, sql_1m.to_owned(), &target_csv, None)
        .await
        .map_err(|e| format!("[D05 {label}] 1M export failed: {e}"))?;
    let elapsed = t0.elapsed();

    if summary.cancelled || summary.rows_written != TARGET_EXPORT_ROWS {
        return Err(format!(
            "[D05 {label}] expected {TARGET_EXPORT_ROWS} rows written, got rows={} cancelled={}",
            summary.rows_written, summary.cancelled
        ));
    }

    // Stream-verify the exported CSV (record count == 1,000,000 + boundary samples)
    let verify = verify_rfc4180_export_file(&target_csv)?;
    if verify.data_records != TARGET_EXPORT_ROWS {
        return Err(format!(
            "[D05 {label}] CSV verification record count mismatch: expected {TARGET_EXPORT_ROWS}, got {}",
            verify.data_records
        ));
    }
    if !verify.saw_null_row || !verify.saw_empty_string_row || !verify.saw_quoted_multiline_cjk {
        return Err(format!(
            "[D05 {label}] CSV boundary verification failed: null={} empty={} multiline_cjk={}",
            verify.saw_null_row, verify.saw_empty_string_row, verify.saw_quoted_multiline_cjk
        ));
    }

    // Remove the ~250MB CSV before running cancel test to keep temp disk tidy.
    let _ = std::fs::remove_file(&target_csv);

    // 2. Atomic protection on mid-stream cancellation (must NOT clobber existing target file, zero .tmp left)
    let sentinel_csv = export_dir.path().join("existing_target.csv");
    let original_bytes = b"EXISTING_TARGET_CONTENT_MUST_SURVIVE_CANCEL\n";
    std::fs::write(&sentinel_csv, original_bytes)
        .map_err(|e| format!("[D05 {label}] write sentinel file failed: {e}"))?;

    let cancel_flag = Arc::new(AtomicBool::new(false));
    let cancel_trigger = Arc::clone(&cancel_flag);
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
        cancel_trigger.store(true, Ordering::SeqCst);
    });

    let cancel_summary = facade
        .export_query_to_csv_atomic(
            session.session_id,
            sql_1m.to_owned(),
            &sentinel_csv,
            Some(cancel_flag),
        )
        .await
        .map_err(|e| format!("[D05 {label}] cancel export failed: {e}"))?;

    if !cancel_summary.cancelled {
        return Err(format!(
            "[D05 {label}] expected cancelled=true during mid-stream cancel test"
        ));
    }
    let survived = std::fs::read(&sentinel_csv)
        .map_err(|e| format!("[D05 {label}] read sentinel after cancel failed: {e}"))?;
    if survived != original_bytes {
        return Err(format!(
            "[D05 {label}] existing target file was corrupted by cancelled export!"
        ));
    }
    let leftover_tmps: Vec<_> = std::fs::read_dir(export_dir.path())
        .map_err(|e| format!("read export_dir: {e}"))?
        .filter_map(Result::ok)
        .filter(|ent| ent.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    if !leftover_tmps.is_empty() {
        return Err(format!(
            "[D05 {label}] leftover .tmp files found after cancel: {leftover_tmps:?}"
        ));
    }

    facade
        .close_session(session.session_id)
        .await
        .map_err(|e| format!("[D05 {label}] close session failed: {e}"))?;

    let mib_written = summary.bytes_written as f64 / (1024.0 * 1024.0);
    println!(
        "  [D05-Export-1M/{label}] PASS — rows={} | size={mib_written:.1} MiB | elapsed={:.2}s | cancel-atomic=OK | tmp-cleaned=OK",
        summary.rows_written,
        elapsed.as_secs_f64()
    );
    Ok(())
}

struct CsvVerifyStats {
    data_records: u64,
    saw_null_row: bool,
    saw_empty_string_row: bool,
    saw_quoted_multiline_cjk: bool,
}

/// Streams through an RFC 4180 CSV file with `\r\n` record endings and embedded `\n` inside quotes.
fn verify_rfc4180_export_file(path: &Path) -> Result<CsvVerifyStats, String> {
    let file = File::open(path).map_err(|e| format!("open exported CSV: {e}"))?;
    let mut reader = BufReader::with_capacity(128 * 1024, file);
    let mut header = String::new();
    reader
        .read_line(&mut header)
        .map_err(|e| format!("read CSV header: {e}"))?;
    if !header.starts_with("id,order_no,amount,note,pad_payload") {
        return Err(format!("Unexpected CSV header: {header:?}"));
    }

    let mut stats = CsvVerifyStats {
        data_records: 0,
        saw_null_row: false,
        saw_empty_string_row: false,
        saw_quoted_multiline_cjk: false,
    };

    let mut line = String::with_capacity(512);
    let mut in_quotes = false;
    let mut sample_buf = String::new();
    let mut checking_sample = true;

    loop {
        line.clear();
        let n = reader
            .read_line(&mut line)
            .map_err(|e| format!("read CSV body: {e}"))?;
        if n == 0 {
            break;
        }
        for b in line.as_bytes() {
            if *b == b'"' {
                in_quotes = !in_quotes;
            }
        }
        if checking_sample {
            sample_buf.push_str(&line);
        }
        if !in_quotes {
            stats.data_records += 1;
            if checking_sample {
                if sample_buf.contains(".000100,,PPP") {
                    stats.saw_null_row = true;
                }
                if sample_buf.contains(".000100,\"\",PPP") {
                    stats.saw_empty_string_row = true;
                }
                if sample_buf.contains("\"中文,\"\"引用\"\",行内\n换行 #") {
                    stats.saw_quoted_multiline_cjk = true;
                }
                sample_buf.clear();
                if stats.saw_null_row
                    && stats.saw_empty_string_row
                    && stats.saw_quoted_multiline_cjk
                {
                    checking_sample = false;
                }
            }
        }
    }

    if in_quotes {
        return Err("Exported CSV ended with unbalanced quotes".to_owned());
    }
    Ok(stats)
}

/// Benchmarks first-batch read latency and 200-column + 128 KiB full-cell fetch on both engines.
pub async fn run_d05_wide_suite(
    mysql_port: u16,
    pg_port: u16,
    cert_dir: &Path,
) -> Result<(), String> {
    let ca_pem = std::fs::read_to_string(cert_dir.join("ca.crt"))
        .map_err(|e| format!("Failed to read ca.crt: {e}"))?;

    let dir = tempfile::tempdir().map_err(|e| format!("create temp dir: {e}"))?;
    let facade = CoreEngineFacade::initialize_with_drivers(
        CoreEngineConfig::with_data_dir(dir.path()),
        vec![tableray_mysql::driver(), tableray_postgres::driver()],
    )
    .map_err(|e| format!("initialize CoreEngineFacade: {e}"))?;

    for (dialect, port, db, schema) in [
        (EngineKind::MySql, mysql_port, "sales_test", None),
        (
            EngineKind::Postgres,
            pg_port,
            "tableray_m0",
            Some("sales_test"),
        ),
    ] {
        let label = dialect.display_name();
        let conn_id = ConnectionId::generate();
        let sess = facade
            .open_session(SessionConnectRequest {
                connection_id: conn_id.clone(),
                config_revision: 1,
                engine_kind: dialect,
                host: "localhost".to_owned(),
                port,
                username: "tableray_ro".to_owned(),
                credential: EphemeralCredential::new("tableray_m0_ro_pass"),
                database: Some(db.to_owned()),
                schema: schema.map(str::to_owned),
                tls_policy: TlsPolicy::VerifyFull {
                    custom_ca_pem: Some(ca_pem.clone()),
                },
                ssh_policy: tableray_domain::SshPolicy::None,
                ssh_credential: None,
                safety_profile: SafetyProfile::ReadOnlyGuard,
                purpose: SessionPurpose::Browse,
                timezone_policy: None,
            })
            .await
            .map_err(|e| format!("[D05-Wide {label}] connect failed: {e}"))?;

        let mut first_batch_ms = Vec::with_capacity(20);
        for _ in 0..20 {
            let t0 = Instant::now();
            let run = facade
                .start_query(
                    sess.session_id,
                    "SELECT * FROM tableray_m1.wide_200_cols ORDER BY id ASC".to_owned(),
                    Some(10_000),
                )
                .map_err(|e| format!("[D05-Wide {label}] start_query failed: {e}"))?;
            let batch = facade
                .read_next_live_batch(run.run_id)
                .await
                .map_err(|e| format!("[D05-Wide {label}] read batch failed: {e}"))?
                .ok_or_else(|| format!("[D05-Wide {label}] empty wide batch"))?;
            first_batch_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            if batch.columns.len() != 200 {
                return Err(format!(
                    "[D05-Wide {label}] expected 200 columns, got {}",
                    batch.columns.len()
                ));
            }
            while facade
                .read_next_live_batch(run.run_id)
                .await
                .map_err(|e| format!("{e}"))?
                .is_some()
            {}
            facade.close_result(run.run_id);
        }

        // Measure 128 KiB on-demand cell reload
        let pk = match dialect {
            EngineKind::MySql => TypedValue::UInt64(u64::MAX),
            EngineKind::Postgres => TypedValue::Int64(i64::MAX),
        };
        let t_cell = Instant::now();
        let full = facade
            .fetch_cell_full_value(
                sess.session_id,
                RowIdentity {
                    target: ObjectIdentity {
                        connection_id: conn_id,
                        config_revision: 1,
                        account_context: "tableray_ro@localhost".to_owned(),
                        database: db.to_owned(),
                        schema: schema.map(str::to_owned),
                        object_type: ObjectType::Table,
                        object_name: "orders".to_owned(),
                    },
                    pk_values: vec![NamedTypedValue {
                        column_name: "id".to_owned(),
                        value: pk,
                    }],
                },
                "payload_json".to_owned(),
            )
            .await
            .map_err(|e| format!("[D05-Wide {label}] fetch_cell_full_value failed: {e}"))?;
        let cell_ms = t_cell.elapsed().as_secs_f64() * 1000.0;
        let full_len = match full {
            TypedValue::Text(s) => s.len(),
            other => return Err(format!("[D05-Wide {label}] expected Text, got {other:?}")),
        };

        facade
            .close_session(sess.session_id)
            .await
            .map_err(|e| format!("[D05-Wide {label}] close failed: {e}"))?;

        first_batch_ms.sort_by(f64::total_cmp);
        let p50 = first_batch_ms[first_batch_ms.len() / 2];
        let p95 = first_batch_ms[((first_batch_ms.len() as f64) * 0.95).ceil() as usize - 1];
        println!(
            "  [D05-Wide/{label}] PASS — 200-col first batch (20 rounds): P50={p50:.2}ms P95={p95:.2}ms | 128KiB cell reload={cell_ms:.2}ms ({full_len} B)"
        );
    }

    Ok(())
}
