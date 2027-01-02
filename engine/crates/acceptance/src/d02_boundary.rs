use std::path::Path;
use std::sync::Arc;

use tableray_domain::{
    BatchFlow, BatchLimits, BatchSink, BoxFuture, ConnectionId, DEFAULT_MAX_LARGE_CELL_BYTES,
    DatabaseDriver, EngineError, EngineKind, EphemeralCredential, ErrorCategory, NamedTypedValue,
    ObjectIdentity, ObjectType, RowIdentity, SafetyProfile, SessionConnectRequest,
    SessionGeneration, SessionPurpose, TlsPolicy, TypedBatch, TypedValue,
};

struct CollectingSink {
    batches: Vec<TypedBatch>,
}

impl CollectingSink {
    fn new() -> Self {
        Self {
            batches: Vec::new(),
        }
    }
}

impl BatchSink for CollectingSink {
    fn send_batch<'a>(
        &'a mut self,
        batch: TypedBatch,
    ) -> BoxFuture<'a, Result<BatchFlow, EngineError>> {
        self.batches.push(batch);
        Box::pin(async { Ok(BatchFlow::Continue) })
    }
}

pub async fn run_d02_boundary_suite(
    mysql_port: u16,
    pg_port: u16,
    cert_dir: &Path,
) -> Result<(), String> {
    let ca_pem = std::fs::read_to_string(cert_dir.join("ca.crt"))
        .map_err(|e| format!("Failed to read ca.crt: {e}"))?;

    run_dialect_d02(
        tableray_mysql::driver(),
        EngineKind::MySql,
        mysql_port,
        ca_pem.clone(),
        "sales_test",
        None,
        "SELECT id, id AS id, order_no, amount, customer_note, payload_json FROM sales_test.orders ORDER BY id ASC",
        "SELECT id, order_no, amount FROM tableray_m1.empty_orders",
        "SELECT * FROM tableray_m1.restricted_secrets",
        "SELECT * FROM tableray_m1.wide_200_cols ORDER BY id ASC",
    )
    .await?;

    run_dialect_d02(
        tableray_postgres::driver(),
        EngineKind::Postgres,
        pg_port,
        ca_pem,
        "tableray_m0",
        Some("sales_test"),
        "SELECT id, id AS id, order_no, amount, customer_note, payload_json FROM sales_test.orders ORDER BY id ASC",
        "SELECT id, order_no, amount FROM tableray_m1.empty_orders",
        "SELECT * FROM tableray_m1.restricted_secrets",
        "SELECT * FROM tableray_m1.wide_200_cols ORDER BY id ASC",
    )
    .await?;

    println!("[D02] PASS — MySQL 8.4.4 & PostgreSQL 17.2 SPI data boundaries verified");
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn run_dialect_d02(
    driver: Arc<dyn DatabaseDriver>,
    dialect: EngineKind,
    port: u16,
    ca_pem: String,
    database: &str,
    schema: Option<&str>,
    orders_sql: &str,
    empty_sql: &str,
    restricted_sql: &str,
    wide_sql: &str,
) -> Result<(), String> {
    let label = dialect.display_name();
    let conn_id = ConnectionId::generate();

    // 1. Connect RO session via unified DatabaseDriver SPI
    let mut ro_session = driver
        .connect(
            SessionConnectRequest {
                connection_id: conn_id.clone(),
                config_revision: 1,
                engine_kind: dialect,
                host: "localhost".to_owned(),
                port,
                username: "tableray_ro".to_owned(),
                credential: EphemeralCredential::new("tableray_m0_ro_pass"),
                database: Some(database.to_owned()),
                schema: schema.map(str::to_owned),
                tls_policy: TlsPolicy::VerifyFull {
                    custom_ca_pem: Some(ca_pem.clone()),
                },
                ssh_policy: tableray_domain::SshPolicy::None,
                ssh_credential: None,
                safety_profile: SafetyProfile::ReadOnlyGuard,
                purpose: SessionPurpose::Browse,
                timezone_policy: None,
            },
            SessionGeneration(1),
        )
        .await
        .map_err(|e| format!("[D02 {label}] RO connect failed: {e}"))?;

    // 2. Dynamic + duplicate column names indexed by ordinal + Unloaded preview check
    let mut sink = CollectingSink::new();
    let summary = ro_session
        .execute_streaming(orders_sql, BatchLimits::default(), &mut sink)
        .await
        .map_err(|e| format!("[D02 {label}] orders query failed: {e}"))?;
    if summary.total_rows != 3 || sink.batches.is_empty() {
        return Err(format!(
            "[D02 {label}] expected 3 rows in sales_test.orders, got {}",
            summary.total_rows
        ));
    }
    let cols = &sink.batches[0].columns;
    if cols.len() != 6
        || cols[0].name != "id"
        || cols[1].name != "id"
        || cols[0].ordinal != 0
        || cols[1].ordinal != 1
    {
        return Err(format!(
            "[D02 {label}] duplicate column ordinal contract failed: {cols:?}"
        ));
    }

    // Locate the 128 KiB large_json row (PK = u64::MAX on MySQL, i64::MAX on PG)
    let large_row = sink
        .batches
        .iter()
        .flat_map(|b| b.rows.iter())
        .find(|r| matches!(r.values.get(5), Some(TypedValue::Unloaded { byte_len, .. }) if *byte_len > 100_000))
        .ok_or_else(|| format!("[D02 {label}] missing >100 KiB Unloaded row in sales_test.orders"))?;
    let pk_val = large_row.values[0].clone();

    // 3. On-demand full cell value fetch by RowIdentity (exact byte length > 131072)
    let row_id = RowIdentity {
        target: ObjectIdentity {
            connection_id: conn_id,
            config_revision: 1,
            account_context: "tableray_ro@localhost".to_owned(),
            database: database.to_owned(),
            schema: schema.map(str::to_owned),
            object_type: ObjectType::Table,
            object_name: "orders".to_owned(),
        },
        pk_values: vec![NamedTypedValue {
            column_name: "id".to_owned(),
            value: pk_val,
        }],
    };
    let full_val = ro_session
        .fetch_cell_full_value(&row_id, "payload_json", DEFAULT_MAX_LARGE_CELL_BYTES)
        .await
        .map_err(|e| format!("[D02 {label}] fetch_cell_full_value failed: {e}"))?;
    match full_val {
        TypedValue::Text(s) if s.len() > 131_072 && s.contains("large_json_128k") => {}
        other => {
            return Err(format!(
                "[D02 {label}] unexpected full cell value from fetch_cell_full_value: {other:?}"
            ));
        }
    }

    // 4. Empty table returns full column metadata and 0 rows
    let mut empty_sink = CollectingSink::new();
    let empty_summary = ro_session
        .execute_streaming(empty_sql, BatchLimits::default(), &mut empty_sink)
        .await
        .map_err(|e| format!("[D02 {label}] empty_orders failed: {e}"))?;
    if empty_summary.total_rows != 0
        || empty_sink.batches.is_empty()
        || empty_sink.batches[0].columns.len() != 3
    {
        return Err(format!(
            "[D02 {label}] empty table must return 3 columns and 0 rows"
        ));
    }

    // 5. Permission denied must map to ErrorCategory::Permission (never empty table)
    let mut perm_sink = CollectingSink::new();
    match ro_session
        .execute_streaming(restricted_sql, BatchLimits::default(), &mut perm_sink)
        .await
    {
        Err(err) if err.category == ErrorCategory::Permission => {}
        other => {
            return Err(format!(
                "[D02 {label}] expected Permission error on restricted_secrets, got: {other:?}"
            ));
        }
    }

    // 6. 200-column wide table streaming check
    let mut wide_sink = CollectingSink::new();
    let wide_summary = ro_session
        .execute_streaming(wide_sql, BatchLimits::default(), &mut wide_sink)
        .await
        .map_err(|e| format!("[D02 {label}] wide_200_cols failed: {e}"))?;
    if wide_summary.total_rows != 2 || wide_sink.batches[0].columns.len() != 200 {
        return Err(format!(
            "[D02 {label}] expected 200 columns & 2 rows from wide_200_cols, got cols={} rows={}",
            wide_sink.batches[0].columns.len(),
            wide_summary.total_rows
        ));
    }

    let reusable = ro_session.probe_reusable().await;
    if !reusable {
        return Err(format!(
            "[D02 {label}] session should remain reusable after read queries"
        ));
    }

    ro_session
        .close()
        .await
        .map_err(|e| format!("[D02 {label}] close failed: {e}"))?;

    // 7. Run-tag isolated scratch write + verify + cleanup (verifies zero leftover test data)
    let run_tag = format!("m1_d02_{}", ulid::Ulid::new());
    let mut rw_session = driver
        .connect(
            SessionConnectRequest {
                connection_id: ConnectionId::generate(),
                config_revision: 1,
                engine_kind: dialect,
                host: "localhost".to_owned(),
                port,
                username: "tableray_rw".to_owned(),
                credential: EphemeralCredential::new("tableray_m0_rw_pass"),
                database: Some(database.to_owned()),
                schema: schema.map(str::to_owned),
                tls_policy: TlsPolicy::VerifyFull {
                    custom_ca_pem: Some(ca_pem),
                },
                ssh_policy: tableray_domain::SshPolicy::None,
                ssh_credential: None,
                safety_profile: SafetyProfile::Standard,
                purpose: SessionPurpose::Query,
                timezone_policy: None,
            },
            SessionGeneration(2),
        )
        .await
        .map_err(|e| format!("[D02 {label}] RW connect failed: {e}"))?;

    let insert_sql = format!(
        "INSERT INTO tableray_m1.d02_scratch (run_tag, note) VALUES ('{run_tag}', 'synthetic')"
    );
    let mut scratch_sink = CollectingSink::new();
    rw_session
        .execute_streaming(&insert_sql, BatchLimits::default(), &mut scratch_sink)
        .await
        .map_err(|e| format!("[D02 {label}] scratch insert failed: {e}"))?;

    let verify_sql =
        format!("SELECT run_tag, note FROM tableray_m1.d02_scratch WHERE run_tag = '{run_tag}'");
    let mut verify_sink = CollectingSink::new();
    let verify_res = rw_session
        .execute_streaming(&verify_sql, BatchLimits::default(), &mut verify_sink)
        .await;

    // Always clean up by run_tag even if assertion fails.
    let delete_sql = format!("DELETE FROM tableray_m1.d02_scratch WHERE run_tag = '{run_tag}'");
    let mut del_sink = CollectingSink::new();
    let del_res = rw_session
        .execute_streaming(&delete_sql, BatchLimits::default(), &mut del_sink)
        .await;

    let check_sql =
        format!("SELECT run_tag FROM tableray_m1.d02_scratch WHERE run_tag = '{run_tag}'");
    let mut check_sink = CollectingSink::new();
    let check_summary = rw_session
        .execute_streaming(&check_sql, BatchLimits::default(), &mut check_sink)
        .await
        .map_err(|e| format!("[D02 {label}] scratch cleanup verify failed: {e}"))?;

    rw_session
        .close()
        .await
        .map_err(|e| format!("[D02 {label}] RW close failed: {e}"))?;

    let verify_summary =
        verify_res.map_err(|e| format!("[D02 {label}] scratch select failed: {e}"))?;
    del_res.map_err(|e| format!("[D02 {label}] scratch delete failed: {e}"))?;
    if verify_summary.total_rows != 1 || check_summary.total_rows != 0 {
        return Err(format!(
            "[D02 {label}] run_tag cleanup invariant failed (inserted={}, remaining={})",
            verify_summary.total_rows, check_summary.total_rows
        ));
    }

    println!(
        "  [D02/{label}] PASS — dynamic/duplicate cols, 128KiB Unloaded->Full reload, empty table, Permission guard, 200-col wide table, run_tag cleanup"
    );
    Ok(())
}
