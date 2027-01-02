//! ME1 Multi-Version Matrix headless acceptance suite (`docs/plan-multi-engine-phase1.md §4.1`).
//!
//! Invoked per-container by `scripts/test-dbs-matrix.sh` via `--suite me1`.

use std::env;
use std::time::Duration;

use tableray_domain::{
    BrowseSpec, CancelDispatchOutcome, CapabilityLevel, ColumnDefaultKind, ColumnEditMode,
    ColumnPosition, DdlExecutionEligibility, DraftAddColumn, EditDraftSubmission, EngineKind,
    EnvironmentTag, EphemeralCredential, ErrorCategory, ExecScope, NamedTypedValue, ObjectIdentity,
    ProfileDraft, RowApplyOutcome, RowIdentity, RowUpdateDraft, SafetyProfile,
    SchemaCompareOptions, SessionConnectRequest, SessionPurpose, SnapshotScopeKind, SshPolicy,
    SupportTier, TableSchemaDraft, TlsPolicy, TypedValue, WriteApproval,
};
use tableray_runtime::{CoreEngineConfig, CoreEngineFacade};

struct Me1TargetConfig {
    engine_kind: EngineKind,
    host: String,
    port: u16,
    user: String,
    password: String,
    database: String,
    schema: Option<String>,
    expected_tier: SupportTier,
    expected_flavor_code: Option<String>,
    tls_policy: TlsPolicy,
}

impl Me1TargetConfig {
    fn from_env() -> Result<Self, String> {
        let engine_raw = env::var("TABLERAY_ME1_ENGINE")
            .map_err(|_| "Missing TABLERAY_ME1_ENGINE (expected mysql|postgres)".to_owned())?;
        let engine_kind = EngineKind::from_slug_compat(&engine_raw)
            .ok_or_else(|| format!("Unsupported TABLERAY_ME1_ENGINE='{engine_raw}'"))?;
        let host = env::var("TABLERAY_ME1_HOST").unwrap_or_else(|_| "127.0.0.1".to_owned());
        let default_port = match engine_kind {
            EngineKind::MySql | EngineKind::MariaDb => 23306,
            _ => 25432,
        };
        let port: u16 = env::var("TABLERAY_ME1_PORT")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(default_port);
        let user = env::var("TABLERAY_ME1_USER").unwrap_or_else(|_| match engine_kind {
            EngineKind::MySql | EngineKind::MariaDb => "root".to_owned(),
            _ => "postgres".to_owned(),
        });
        let password =
            env::var("TABLERAY_ME1_PASSWORD").unwrap_or_else(|_| "tableray_me1_root".to_owned());
        let database =
            env::var("TABLERAY_ME1_DATABASE").unwrap_or_else(|_| "tableray_me1".to_owned());
        let schema = env::var("TABLERAY_ME1_SCHEMA")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| match engine_kind {
                EngineKind::MySql | EngineKind::MariaDb => None,
                _ => Some("tableray_me1".to_owned()),
            });
        let tier_raw = env::var("TABLERAY_ME1_EXPECTED_TIER")
            .map_err(|_| "Missing TABLERAY_ME1_EXPECTED_TIER (tier1|tier2|tier3)".to_owned())?;
        let expected_tier = match tier_raw.to_ascii_lowercase().as_str() {
            "tier1" | "tier1_verified" => SupportTier::Tier1Verified,
            "tier2" | "tier2_compatible_degraded" => SupportTier::Tier2CompatibleDegraded,
            "tier3" | "tier3_read_only_fallback" => SupportTier::Tier3ReadOnlyFallback,
            other => {
                return Err(format!(
                    "Invalid TABLERAY_ME1_EXPECTED_TIER='{other}' (expected tier1|tier2|tier3)"
                ));
            }
        };
        let expected_flavor_code = env::var("TABLERAY_ME1_EXPECTED_FLAVOR")
            .ok()
            .filter(|s| !s.trim().is_empty());
        let tls_mode = env::var("TABLERAY_ME1_TLS_MODE").unwrap_or_else(|_| "disabled".to_owned());
        let tls_policy = match tls_mode.as_str() {
            "disabled" => TlsPolicy::Disabled,
            "required_no_verify" => TlsPolicy::RequiredNoVerify,
            other => {
                return Err(format!("Unsupported TABLERAY_ME1_TLS_MODE='{other}'"));
            }
        };
        Ok(Self {
            engine_kind,
            host,
            port,
            user,
            password,
            database,
            schema,
            expected_tier,
            expected_flavor_code,
            tls_policy,
        })
    }
}

pub async fn run_me1_matrix_suite() -> Result<(), String> {
    let cfg = Me1TargetConfig::from_env()?;
    let dir = tempfile::tempdir().map_err(|e| format!("tempdir: {e}"))?;
    let facade = CoreEngineFacade::initialize_with_engines(
        CoreEngineConfig::with_data_dir(dir.path()),
        vec![
            tableray_mysql::registration(),
            tableray_postgres::registration(),
        ],
    )
    .map_err(|e| format!("initialize facade: {e}"))?;

    let saved = facade
        .save_profile(ProfileDraft {
            connection_id: None,
            name: format!("ME1-{}-{}", cfg.engine_kind.as_slug(), cfg.port),
            group_name: "ME1".to_owned(),
            environment_tag: EnvironmentTag::dev(),
            safety_profile: SafetyProfile::Standard,
            engine_kind: cfg.engine_kind,
            endpoint: tableray_domain::ConnectionEndpoint::Tcp {
                host: cfg.host.clone(),
                port: cfg.port,
                username: cfg.user.clone(),
                tls_policy: cfg.tls_policy.clone(),
                ssh_policy: SshPolicy::None,
                credential_ref: None,
            },
            default_database: Some(cfg.database.clone()),
            timezone_policy: None,
        })
        .map_err(|e| format!("save_profile: {e}"))?
        .profile;

    let make_req = |safety: SafetyProfile, purpose: SessionPurpose| {
        SessionConnectRequest::tcp(
            saved.connection_id.clone(),
            saved.config_revision,
            cfg.engine_kind,
            cfg.host.clone(),
            cfg.port,
            cfg.user.clone(),
            EphemeralCredential::new(cfg.password.clone()),
            Some(cfg.database.clone()),
            cfg.schema.clone(),
            cfg.tls_policy.clone(),
            SshPolicy::None,
            None,
            safety,
            purpose,
            None,
        )
    };

    // 1. Handshake test_connection + SupportTier + ServerFlavor verification
    let test_res = facade
        .test_connection(make_req(SafetyProfile::Standard, SessionPurpose::Metadata))
        .await;
    if !test_res.ok {
        return Err(format!(
            "test_connection failed: {} ({})",
            test_res.summary, test_res.next_action
        ));
    }
    if test_res.support_tier != Some(cfg.expected_tier) {
        return Err(format!(
            "Expected support_tier={:?}, got {:?} (version={:?}, flavor={:?})",
            cfg.expected_tier,
            test_res.support_tier,
            test_res.server_version,
            test_res.server_flavor
        ));
    }
    if test_res.baseline_verified != (cfg.expected_tier == SupportTier::Tier1Verified) {
        return Err(format!(
            "baseline_verified mismatch: got {}, expected {}",
            test_res.baseline_verified,
            cfg.expected_tier == SupportTier::Tier1Verified
        ));
    }
    if let Some(expected_flavor) = &cfg.expected_flavor_code {
        let actual_code = test_res
            .server_flavor
            .as_ref()
            .map(|f| f.code())
            .unwrap_or_default();
        if &actual_code != expected_flavor {
            return Err(format!(
                "Expected flavor_code='{expected_flavor}', got '{actual_code}'"
            ));
        }
    }

    // 2. ReadOnlyGuard enforcement (covers MySQL tx_read_only / transaction_read_only & PG default_transaction_read_only)
    let ro_sess = facade
        .open_session(make_req(
            SafetyProfile::ReadOnlyGuard,
            SessionPurpose::Metadata,
        ))
        .await
        .map_err(|e| format!("open ReadOnlyGuard session: {e}"))?;
    let ro_caps = facade
        .inspect_capabilities(ro_sess.session_id)
        .await
        .map_err(|e| format!("inspect ReadOnlyGuard caps: {e}"))?;
    if !ro_caps.server_read_only_enforced {
        return Err(format!(
            "ReadOnlyGuard did not enforce server read-only mode on {}",
            ro_caps.server_version
        ));
    }
    let _ = facade.close_session(ro_sess.session_id).await;

    // 3. Standard Metadata/Browse/Query session + capability assertions
    let meta_sess = facade
        .open_session(make_req(SafetyProfile::Standard, SessionPurpose::Metadata))
        .await
        .map_err(|e| format!("open standard metadata session: {e}"))?;
    let caps = facade
        .inspect_capabilities(meta_sess.session_id)
        .await
        .map_err(|e| format!("inspect standard caps: {e}"))?;
    if caps.support_tier != cfg.expected_tier {
        return Err(format!(
            "Session capability support_tier={:?} != expected {:?}",
            caps.support_tier, cfg.expected_tier
        ));
    }
    let parsed_ver = caps
        .parsed_version
        .clone()
        .ok_or_else(|| format!("parsed_version missing for '{}'", caps.server_version))?;

    let dbs = facade
        .list_databases(meta_sess.session_id)
        .await
        .map_err(|e| format!("list_databases: {e}"))?;
    if !dbs.iter().any(|d| d.name == cfg.database) {
        return Err(format!("list_databases did not contain '{}'", cfg.database));
    }
    if cfg.engine_kind == EngineKind::Postgres {
        let schemas = facade
            .list_schemas(meta_sess.session_id, cfg.database.clone())
            .await
            .map_err(|e| format!("list_schemas: {e}"))?;
        if !schemas.iter().any(|s| s.name == "tableray_me1") {
            return Err("list_schemas did not contain 'tableray_me1'".to_owned());
        }
    }
    let objects = facade
        .list_objects(
            meta_sess.session_id,
            saved.connection_id.clone(),
            saved.config_revision,
            cfg.database.clone(),
            cfg.schema.clone(),
        )
        .await
        .map_err(|e| format!("list_objects: {e}"))?;
    let orders_obj = objects
        .into_iter()
        .find(|o| o.identity.object_name == "orders")
        .ok_or_else(|| "list_objects did not contain 'orders'".to_owned())?;
    let target = orders_obj.identity;

    let browse = facade
        .browse_table(
            meta_sess.session_id,
            BrowseSpec {
                target: target.clone(),
                filters: Vec::new(),
                sorts: Vec::new(),
                page_size: 20,
                page_offset: 0,
                cursor_pk_values: None,
            },
        )
        .await
        .map_err(|e| format!("browse_table: {e}"))?;
    if browse.rows.len() < 3 {
        return Err(format!(
            "browse_table expected >= 3 seed rows, got {}",
            browse.rows.len()
        ));
    }

    let query_report = facade
        .execute_sql_multi(
            meta_sess.session_id,
            cfg.engine_kind,
            "SELECT 1 AS ping;",
            ExecScope::AllStatements,
            Some(10),
        )
        .await
        .map_err(|e| format!("execute_sql_multi: {e}"))?;
    if query_report.error.is_some() || query_report.result_sets.len() != 1 {
        return Err(format!(
            "execute_sql_multi failed: {:?}",
            query_report.error
        ));
    }

    // 4. Single-table & whole-database schema snapshot (zero catalog column/table errors)
    let table_snap = facade
        .capture_table_schema_snapshot(meta_sess.session_id, target.clone())
        .await
        .map_err(|e| format!("capture_table_schema_snapshot: {e}"))?;
    if table_snap.columns.len() < 6 {
        return Err(format!(
            "Expected >= 6 columns in orders snapshot, got {}",
            table_snap.columns.len()
        ));
    }
    if cfg.engine_kind == EngineKind::MySql
        && parsed_ver.major == 5
        && parsed_ver.minor == 7
        && !table_snap
            .uncovered_items
            .iter()
            .any(|u| u.category == "check_constraint_catalog_unavailable")
    {
        return Err(
            "MySQL 5.7 single-table snapshot must record check_constraint_catalog_unavailable"
                .to_owned(),
        );
    }

    let db_scope = match cfg.engine_kind {
        EngineKind::MySql | EngineKind::MariaDb => SnapshotScopeKind::WholeDatabase,
        _ => SnapshotScopeKind::SingleSchema {
            schema_name: cfg
                .schema
                .clone()
                .unwrap_or_else(|| "tableray_me1".to_owned()),
        },
    };
    let db_snap = facade
        .capture_database_schema_snapshot_for_profile_with_persistence(
            &saved.connection_id.0,
            &cfg.database,
            cfg.schema.as_deref(),
            db_scope,
            EphemeralCredential::new(cfg.password.clone()),
            None,
            false,
        )
        .await
        .map_err(|e| format!("capture_database_schema_snapshot: {e}"))?;
    if !db_snap
        .tables
        .iter()
        .any(|t| t.identity.object_name == "orders")
    {
        return Err("capture_database_schema_snapshot missing 'orders'".to_owned());
    }
    if cfg.engine_kind == EngineKind::MySql
        && parsed_ver.major == 5
        && parsed_ver.minor == 7
        && !db_snap
            .uncovered_items
            .iter()
            .any(|u| u.category == "check_constraint_catalog_unavailable")
    {
        return Err(
            "MySQL 5.7 whole-db snapshot must record check_constraint_catalog_unavailable"
                .to_owned(),
        );
    }

    // 4b. PG 18+ virtual generated column (`attgenerated = 'v'`) verification
    if cfg.engine_kind == EngineKind::Postgres && parsed_ver.major >= 18 {
        verify_pg18_virtual_generated_column(&facade, meta_sess.session_id, &target).await?;
    }

    // 5. Control-plane query cancel (`KILL QUERY` / `pg_cancel_backend`, proving MariaDB server_id routing)
    let cancel_sess = facade
        .open_session(make_req(SafetyProfile::Standard, SessionPurpose::Query))
        .await
        .map_err(|e| format!("open cancel query session: {e}"))?;
    let sleep_sql = match cfg.engine_kind {
        EngineKind::MySql | EngineKind::MariaDb => "SELECT SLEEP(5)",
        _ => "SELECT pg_sleep(5)",
    };
    let run = facade
        .start_query(cancel_sess.session_id, sleep_sql.to_owned(), Some(10))
        .map_err(|e| format!("start sleep query: {e}"))?;
    tokio::time::sleep(Duration::from_millis(250)).await;
    let cancel_receipt = facade
        .cancel_run(run.run_id)
        .await
        .map_err(|e| format!("cancel_run failed: {e}"))?;
    if !matches!(
        cancel_receipt.outcome,
        CancelDispatchOutcome::Dispatched | CancelDispatchOutcome::AlreadyFinished
    ) {
        return Err(format!(
            "Unexpected cancel outcome: {:?}",
            cancel_receipt.outcome
        ));
    }
    let _ = facade.close_result(run.run_id);
    let _ = facade.close_session(cancel_sess.session_id).await;

    // 6. Tier-specific capability, row-edit, DDL & compare assertions
    verify_tier_specific_rules(
        &facade,
        &cfg,
        &saved.connection_id.0,
        saved.config_revision,
        meta_sess.session_id,
        &caps,
        &target,
        &table_snap,
        &db_snap,
    )
    .await?;

    let _ = facade.close_session(meta_sess.session_id).await;
    if facade.active_session_count() != 0 {
        return Err(format!(
            "Leaked {} active sessions after ME1 matrix run",
            facade.active_session_count()
        ));
    }

    println!(
        "[ME1-Matrix] PASS: engine={} flavor={} version={} tier={:?} (degraded_reasons={})",
        cfg.engine_kind.as_slug(),
        caps.server_flavor.code(),
        caps.server_version,
        caps.support_tier,
        caps.degraded_reasons.len()
    );
    Ok(())
}

async fn verify_pg18_virtual_generated_column(
    facade: &CoreEngineFacade,
    session_id: u64,
    orders_target: &ObjectIdentity,
) -> Result<(), String> {
    let schema = orders_target.schema.as_deref().unwrap_or("tableray_me1");
    let create_sql = format!(
        "DROP TABLE IF EXISTS \"{schema}\".\"me1_pg18_virtual\"; \
         CREATE TABLE \"{schema}\".\"me1_pg18_virtual\" ( \
             id BIGINT PRIMARY KEY, \
             price INT NOT NULL, \
             doubled INT GENERATED ALWAYS AS (price * 2) VIRTUAL \
         );"
    );
    let report = facade
        .execute_sql_multi(
            session_id,
            EngineKind::Postgres,
            &create_sql,
            ExecScope::AllStatements,
            None,
        )
        .await
        .map_err(|e| format!("PG18 create virtual table: {e}"))?;
    if let Some(err) = report.error {
        return Err(format!("PG18 create virtual table SQL error: {err}"));
    }

    let v_target = ObjectIdentity {
        object_name: "me1_pg18_virtual".to_owned(),
        ..orders_target.clone()
    };
    let edit_cap = facade
        .describe_table_edit_capability(session_id, v_target.clone())
        .await
        .map_err(|e| format!("PG18 edit cap: {e}"))?;
    let doubled_col = edit_cap
        .columns
        .iter()
        .find(|c| c.meta.name == "doubled")
        .ok_or_else(|| "PG18 virtual column 'doubled' missing in edit cap".to_owned())?;
    if !doubled_col.is_generated
        || !matches!(doubled_col.edit_mode, ColumnEditMode::ReadOnly { .. })
    {
        return Err(format!(
            "PG18 virtual generated column must be is_generated=true & ReadOnly, got {:?}",
            doubled_col.edit_mode
        ));
    }
    let snap = facade
        .capture_table_schema_snapshot(session_id, v_target)
        .await
        .map_err(|e| format!("PG18 snap: {e}"))?;
    if !snap
        .uncovered_items
        .iter()
        .any(|u| u.category == "virtual_generated_column" && u.name == "doubled")
    {
        return Err("PG18 snapshot must record virtual_generated_column for 'doubled'".to_owned());
    }

    let drop_sql = format!("DROP TABLE IF EXISTS \"{schema}\".\"me1_pg18_virtual\";");
    let _ = facade
        .execute_sql_multi(
            session_id,
            EngineKind::Postgres,
            &drop_sql,
            ExecScope::AllStatements,
            None,
        )
        .await;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn verify_tier_specific_rules(
    facade: &CoreEngineFacade,
    cfg: &Me1TargetConfig,
    _conn_id: &str,
    config_revision: u64,
    session_id: u64,
    caps: &tableray_domain::CapabilityMatrix,
    target: &ObjectIdentity,
    table_snap: &tableray_domain::TableSchemaSnapshot,
    db_snap: &tableray_domain::DatabaseSchemaSnapshot,
) -> Result<(), String> {
    let pk_val = match cfg.engine_kind {
        EngineKind::MySql | EngineKind::MariaDb => TypedValue::UInt64(1001),
        _ => TypedValue::Int64(1001),
    };
    let row_edit_cap = facade
        .describe_table_edit_capability(session_id, target.clone())
        .await
        .map_err(|e| format!("describe_table_edit_capability: {e}"))?;

    let sample_ddl_draft = TableSchemaDraft {
        target: target.clone(),
        engine_kind: cfg.engine_kind,
        base_snapshot_revision: table_snap.snapshot_revision,
        base_schema_digest: table_snap.schema_digest.clone(),
        alter_table: None,
        add_columns: vec![DraftAddColumn {
            name: "me1_probe_col".to_owned(),
            data_type: "varchar(64)".to_owned(),
            nullable: true,
            default_value: ColumnDefaultKind::Null,
            auto_increment_or_identity: false,
            charset: None,
            collation: None,
            comment: None,
            position: ColumnPosition::End,
        }],
        alter_columns: Vec::new(),
        drop_columns: Vec::new(),
        add_indexes: Vec::new(),
        drop_indexes: Vec::new(),
    };

    let approval = WriteApproval {
        expected_config_revision: config_revision,
        protected_confirmation_text: None,
        acknowledged_db_verifications: Vec::new(),
        risk_confirmed: true,
    };

    match cfg.expected_tier {
        SupportTier::Tier1Verified => {
            if caps.row_edit != CapabilityLevel::Verifiable
                || caps.single_table_ddl != CapabilityLevel::Executable
                || caps.cross_env_compare != CapabilityLevel::PlanOnly
                || caps.import_data != CapabilityLevel::Executable
            {
                return Err(format!("Unexpected Tier 1 capability levels: {caps:?}"));
            }
            // ADR-0001 row edit update round-trip
            verify_row_edit_roundtrip(
                facade,
                session_id,
                target,
                &row_edit_cap.schema_digest,
                pk_val,
                &approval,
                &cfg.password,
            )
            .await?;

            // Tier 1 single-table DDL apply + cleanup drop
            let plan = facade
                .prepare_single_table_ddl_plan(&sample_ddl_draft)
                .map_err(|e| format!("Tier 1 prepare_single_table_ddl_plan: {e}"))?;
            if plan.eligibility == DdlExecutionEligibility::BlockedByPolicy {
                return Err("Tier 1 DDL plan must not be BlockedByPolicy".to_owned());
            }
            let outcome = facade
                .apply_single_table_ddl_plan(
                    &plan.plan_id,
                    approval.clone(),
                    EphemeralCredential::new(cfg.password.clone()),
                )
                .await
                .map_err(|e| format!("Tier 1 apply DDL: {e}"))?;
            let refreshed = match outcome {
                tableray_domain::DdlApplyOutcome::Succeeded {
                    refreshed_snapshot, ..
                } => refreshed_snapshot,
                other => {
                    return Err(format!(
                        "Tier 1 DDL apply expected Succeeded, got {other:?}"
                    ));
                }
            };
            // Drop the probe column back
            let drop_draft = TableSchemaDraft {
                target: target.clone(),
                engine_kind: cfg.engine_kind,
                base_snapshot_revision: refreshed.snapshot_revision,
                base_schema_digest: refreshed.schema_digest,
                alter_table: None,
                add_columns: Vec::new(),
                alter_columns: Vec::new(),
                drop_columns: vec!["me1_probe_col".to_owned()],
                add_indexes: Vec::new(),
                drop_indexes: Vec::new(),
            };
            let drop_plan = facade
                .prepare_single_table_ddl_plan(&drop_draft)
                .map_err(|e| format!("Tier 1 prepare drop probe col: {e}"))?;
            let _ = facade
                .apply_single_table_ddl_plan(
                    &drop_plan.plan_id,
                    approval,
                    EphemeralCredential::new(cfg.password.clone()),
                )
                .await
                .map_err(|e| format!("Tier 1 apply drop probe col: {e}"))?;

            // Tier 1 self-compare succeeds cleanly
            let diff = facade
                .diff_schema_snapshots(
                    db_snap,
                    db_snap,
                    &SchemaCompareOptions {
                        filter_metadata_only: false,
                    },
                )
                .map_err(|e| format!("Tier 1 self-diff: {e}"))?;
            if !diff.additions.is_empty()
                || !diff.modifications.is_empty()
                || !diff.deletions.is_empty()
            {
                return Err("Tier 1 self-diff expected 0 changes".to_owned());
            }
        }
        SupportTier::Tier2CompatibleDegraded => {
            if caps.row_edit != CapabilityLevel::Executable
                || caps.single_table_ddl != CapabilityLevel::PlanOnly
                || caps.cross_env_compare != CapabilityLevel::PlanOnly
            {
                return Err(format!("Unexpected Tier 2 capability levels: {caps:?}"));
            }
            // ADR-0001 row edit works on Tier 2
            verify_row_edit_roundtrip(
                facade,
                session_id,
                target,
                &row_edit_cap.schema_digest,
                pk_val,
                &approval,
                &cfg.password,
            )
            .await?;

            // Single-table DDL is capped to PlanOnly: preview/prepare marks BlockedByPolicy & apply hard-rejects
            let plan = facade
                .prepare_single_table_ddl_plan(&sample_ddl_draft)
                .map_err(|e| format!("Tier 2 prepare_single_table_ddl_plan: {e}"))?;
            if plan.eligibility != DdlExecutionEligibility::BlockedByPolicy {
                return Err(format!(
                    "Tier 2 DDL plan must be BlockedByPolicy, got {:?}",
                    plan.eligibility
                ));
            }
            let apply_err = facade
                .apply_single_table_ddl_plan(
                    &plan.plan_id,
                    approval,
                    EphemeralCredential::new(cfg.password.clone()),
                )
                .await
                .expect_err("Tier 2 apply_single_table_ddl_plan must be hard-rejected");
            if apply_err.category != ErrorCategory::Permission {
                return Err(format!(
                    "Tier 2 DDL apply expected ErrorCategory::Permission, got {:?}",
                    apply_err.category
                ));
            }

            // Same-major.minor Tier 2 self-compare works with compatibility warnings
            let diff = facade
                .diff_schema_snapshots(
                    db_snap,
                    db_snap,
                    &SchemaCompareOptions {
                        filter_metadata_only: false,
                    },
                )
                .map_err(|e| format!("Tier 2 self-diff: {e}"))?;
            if diff.compatibility_warnings.is_empty() {
                return Err(
                    "Tier 2 self-diff must carry non-baseline compatibility_warnings".to_owned(),
                );
            }
        }
        SupportTier::Tier3ReadOnlyFallback => {
            if caps.row_edit != CapabilityLevel::ReadOnly
                || !matches!(caps.single_table_ddl, CapabilityLevel::Unavailable { .. })
                || !matches!(caps.cross_env_compare, CapabilityLevel::Unavailable { .. })
                || !matches!(caps.import_data, CapabilityLevel::Unavailable { .. })
            {
                return Err(format!("Unexpected Tier 3 capability levels: {caps:?}"));
            }
            // Tier 3 DDL plan is BlockedByPolicy & apply hard-rejected
            let plan = facade
                .prepare_single_table_ddl_plan(&sample_ddl_draft)
                .map_err(|e| format!("Tier 3 prepare_single_table_ddl_plan: {e}"))?;
            if plan.eligibility != DdlExecutionEligibility::BlockedByPolicy {
                return Err("Tier 3 DDL plan must be BlockedByPolicy".to_owned());
            }
            let apply_err = facade
                .apply_single_table_ddl_plan(
                    &plan.plan_id,
                    approval.clone(),
                    EphemeralCredential::new(cfg.password.clone()),
                )
                .await
                .expect_err("Tier 3 DDL apply must be rejected");
            if apply_err.category != ErrorCategory::Permission {
                return Err(format!(
                    "Tier 3 DDL apply expected Permission error, got {:?}",
                    apply_err.category
                ));
            }

            // Tier 3 row edit apply must also be hard-rejected at write entry
            let sub = EditDraftSubmission {
                target: target.clone(),
                base_schema_digest: row_edit_cap.schema_digest,
                inserts: Vec::new(),
                updates: vec![RowUpdateDraft {
                    row_identity: RowIdentity {
                        target: target.clone(),
                        pk_values: vec![NamedTypedValue {
                            column_name: "id".to_owned(),
                            value: pk_val,
                        }],
                    },
                    loaded_original_cells: vec![NamedTypedValue {
                        column_name: "note".to_owned(),
                        value: TypedValue::Text("initial seed row 1".to_owned()),
                    }],
                    changed_cells: vec![NamedTypedValue {
                        column_name: "note".to_owned(),
                        value: TypedValue::Text("should fail".to_owned()),
                    }],
                }],
                deletes: Vec::new(),
            };
            if let Ok(row_plan) = facade.prepare_row_changes(session_id, sub).await {
                let row_err = facade
                    .apply_row_changes(
                        &row_plan.plan_id,
                        approval,
                        EphemeralCredential::new(cfg.password.clone()),
                    )
                    .await
                    .expect_err("Tier 3 row edit apply must be rejected");
                if row_err.category != ErrorCategory::Permission {
                    return Err(format!(
                        "Tier 3 row edit apply expected Permission error, got {:?}",
                        row_err.category
                    ));
                }
            }

            // Tier 3 cross_env_compare must be hard-rejected
            if facade
                .diff_schema_snapshots(
                    db_snap,
                    db_snap,
                    &SchemaCompareOptions {
                        filter_metadata_only: false,
                    },
                )
                .is_ok()
            {
                return Err("Tier 3 diff_schema_snapshots must be rejected".to_owned());
            }
        }
    }

    Ok(())
}

async fn verify_row_edit_roundtrip(
    facade: &CoreEngineFacade,
    session_id: u64,
    target: &ObjectIdentity,
    schema_digest: &str,
    pk_val: TypedValue,
    approval: &WriteApproval,
    password: &str,
) -> Result<(), String> {
    let sub = EditDraftSubmission {
        target: target.clone(),
        base_schema_digest: schema_digest.to_owned(),
        inserts: Vec::new(),
        updates: vec![RowUpdateDraft {
            row_identity: RowIdentity {
                target: target.clone(),
                pk_values: vec![NamedTypedValue {
                    column_name: "id".to_owned(),
                    value: pk_val.clone(),
                }],
            },
            loaded_original_cells: vec![NamedTypedValue {
                column_name: "note".to_owned(),
                value: TypedValue::Text("initial seed row 1".to_owned()),
            }],
            changed_cells: vec![NamedTypedValue {
                column_name: "note".to_owned(),
                value: TypedValue::Text("updated by me1 matrix".to_owned()),
            }],
        }],
        deletes: Vec::new(),
    };
    let plan = facade
        .prepare_row_changes(session_id, sub)
        .await
        .map_err(|e| format!("prepare_row_changes: {e}"))?;
    if plan.readable_preview_sql.is_empty() {
        return Err("RowChangePlan.readable_preview_sql must be non-empty".to_owned());
    }
    let outcome = facade
        .apply_row_changes(
            &plan.plan_id,
            approval.clone(),
            EphemeralCredential::new(password.to_owned()),
        )
        .await
        .map_err(|e| format!("apply_row_changes: {e}"))?;
    match outcome {
        RowApplyOutcome::Committed { updated: 1, .. } => {}
        other => return Err(format!("Expected Committed(updated=1), got {other:?}")),
    }

    // Revert back so repeated runs stay idempotent
    let revert = EditDraftSubmission {
        target: target.clone(),
        base_schema_digest: schema_digest.to_owned(),
        inserts: Vec::new(),
        updates: vec![RowUpdateDraft {
            row_identity: RowIdentity {
                target: target.clone(),
                pk_values: vec![NamedTypedValue {
                    column_name: "id".to_owned(),
                    value: pk_val,
                }],
            },
            loaded_original_cells: vec![NamedTypedValue {
                column_name: "note".to_owned(),
                value: TypedValue::Text("updated by me1 matrix".to_owned()),
            }],
            changed_cells: vec![NamedTypedValue {
                column_name: "note".to_owned(),
                value: TypedValue::Text("initial seed row 1".to_owned()),
            }],
        }],
        deletes: Vec::new(),
    };
    let revert_plan = facade
        .prepare_row_changes(session_id, revert)
        .await
        .map_err(|e| format!("prepare revert row change: {e}"))?;
    let _ = facade
        .apply_row_changes(
            &revert_plan.plan_id,
            approval.clone(),
            EphemeralCredential::new(password.to_owned()),
        )
        .await
        .map_err(|e| format!("apply revert row change: {e}"))?;
    Ok(())
}
