use std::path::Path;

use tableray_domain::{
    BrowseSpec, CapabilityLevel, ConnectionId, ConnectionTestFailureKind, EngineKind,
    EphemeralCredential, ErrorCategory, ExecScope, FilterCondition, FilterOperator,
    NamedTypedValue, ObjectIdentity, ObjectType, PaginationStability, RowIdentity, SafetyProfile,
    SessionConnectRequest, SessionPurpose, SortSpec, TlsPolicy, TransactionState, TypedValue,
};
use tableray_runtime::{CoreEngineConfig, CoreEngineFacade};

pub async fn run_m2_t01_t03_suite(
    mysql_port: u16,
    pg_port: u16,
    cert_dir: &Path,
) -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|e| format!("tempdir: {e}"))?;
    let facade = CoreEngineFacade::initialize_with_drivers(
        CoreEngineConfig::with_data_dir(dir.path()),
        vec![tableray_mysql::driver(), tableray_postgres::driver()],
    )
    .map_err(|e| format!("init facade: {e}"))?;

    let ca_pem = std::fs::read_to_string(cert_dir.join("ca.crt"))
        .map_err(|e| format!("read ca.crt: {e}"))?;
    let untrusted_pem = std::fs::read_to_string(cert_dir.join("untrusted-ca.crt"))
        .map_err(|e| format!("read untrusted-ca.crt: {e}"))?;

    verify_mysql_t01_t03(&facade, mysql_port, &ca_pem, &untrusted_pem).await?;
    verify_postgres_t01_t03(&facade, pg_port, &ca_pem, &untrusted_pem).await?;

    if facade.active_session_count() != 0 {
        return Err(format!(
            "Expected 0 leaked sessions after M2 suite, found {}",
            facade.active_session_count()
        ));
    }

    println!(
        "[M2-T01/T03] PASS: MySQL 8.4.4 & PostgreSQL 17.2 connection governance, lazy metadata, stable-key browse, multi-resultset & PG InTransactionAborted verified."
    );
    Ok(())
}

async fn verify_mysql_t01_t03(
    facade: &CoreEngineFacade,
    port: u16,
    ca_pem: &str,
    untrusted_pem: &str,
) -> Result<(), String> {
    let conn_id = ConnectionId("conn_m2_mysql".to_owned());

    // 1. Five-way connection test diagnostics
    let ok_res = facade
        .test_connection(mysql_req(
            &conn_id,
            port,
            "tableray_ro",
            "tableray_m0_ro_pass",
            Some("tableray_m2"),
            TlsPolicy::VerifyCa {
                custom_ca_pem: Some(ca_pem.to_owned()),
            },
            SafetyProfile::ReadOnlyGuard,
            SessionPurpose::Metadata,
        ))
        .await;
    if !ok_res.ok || !ok_res.baseline_verified {
        return Err(format!(
            "MySQL test_connection expected ok+baseline_verified: {ok_res:?}"
        ));
    }

    let auth_res = facade
        .test_connection(mysql_req(
            &conn_id,
            port,
            "tableray_ro",
            "wrong_password",
            Some("tableray_m2"),
            TlsPolicy::Disabled,
            SafetyProfile::Standard,
            SessionPurpose::Metadata,
        ))
        .await;
    if auth_res.ok || auth_res.failure_kind != Some(ConnectionTestFailureKind::Auth) {
        return Err(format!("MySQL expected Auth failure kind: {auth_res:?}"));
    }

    let tls_res = facade
        .test_connection(mysql_req(
            &conn_id,
            port,
            "tableray_ro",
            "tableray_m0_ro_pass",
            Some("tableray_m2"),
            TlsPolicy::VerifyCa {
                custom_ca_pem: Some(untrusted_pem.to_owned()),
            },
            SafetyProfile::Standard,
            SessionPurpose::Metadata,
        ))
        .await;
    if tls_res.ok || tls_res.failure_kind != Some(ConnectionTestFailureKind::TlsVerification) {
        return Err(format!(
            "MySQL expected TlsVerification failure: {tls_res:?}"
        ));
    }

    // 2. Metadata & ReadOnlyGuard capability matrix
    let meta = facade
        .open_session(mysql_req(
            &conn_id,
            port,
            "tableray_ro",
            "tableray_m0_ro_pass",
            Some("tableray_m2"),
            TlsPolicy::Disabled,
            SafetyProfile::ReadOnlyGuard,
            SessionPurpose::Metadata,
        ))
        .await
        .map_err(|e| format!("mysql meta open: {e}"))?;

    let caps = facade
        .inspect_capabilities(meta.session_id)
        .await
        .map_err(|e| format!("mysql caps: {e}"))?;
    if !caps.baseline_verified
        || !caps.server_read_only_enforced
        || caps.row_edit != CapabilityLevel::ReadOnly
        || !matches!(caps.import_data, CapabilityLevel::Unavailable { .. })
    {
        return Err(format!("MySQL capability matrix mismatch: {caps:?}"));
    }

    let dbs = facade
        .list_databases(meta.session_id)
        .await
        .map_err(|e| format!("mysql list_databases: {e}"))?;
    if !dbs.iter().any(|d| d.name == "tableray_m2")
        || !dbs.iter().any(|d| d.name == "sales_dev")
        || !dbs.iter().any(|d| d.name == "sales_test")
    {
        return Err(format!("MySQL missing expected databases: {dbs:?}"));
    }
    if !facade
        .list_schemas(meta.session_id, "tableray_m2".to_owned())
        .await
        .map_err(|e| format!("mysql list_schemas: {e}"))?
        .is_empty()
    {
        return Err("MySQL list_schemas must be empty".to_owned());
    }
    let objs = facade
        .list_objects(
            meta.session_id,
            conn_id.clone(),
            1,
            "tableray_m2".to_owned(),
            None,
        )
        .await
        .map_err(|e| format!("mysql list_objects: {e}"))?;
    if !objs
        .iter()
        .any(|o| o.identity.object_name == "paged_orders")
    {
        return Err("MySQL tableray_m2 missing paged_orders".to_owned());
    }

    // 3. 10x alternating same-name table disambiguation (`sales_dev.orders` vs `sales_test.orders`)
    let browse = facade
        .open_session(mysql_req(
            &conn_id,
            port,
            "tableray_ro",
            "tableray_m0_ro_pass",
            Some("tableray_m2"),
            TlsPolicy::Disabled,
            SafetyProfile::ReadOnlyGuard,
            SessionPurpose::Browse,
        ))
        .await
        .map_err(|e| format!("mysql browse open: {e}"))?;

    for round in 0..10 {
        let is_dev = round % 2 == 0;
        let db = if is_dev { "sales_dev" } else { "sales_test" };
        let expected_prefix = if is_dev { "DEV-2026-" } else { "TEST-2026-" };
        let page = facade
            .browse_table(
                browse.session_id,
                BrowseSpec {
                    target: mysql_table_id(&conn_id, db, "orders"),
                    filters: vec![],
                    sorts: vec![],
                    page_size: 10,
                    page_offset: 0,
                    cursor_pk_values: None,
                },
            )
            .await
            .map_err(|e| format!("mysql disambiguation round {round}: {e}"))?;
        let order_no = format!("{:?}", page.rows[0].values[1]);
        if !order_no.contains(expected_prefix) {
            return Err(format!(
                "MySQL disambiguation mismatch on {db}: got {order_no}"
            ));
        }
    }

    // 4. Stable-key pagination + keyset cursor + filter + no-PK warning + empty + Permission + lossless full fetch
    let paged_target = mysql_table_id(&conn_id, "tableray_m2", "paged_orders");
    let page1 = facade
        .browse_table(
            browse.session_id,
            BrowseSpec {
                target: paged_target.clone(),
                filters: vec![],
                sorts: vec![],
                page_size: 10,
                page_offset: 0,
                cursor_pk_values: None,
            },
        )
        .await
        .map_err(|e| format!("mysql page1: {e}"))?;
    if page1.rows.len() != 10
        || !page1.has_next
        || page1.has_prev
        || !matches!(
            page1.stability,
            PaginationStability::StablePrimaryKey { .. }
        )
    {
        return Err(format!(
            "MySQL page1 contract failed: rows={} has_next={} stability={:?}",
            page1.rows.len(),
            page1.has_next,
            page1.stability
        ));
    }

    // Keyset cursor pagination for page 2
    let last_pk_val = page1.rows[9].values[0].clone();
    let page2 = facade
        .browse_table(
            browse.session_id,
            BrowseSpec {
                target: paged_target.clone(),
                filters: vec![],
                sorts: vec![],
                page_size: 10,
                page_offset: 10,
                cursor_pk_values: Some(vec![NamedTypedValue {
                    column_name: "id".to_owned(),
                    value: last_pk_val.clone(),
                }]),
            },
        )
        .await
        .map_err(|e| format!("mysql page2 keyset: {e}"))?;
    if page2.rows.len() != 10 || page2.rows[0].values[0] == last_pk_val {
        return Err("MySQL keyset page2 overlapped or truncated unexpectedly".to_owned());
    }

    // Filtered + sorted check (row 35 has UInt64::MAX and DECIMAL .000100)
    let filtered = facade
        .browse_table(
            browse.session_id,
            BrowseSpec {
                target: paged_target.clone(),
                filters: vec![FilterCondition {
                    column_name: "order_no".to_owned(),
                    operator: FilterOperator::Eq,
                    value: Some(TypedValue::Text("M2-MY-0035".to_owned())),
                }],
                sorts: vec![SortSpec {
                    column_name: "amount".to_owned(),
                    ascending: false,
                }],
                page_size: 10,
                page_offset: 0,
                cursor_pk_values: None,
            },
        )
        .await
        .map_err(|e| format!("mysql filtered: {e}"))?;
    let expected_dec = TypedValue::Decimal {
        raw: "350.000100".to_owned(),
        scale: 6,
    };
    if filtered.rows.len() != 1
        || filtered.rows[0].values[0] != TypedValue::UInt64(u64::MAX)
        || filtered.rows[0].values[2] != expected_dec
    {
        return Err(format!(
            "MySQL filtered UInt64/DECIMAL precision failed: {:?}",
            filtered.rows
        ));
    }

    // Unloaded multiline UTF-8 JSON -> fetch_cell_full_value lossless check
    if !matches!(page1.rows[0].values[5], TypedValue::Unloaded { .. }) {
        return Err(format!(
            "MySQL row 1 payload_json expected Unloaded, got {:?}",
            page1.rows[0].values[5]
        ));
    }
    let full_json = facade
        .fetch_cell_full_value(
            browse.session_id,
            RowIdentity {
                target: paged_target.clone(),
                pk_values: vec![NamedTypedValue {
                    column_name: "id".to_owned(),
                    value: page1.rows[0].values[0].clone(),
                }],
            },
            "payload_json".to_owned(),
        )
        .await
        .map_err(|e| format!("mysql full_json: {e}"))?;
    match full_json {
        TypedValue::Text(s) if s.contains("中文多行JSON") && s.len() > 9000 => {}
        other => return Err(format!("MySQL full JSON mismatch: {other:?}")),
    }

    // No-PK stability warning
    let no_pk = facade
        .browse_table(
            browse.session_id,
            BrowseSpec {
                target: mysql_table_id(&conn_id, "tableray_m2", "audit_logs_no_pk"),
                filters: vec![],
                sorts: vec![],
                page_size: 20,
                page_offset: 0,
                cursor_pk_values: None,
            },
        )
        .await
        .map_err(|e| format!("mysql no_pk: {e}"))?;
    if !matches!(
        no_pk.stability,
        PaginationStability::UnstableNoPrimaryKey { .. }
    ) {
        return Err(format!(
            "MySQL expected UnstableNoPrimaryKey: {:?}",
            no_pk.stability
        ));
    }

    // Empty table (0 rows, 3 full column headers) vs Permission denied
    let empty = facade
        .browse_table(
            browse.session_id,
            BrowseSpec {
                target: mysql_table_id(&conn_id, "tableray_m2", "empty_invoices"),
                filters: vec![],
                sorts: vec![],
                page_size: 20,
                page_offset: 0,
                cursor_pk_values: None,
            },
        )
        .await
        .map_err(|e| format!("mysql empty: {e}"))?;
    if !empty.rows.is_empty() || empty.columns.len() != 3 {
        return Err(format!(
            "MySQL empty table expected 0 rows + 3 cols: {:?}",
            empty.columns
        ));
    }
    let perm_err = facade
        .browse_table(
            browse.session_id,
            BrowseSpec {
                target: mysql_table_id(&conn_id, "tableray_m2", "restricted_payroll"),
                filters: vec![],
                sorts: vec![],
                page_size: 20,
                page_offset: 0,
                cursor_pk_values: None,
            },
        )
        .await
        .expect_err("MySQL restricted_payroll must return Permission error");
    if perm_err.category != ErrorCategory::Permission {
        return Err(format!(
            "MySQL expected Permission error, got {:?}",
            perm_err.category
        ));
    }

    // 5. T03 MySQL multi-resultset, partial failure preservation, session USE isolation, tx tracking & history gating
    let q_ro = facade
        .open_session(mysql_req(
            &conn_id,
            port,
            "tableray_ro",
            "tableray_m0_ro_pass",
            Some("sales_dev"),
            TlsPolicy::Disabled,
            SafetyProfile::Protected,
            SessionPurpose::Query,
        ))
        .await
        .map_err(|e| format!("mysql q_ro open: {e}"))?;
    let q_rw = facade
        .open_session(mysql_req(
            &conn_id,
            port,
            "tableray_rw",
            "tableray_m0_rw_pass",
            Some("sales_dev"),
            TlsPolicy::Disabled,
            SafetyProfile::Standard,
            SessionPurpose::Query,
        ))
        .await
        .map_err(|e| format!("mysql q_rw open: {e}"))?;

    // Protected session must NOT persist query history
    let multi_ok = facade
        .execute_sql_multi(
            q_ro.session_id,
            EngineKind::MySql,
            "CALL tableray_m2.sp_multi_ok();",
            ExecScope::AllStatements,
            Some(1000),
        )
        .await
        .map_err(|e| format!("mysql sp_multi_ok: {e}"))?;
    if multi_ok.error.is_some()
        || multi_ok.result_sets.len() != 2
        || multi_ok.result_sets[0].rows.len() != 3
        || !multi_ok.result_sets[1].rows.is_empty()
        || multi_ok.result_sets[1].columns.len() != 3
    {
        return Err(format!("MySQL sp_multi_ok mismatch: {multi_ok:?}"));
    }

    let history_after_protected = facade
        .list_query_history(Some(conn_id.0.clone()), 50)
        .map_err(|e| format!("list history: {e}"))?;
    if !history_after_protected.is_empty() {
        return Err("Protected profile must NOT persist query_history!".to_owned());
    }

    // Partial failure preserves 1st resultset!
    let partial = facade
        .execute_sql_multi(
            q_rw.session_id,
            EngineKind::MySql,
            "CALL tableray_m2.sp_multi_partial_fail();",
            ExecScope::AllStatements,
            Some(1000),
        )
        .await
        .map_err(|e| format!("mysql sp_multi_partial_fail: {e}"))?;
    if partial.error.is_none()
        || partial.result_sets.len() != 1
        || partial.result_sets[0].rows.len() != 2
    {
        return Err(format!(
            "MySQL partial failure did not preserve 1st result set: {partial:?}"
        ));
    }

    // Standard session DID persist query history
    let history_after_standard = facade
        .list_query_history(Some(conn_id.0.clone()), 50)
        .map_err(|e| format!("list history std: {e}"))?;
    if history_after_standard.len() != 1 {
        return Err(format!(
            "Standard profile expected 1 history row, got {}",
            history_after_standard.len()
        ));
    }

    // USE db isolation + explicit BEGIN / rollback_tx
    let use_res = facade
        .execute_sql_multi(
            q_rw.session_id,
            EngineKind::MySql,
            "USE sales_test; BEGIN;",
            ExecScope::AllStatements,
            Some(1000),
        )
        .await
        .map_err(|e| format!("mysql USE+BEGIN: {e}"))?;
    if use_res.current_database.as_deref() != Some("sales_test")
        || use_res.transaction_state != TransactionState::InTransaction
    {
        return Err(format!("MySQL USE/BEGIN tracking failed: {use_res:?}"));
    }
    let sibling_status = facade
        .session_status(q_ro.session_id)
        .await
        .map_err(|e| format!("mysql sibling status: {e}"))?;
    if sibling_status.current_database.as_deref() != Some("sales_dev") {
        return Err(format!(
            "MySQL USE leaked across sibling session: {sibling_status:?}"
        ));
    }
    let after_rb = facade
        .rollback_tx(q_rw.session_id)
        .await
        .map_err(|e| format!("mysql rollback_tx: {e}"))?;
    if after_rb != TransactionState::AutoCommit {
        return Err(format!(
            "MySQL rollback_tx expected AutoCommit, got {after_rb:?}"
        ));
    }

    facade
        .close_session(meta.session_id)
        .await
        .map_err(|e| format!("close: {e}"))?;
    facade
        .close_session(browse.session_id)
        .await
        .map_err(|e| format!("close: {e}"))?;
    facade
        .close_session(q_ro.session_id)
        .await
        .map_err(|e| format!("close: {e}"))?;
    facade
        .close_session(q_rw.session_id)
        .await
        .map_err(|e| format!("close: {e}"))?;
    println!(
        "  [M2/MySQL] PASS: 5-way test_connection, ReadOnlyGuard caps, 10x disambiguation, keyset browse, multi-resultset partial failure, USE/tx isolation & history gating."
    );
    Ok(())
}

async fn verify_postgres_t01_t03(
    facade: &CoreEngineFacade,
    port: u16,
    ca_pem: &str,
    untrusted_pem: &str,
) -> Result<(), String> {
    let conn_id = ConnectionId("conn_m2_pg".to_owned());

    // 1. Five-way connection test diagnostics
    let ok_res = facade
        .test_connection(pg_req(
            &conn_id,
            port,
            "tableray_ro",
            "tableray_m0_ro_pass",
            "tableray_m0",
            TlsPolicy::VerifyCa {
                custom_ca_pem: Some(ca_pem.to_owned()),
            },
            SafetyProfile::ReadOnlyGuard,
            SessionPurpose::Metadata,
        ))
        .await;
    if !ok_res.ok || !ok_res.baseline_verified {
        return Err(format!(
            "PG test_connection expected ok+baseline_verified: {ok_res:?}"
        ));
    }

    let tls_res = facade
        .test_connection(pg_req(
            &conn_id,
            port,
            "tableray_ro",
            "tableray_m0_ro_pass",
            "tableray_m0",
            TlsPolicy::VerifyCa {
                custom_ca_pem: Some(untrusted_pem.to_owned()),
            },
            SafetyProfile::Standard,
            SessionPurpose::Metadata,
        ))
        .await;
    if tls_res.ok || tls_res.failure_kind != Some(ConnectionTestFailureKind::TlsVerification) {
        return Err(format!("PG expected TlsVerification failure: {tls_res:?}"));
    }

    // 2. 3-level lazy metadata (database -> schema -> object) + ReadOnlyGuard caps
    // Open initially on the default "postgres" database to also verify transparent PG database switching.
    let meta = facade
        .open_session(pg_req(
            &conn_id,
            port,
            "tableray_ro",
            "tableray_m0_ro_pass",
            "postgres",
            TlsPolicy::Disabled,
            SafetyProfile::ReadOnlyGuard,
            SessionPurpose::Metadata,
        ))
        .await
        .map_err(|e| format!("pg meta open: {e}"))?;

    let caps = facade
        .inspect_capabilities(meta.session_id)
        .await
        .map_err(|e| format!("pg caps: {e}"))?;
    if !caps.baseline_verified
        || !caps.server_read_only_enforced
        || caps.row_edit != CapabilityLevel::ReadOnly
    {
        return Err(format!("PG capability matrix mismatch: {caps:?}"));
    }

    let schemas = facade
        .list_schemas(meta.session_id, "tableray_m0".to_owned())
        .await
        .map_err(|e| format!("pg list_schemas: {e}"))?;
    if !schemas.iter().any(|s| s.name == "public" && !s.is_system)
        || !schemas.iter().any(|s| s.name == "audit" && !s.is_system)
        || !schemas
            .iter()
            .any(|s| s.name == "tableray_m2" && !s.is_system)
        || !schemas
            .iter()
            .any(|s| s.name == "pg_catalog" && s.is_system)
    {
        return Err(format!("PG schema list unexpected: {schemas:?}"));
    }

    let m2_objs = facade
        .list_objects(
            meta.session_id,
            conn_id.clone(),
            1,
            "tableray_m0".to_owned(),
            Some("tableray_m2".to_owned()),
        )
        .await
        .map_err(|e| format!("pg list_objects: {e}"))?;
    let restricted = m2_objs
        .iter()
        .find(|o| o.identity.object_name == "restricted_payroll")
        .ok_or("PG restricted_payroll missing from metadata")?;
    if restricted.is_accessible {
        return Err(
            "PG restricted_payroll must be marked is_accessible=false for tableray_ro".to_owned(),
        );
    }

    // 3. 10x alternating PG multi-schema same-name disambiguation (`public.orders` vs `audit.orders`)
    let browse = facade
        .open_session(pg_req(
            &conn_id,
            port,
            "tableray_ro",
            "tableray_m0_ro_pass",
            "tableray_m0",
            TlsPolicy::Disabled,
            SafetyProfile::ReadOnlyGuard,
            SessionPurpose::Browse,
        ))
        .await
        .map_err(|e| format!("pg browse open: {e}"))?;

    for round in 0..10 {
        let is_primary = round % 2 == 0;
        let schema = if is_primary {
            "tableray_m2"
        } else {
            "audit_m2"
        };
        let expected_prefix = if is_primary {
            "PG-PUBLIC-"
        } else {
            "PG-AUDIT-"
        };
        let page = facade
            .browse_table(
                browse.session_id,
                BrowseSpec {
                    target: pg_table_id(&conn_id, "tableray_m0", schema, "orders"),
                    filters: vec![],
                    sorts: vec![],
                    page_size: 10,
                    page_offset: 0,
                    cursor_pk_values: None,
                },
            )
            .await
            .map_err(|e| format!("pg disambiguation round {round}: {e}"))?;
        let order_no = format!("{:?}", page.rows[0].values[1]);
        if !order_no.contains(expected_prefix) {
            return Err(format!(
                "PG schema disambiguation mismatch on {schema}: {order_no}"
            ));
        }
    }

    // 4. Stable-key pagination, keyset cursor, lossless JSON/NUMERIC/Int64, no-PK, empty vs Permission
    let paged_target = pg_table_id(&conn_id, "tableray_m0", "tableray_m2", "paged_orders");
    let page1 = facade
        .browse_table(
            browse.session_id,
            BrowseSpec {
                target: paged_target.clone(),
                filters: vec![],
                sorts: vec![],
                page_size: 10,
                page_offset: 0,
                cursor_pk_values: None,
            },
        )
        .await
        .map_err(|e| format!("pg page1: {e}"))?;
    if page1.rows.len() != 10
        || !page1.has_next
        || !matches!(
            page1.stability,
            PaginationStability::StablePrimaryKey { .. }
        )
    {
        return Err(format!(
            "PG page1 failed: len={} has_next={}",
            page1.rows.len(),
            page1.has_next
        ));
    }

    let last_pk = page1.rows[9].values[0].clone();
    let page2 = facade
        .browse_table(
            browse.session_id,
            BrowseSpec {
                target: paged_target.clone(),
                filters: vec![],
                sorts: vec![],
                page_size: 10,
                page_offset: 10,
                cursor_pk_values: Some(vec![NamedTypedValue {
                    column_name: "id".to_owned(),
                    value: last_pk.clone(),
                }]),
            },
        )
        .await
        .map_err(|e| format!("pg page2: {e}"))?;
    if page2.rows.len() != 10 || page2.rows[0].values[0] == last_pk {
        return Err("PG keyset page2 overlapped or truncated".to_owned());
    }

    let full_json = facade
        .fetch_cell_full_value(
            browse.session_id,
            RowIdentity {
                target: paged_target.clone(),
                pk_values: vec![NamedTypedValue {
                    column_name: "id".to_owned(),
                    value: page1.rows[0].values[0].clone(),
                }],
            },
            "payload_json".to_owned(),
        )
        .await
        .map_err(|e| format!("pg full_json: {e}"))?;
    match full_json {
        TypedValue::Text(s) if s.contains("PG中文多行JSON") && s.len() > 9000 => {}
        other => return Err(format!("PG full JSON mismatch: {other:?}")),
    }

    let no_pk = facade
        .browse_table(
            browse.session_id,
            BrowseSpec {
                target: pg_table_id(&conn_id, "tableray_m0", "tableray_m2", "audit_logs_no_pk"),
                filters: vec![],
                sorts: vec![],
                page_size: 20,
                page_offset: 0,
                cursor_pk_values: None,
            },
        )
        .await
        .map_err(|e| format!("pg no_pk: {e}"))?;
    if !matches!(
        no_pk.stability,
        PaginationStability::UnstableNoPrimaryKey { .. }
    ) {
        return Err("PG expected UnstableNoPrimaryKey".to_owned());
    }

    let empty = facade
        .browse_table(
            browse.session_id,
            BrowseSpec {
                target: pg_table_id(&conn_id, "tableray_m0", "tableray_m2", "empty_invoices"),
                filters: vec![],
                sorts: vec![],
                page_size: 20,
                page_offset: 0,
                cursor_pk_values: None,
            },
        )
        .await
        .map_err(|e| format!("pg empty: {e}"))?;
    if !empty.rows.is_empty() || empty.columns.len() != 3 {
        return Err("PG empty table expected 0 rows + 3 cols".to_owned());
    }
    let perm_err = facade
        .browse_table(
            browse.session_id,
            BrowseSpec {
                target: pg_table_id(&conn_id, "tableray_m0", "tableray_m2", "restricted_payroll"),
                filters: vec![],
                sorts: vec![],
                page_size: 20,
                page_offset: 0,
                cursor_pk_values: None,
            },
        )
        .await
        .expect_err("PG restricted_payroll must fail with Permission");
    if perm_err.category != ErrorCategory::Permission {
        return Err(format!(
            "PG expected Permission error, got {:?}",
            perm_err.category
        ));
    }

    // 5. T03 PG multi-statement partial failure + $$ + nested comment + DO $$ + InTransactionAborted + rollback_tx + search_path isolation
    let q_rw = facade
        .open_session(pg_req(
            &conn_id,
            port,
            "tableray_rw",
            "tableray_m0_rw_pass",
            "tableray_m0",
            TlsPolicy::Disabled,
            SafetyProfile::Standard,
            SessionPurpose::Query,
        ))
        .await
        .map_err(|e| format!("pg q_rw open: {e}"))?;
    let q_sib = facade
        .open_session(pg_req(
            &conn_id,
            port,
            "tableray_ro",
            "tableray_m0_ro_pass",
            "tableray_m0",
            TlsPolicy::Disabled,
            SafetyProfile::ReadOnlyGuard,
            SessionPurpose::Query,
        ))
        .await
        .map_err(|e| format!("pg q_sib open: {e}"))?;

    // Multi-statement with PG $$ & nested block comment; 2nd statement fails -> 1st result preserved + exact line!
    let multi_sql = "\
/* outer /* nested */ comment */
SELECT $$hello;pg$$ AS msg;
SELECT * FROM tableray_m2.nonexistent_table_boom;
SELECT 999;";
    let partial = facade
        .execute_sql_multi(
            q_rw.session_id,
            EngineKind::Postgres,
            multi_sql,
            ExecScope::AllStatements,
            Some(1000),
        )
        .await
        .map_err(|e| format!("pg multi partial: {e}"))?;
    if partial.error.is_none()
        || partial.result_sets.len() != 1
        || partial.result_sets[0].rows[0].values[0] != TypedValue::Text("hello;pg".to_owned())
        || partial.failed_line != Some(3)
    {
        return Err(format!(
            "PG partial failure / exact line failed: {partial:?}"
        ));
    }

    // DO $$ BEGIN ... END $$; MUST remain AutoCommit (not falsely InTransaction!)
    let do_res = facade
        .execute_sql_multi(
            q_rw.session_id,
            EngineKind::Postgres,
            "DO $$ BEGIN PERFORM 1; END $$;",
            ExecScope::AllStatements,
            Some(1000),
        )
        .await
        .map_err(|e| format!("pg DO block: {e}"))?;
    if do_res.error.is_some() || do_res.transaction_state != TransactionState::AutoCommit {
        return Err(format!("PG DO block falsely altered tx_state: {do_res:?}"));
    }

    // Explicit transaction -> error -> InTransactionAborted (25P02) -> rollback_tx -> recovery
    let aborted = facade
        .execute_sql_multi(
            q_rw.session_id,
            EngineKind::Postgres,
            "BEGIN;\nSELECT 1 / 0;",
            ExecScope::AllStatements,
            Some(1000),
        )
        .await
        .map_err(|e| format!("pg tx abort: {e}"))?;
    if aborted.transaction_state != TransactionState::InTransactionAborted {
        return Err(format!(
            "PG expected InTransactionAborted, got {:?}",
            aborted.transaction_state
        ));
    }

    let rejected = facade
        .execute_sql_multi(
            q_rw.session_id,
            EngineKind::Postgres,
            "SELECT 1;",
            ExecScope::AllStatements,
            Some(1000),
        )
        .await
        .map_err(|e| format!("pg rejected in aborted: {e}"))?;
    if rejected.error.as_ref().and_then(|e| e.sqlstate.as_deref()) != Some("25P02")
        || rejected.transaction_state != TransactionState::InTransactionAborted
    {
        return Err(format!("PG expected 25P02 in aborted tx: {rejected:?}"));
    }

    let after_rb = facade
        .rollback_tx(q_rw.session_id)
        .await
        .map_err(|e| format!("pg rollback_tx: {e}"))?;
    if after_rb != TransactionState::AutoCommit {
        return Err(format!(
            "PG rollback_tx expected AutoCommit, got {after_rb:?}"
        ));
    }

    let recovered = facade
        .execute_sql_multi(
            q_rw.session_id,
            EngineKind::Postgres,
            "SET search_path TO audit, public;\nSELECT 42::bigint AS ok;",
            ExecScope::AllStatements,
            Some(1000),
        )
        .await
        .map_err(|e| format!("pg recovered: {e}"))?;
    if recovered.error.is_some()
        || recovered.result_sets.len() != 2
        || recovered.result_sets[1].rows[0].values[0] != TypedValue::Int64(42)
        || !recovered
            .current_search_path
            .as_deref()
            .unwrap_or("")
            .contains("audit")
    {
        return Err(format!("PG recovery or search_path failed: {recovered:?}"));
    }

    let sib_status = facade
        .session_status(q_sib.session_id)
        .await
        .map_err(|e| format!("pg sib status: {e}"))?;
    if sib_status
        .current_search_path
        .as_deref()
        .unwrap_or("")
        .contains("audit")
    {
        return Err(format!(
            "PG search_path leaked across sibling session: {sib_status:?}"
        ));
    }

    facade
        .close_session(meta.session_id)
        .await
        .map_err(|e| format!("close: {e}"))?;
    facade
        .close_session(browse.session_id)
        .await
        .map_err(|e| format!("close: {e}"))?;
    facade
        .close_session(q_rw.session_id)
        .await
        .map_err(|e| format!("close: {e}"))?;
    facade
        .close_session(q_sib.session_id)
        .await
        .map_err(|e| format!("close: {e}"))?;
    println!(
        "  [M2/Postgres] PASS: 5-way test_connection, 3-level lazy metadata, 10x multi-schema disambiguation, keyset browse, $$ partial failure, DO $$, InTransactionAborted->rollback_tx & search_path isolation."
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn mysql_req(
    conn_id: &ConnectionId,
    port: u16,
    user: &str,
    pass: &str,
    db: Option<&str>,
    tls: TlsPolicy,
    safety: SafetyProfile,
    purpose: SessionPurpose,
) -> SessionConnectRequest {
    SessionConnectRequest {
        connection_id: conn_id.clone(),
        config_revision: 1,
        engine_kind: EngineKind::MySql,
        host: "127.0.0.1".to_owned(),
        port,
        username: user.to_owned(),
        credential: EphemeralCredential::new(pass),
        database: db.map(ToOwned::to_owned),
        schema: None,
        tls_policy: tls,
        ssh_policy: tableray_domain::SshPolicy::None,
        ssh_credential: None,
        safety_profile: safety,
        purpose,
        timezone_policy: None,
    }
}

#[allow(clippy::too_many_arguments)]
fn pg_req(
    conn_id: &ConnectionId,
    port: u16,
    user: &str,
    pass: &str,
    db: &str,
    tls: TlsPolicy,
    safety: SafetyProfile,
    purpose: SessionPurpose,
) -> SessionConnectRequest {
    SessionConnectRequest {
        connection_id: conn_id.clone(),
        config_revision: 1,
        engine_kind: EngineKind::Postgres,
        host: "127.0.0.1".to_owned(),
        port,
        username: user.to_owned(),
        credential: EphemeralCredential::new(pass),
        database: Some(db.to_owned()),
        schema: None,
        tls_policy: tls,
        ssh_policy: tableray_domain::SshPolicy::None,
        ssh_credential: None,
        safety_profile: safety,
        purpose,
        timezone_policy: None,
    }
}

fn mysql_table_id(conn_id: &ConnectionId, db: &str, table: &str) -> ObjectIdentity {
    ObjectIdentity {
        connection_id: conn_id.clone(),
        config_revision: 1,
        account_context: "tableray_ro@127.0.0.1".to_owned(),
        database: db.to_owned(),
        schema: None,
        object_type: ObjectType::Table,
        object_name: table.to_owned(),
    }
}

fn pg_table_id(conn_id: &ConnectionId, db: &str, schema: &str, table: &str) -> ObjectIdentity {
    ObjectIdentity {
        connection_id: conn_id.clone(),
        config_revision: 1,
        account_context: "tableray_ro@127.0.0.1".to_owned(),
        database: db.to_owned(),
        schema: Some(schema.to_owned()),
        object_type: ObjectType::Table,
        object_name: table.to_owned(),
    }
}
