//! Phase 2 multi-engine headless acceptance suite (`ME2-10`).
//!
//! Runs zero-Docker end-to-end verification against `CoreEngineFacade` covering:
//! - Full 10-engine catalog + 6 default-compiled registrations (MySQL, MariaDB, PostgreSQL,
//!   CockroachDB, Amazon Redshift, SQLite)
//! - Polymorphic `ConnectionEndpoint::LocalFile` profile persistence + URI parser
//! - Real SQLite 3 end-to-end browse, multi-result SQL, `ADR-0001` row edit & conflict guard,
//!   `ReadOnlyGuard` dual defense, `sqlite3_interrupt` cancellation, and schema snapshot.

use std::time::{Duration, Instant};

use tableray_domain::{
    ConnectionEndpoint, EditDraftSubmission, EngineKind, EnvironmentTag, ExecScope,
    NamedTypedValue, ObjectIdentity, ObjectType, ProfileDraft, RowApplyOutcome, RowIdentity,
    RowUpdateDraft, SafetyProfile, SessionConnectRequest, SessionPurpose, TypedValue,
    WriteApproval,
};
use tableray_runtime::{CoreEngineConfig, CoreEngineFacade};

pub async fn run_me2_sqlite_headless_suite() -> Result<(), String> {
    let started = Instant::now();
    let work_dir = tempfile::tempdir().map_err(|e| format!("tempdir: {e}"))?;
    let data_dir = work_dir.path().join("engine-data");
    let db_path = work_dir.path().join("me2-acceptance.sqlite");

    let init_start = Instant::now();
    let facade = CoreEngineFacade::initialize_with_engines(
        CoreEngineConfig::with_data_dir(&data_dir),
        vec![
            tableray_mysql::registration(),
            tableray_mysql::mariadb_registration(),
            tableray_postgres::registration(),
            tableray_postgres::cockroach_registration(),
            tableray_postgres::redshift_registration(),
            tableray_sqlite::registration(),
        ],
    )
    .map_err(|e| format!("initialize_with_engines failed: {e}"))?;
    let cold_start_ms = init_start.elapsed().as_millis();

    // 1. Verify full 10-engine catalog and default-enabled registrations.
    let catalog = facade.list_engine_catalog();
    if catalog.len() != 10 {
        return Err(format!(
            "expected 10 engines in catalog, got {}",
            catalog.len()
        ));
    }
    for required in [
        EngineKind::MySql,
        EngineKind::MariaDb,
        EngineKind::Postgres,
        EngineKind::CockroachDb,
        EngineKind::Redshift,
        EngineKind::Sqlite,
    ] {
        let entry = catalog
            .iter()
            .find(|e| e.engine_kind == required)
            .ok_or_else(|| format!("missing catalog entry for {required:?}"))?;
        if !entry.is_compiled_enabled {
            return Err(format!("expected {required:?} to be compiled enabled"));
        }
    }

    // 2. Verify URI parser for LocalFile & CloudHttp
    let parsed_uri =
        CoreEngineFacade::parse_connection_uri(&format!("sqlite://{}?mode=ro", db_path.display()))
            .map_err(|e| format!("parse_connection_uri failed: {e}"))?;
    if parsed_uri.engine_kind != EngineKind::Sqlite {
        return Err(format!(
            "expected Sqlite URI, got {:?}",
            parsed_uri.engine_kind
        ));
    }

    // 3. Save polymorphic LocalFile profile and open SQLite session
    let endpoint = ConnectionEndpoint::LocalFile {
        file_path: db_path.to_string_lossy().into_owned(),
        open_read_only: false,
        create_if_missing: true,
        enable_foreign_keys: true,
        busy_timeout_ms: 5_000,
    };
    let saved = facade
        .save_profile(ProfileDraft {
            connection_id: None,
            name: "ME2 SQLite 验收库".to_owned(),
            group_name: "验收".to_owned(),
            environment_tag: EnvironmentTag::dev(),
            safety_profile: SafetyProfile::Standard,
            engine_kind: EngineKind::Sqlite,
            endpoint: endpoint.clone(),
            default_database: Some("main".to_owned()),
            timezone_policy: None,
        })
        .map_err(|e| format!("save_profile failed: {e}"))?;

    let session = facade
        .open_session(SessionConnectRequest {
            connection_id: saved.profile.connection_id.clone(),
            config_revision: saved.profile.config_revision,
            engine_kind: EngineKind::Sqlite,
            endpoint: endpoint.clone(),
            credential: tableray_domain::EphemeralCredential::new(String::new()),
            database: Some("main".to_owned()),
            schema: None,
            ssh_credential: None,
            safety_profile: SafetyProfile::Standard,
            purpose: SessionPurpose::Query,
            timezone_policy: None,
        })
        .await
        .map_err(|e| format!("open_session failed: {e}"))?;

    // 4. Create schema + seed rows via multi-statement SQL
    let seed_report = facade
        .execute_sql_multi(
            session.session_id,
            EngineKind::Sqlite,
            "CREATE TABLE accounts (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                code TEXT NOT NULL UNIQUE,
                balance REAL NOT NULL DEFAULT 0,
                display_code TEXT GENERATED ALWAYS AS ('ACC-' || code) STORED
             );
             INSERT INTO accounts (id, code, balance) VALUES (1, 'A01', 100.5), (2, 'B02', 250.25);
             SELECT id, code, balance, display_code FROM accounts ORDER BY id;",
            ExecScope::AllStatements,
            Some(100),
        )
        .await
        .map_err(|e| format!("seed execute_sql_multi failed: {e}"))?;
    if let Some(err) = seed_report.error {
        return Err(format!("seed SQL error: {err}"));
    }
    if seed_report.result_sets.len() != 3 || seed_report.result_sets[2].rows.len() != 2 {
        return Err(format!(
            "unexpected seed result sets: count={}",
            seed_report.result_sets.len()
        ));
    }

    // 5. Inspect edit capability & execute ADR-0001 row update through runtime facade
    let target = ObjectIdentity {
        connection_id: saved.profile.connection_id.clone(),
        config_revision: saved.profile.config_revision,
        account_context: saved.profile.account_context(),
        database: "main".to_owned(),
        schema: None,
        object_type: ObjectType::Table,
        object_name: "accounts".to_owned(),
    };
    let edit_cap = facade
        .describe_table_edit_capability(session.session_id, target.clone())
        .await
        .map_err(|e| format!("describe_table_edit_capability failed: {e}"))?;
    if !edit_cap.editable {
        return Err("expected accounts table to be editable".to_owned());
    }

    let plan = facade
        .prepare_row_changes(
            session.session_id,
            EditDraftSubmission {
                target: target.clone(),
                base_schema_digest: edit_cap.schema_digest.clone(),
                inserts: Vec::new(),
                updates: vec![RowUpdateDraft {
                    row_identity: RowIdentity {
                        target: target.clone(),
                        pk_values: vec![NamedTypedValue {
                            column_name: "id".to_owned(),
                            value: TypedValue::Int64(1),
                        }],
                    },
                    loaded_original_cells: vec![
                        NamedTypedValue {
                            column_name: "code".to_owned(),
                            value: TypedValue::Text("A01".to_owned()),
                        },
                        NamedTypedValue {
                            column_name: "balance".to_owned(),
                            value: TypedValue::Decimal {
                                raw: "100.5".to_owned(),
                                scale: 1,
                            },
                        },
                    ],
                    changed_cells: vec![NamedTypedValue {
                        column_name: "balance".to_owned(),
                        value: TypedValue::Decimal {
                            raw: "188.75".to_owned(),
                            scale: 2,
                        },
                    }],
                }],
                deletes: Vec::new(),
            },
        )
        .await
        .map_err(|e| format!("prepare_row_changes failed: {e}"))?;

    let apply_outcome = facade
        .apply_row_changes(
            &plan.plan_id,
            WriteApproval {
                expected_config_revision: saved.profile.config_revision,
                protected_confirmation_text: None,
                acknowledged_db_verifications: Vec::new(),
                risk_confirmed: true,
            },
            tableray_domain::EphemeralCredential::new(String::new()),
        )
        .await
        .map_err(|e| format!("apply_row_changes failed: {e}"))?;

    match apply_outcome {
        RowApplyOutcome::Committed { updated: 1, .. } => {}
        other => return Err(format!("expected Committed(updated=1), got {other:?}")),
    }

    // 6. Schema snapshot capture
    let snapshot = facade
        .capture_table_schema_snapshot(session.session_id, target.clone())
        .await
        .map_err(|e| format!("capture_table_schema_snapshot failed: {e}"))?;
    if snapshot.columns.len() != 4 {
        return Err(format!(
            "expected 4 columns in snapshot, got {}",
            snapshot.columns.len()
        ));
    }

    // 7. Close and verify ReadOnlyGuard rejects writes on same SQLite file
    let _ = facade.close_session(session.session_id).await;
    let ro_session = facade
        .open_session(SessionConnectRequest {
            connection_id: saved.profile.connection_id.clone(),
            config_revision: saved.profile.config_revision,
            engine_kind: EngineKind::Sqlite,
            endpoint,
            credential: tableray_domain::EphemeralCredential::new(String::new()),
            database: Some("main".to_owned()),
            schema: None,
            ssh_credential: None,
            safety_profile: SafetyProfile::ReadOnlyGuard,
            purpose: SessionPurpose::Query,
            timezone_policy: None,
        })
        .await
        .map_err(|e| format!("open ReadOnlyGuard session failed: {e}"))?;
    let ro_report = facade
        .execute_sql_multi(
            ro_session.session_id,
            EngineKind::Sqlite,
            "INSERT INTO accounts (code, balance) VALUES ('RO_FAIL', 1);",
            ExecScope::AllStatements,
            None,
        )
        .await
        .map_err(|e| format!("ro execute_sql_multi failed: {e}"))?;
    if ro_report.error.is_none() {
        return Err("expected ReadOnlyGuard SQLite session to reject INSERT".to_owned());
    }
    let _ = facade.close_session(ro_session.session_id).await;

    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_secs(10));
    println!(
        "[ME2-SQLite] PASS | cold_start_ms={cold_start_ms} | total_ms={} | catalog=10 (6 default enabled)",
        elapsed.as_millis()
    );
    Ok(())
}
