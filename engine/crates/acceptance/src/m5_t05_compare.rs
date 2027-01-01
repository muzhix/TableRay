//! M5 T05 dual-engine & offline golden schema comparison acceptance suite (`plan-m5.md §5`, `M5-11`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use tableray_domain::{
    ConnectionId, ConnectionProfile, DatabaseSchemaSnapshot, Dialect, DiffSignificance,
    EnvironmentTag, EphemeralCredential, ExecScope, MigrationAllowedAction, MigrationBundleMode,
    MigrationPlanRequest, PlanBindingMode, ProfileDraft, RenameDecision, SafetyProfile,
    SchemaCompareOptions, SchemaDiffAction, SchemaRiskLevel, SessionConnectRequest, SessionPurpose,
    SnapshotScopeKind, SshPolicy, TlsPolicy,
};
use tableray_runtime::{CoreEngineConfig, CoreEngineFacade};

pub async fn run_m5_t05_suite(
    mysql_port: u16,
    pg_port: u16,
    cert_dir: &Path,
) -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|e| format!("tempdir: {e}"))?;
    let facade = CoreEngineFacade::initialize_with_all_adapters(
        CoreEngineConfig::with_data_dir(dir.path()),
        vec![tableray_mysql::driver(), tableray_postgres::driver()],
        vec![
            tableray_mysql::normalizer(),
            tableray_postgres::normalizer(),
        ],
        vec![
            tableray_mysql::sql_emitter(),
            tableray_postgres::sql_emitter(),
        ],
        vec![
            tableray_mysql::sql_dump_emitter(),
            tableray_postgres::sql_dump_emitter(),
        ],
    )
    .map_err(|e| format!("init facade with M5 adapters: {e}"))?;

    let ca_pem = std::fs::read_to_string(cert_dir.join("ca.crt"))
        .map_err(|e| format!("read ca.crt: {e}"))?;

    // 1. Offline golden fixture parity & deterministic SHA-256 verification
    let (mysql_golden_sha, pg_golden_sha) = verify_golden_offline_fixtures(&facade)?;

    // 2. Hard cross-dialect & cross-major.minor boundary rejections
    verify_hard_boundaries(&facade)?;

    // 3. MySQL 8.4.4 real dual-environment compare -> PlanOnly export -> apply to target replica -> re-diff
    verify_mysql_t05_live(&facade, dir.path(), mysql_port, &ca_pem).await?;

    // 4. PostgreSQL 17.2 real dual-environment compare -> multi-schema -> PlanOnly export -> apply -> re-diff
    verify_postgres_t05_live(&facade, dir.path(), pg_port, &ca_pem).await?;

    if facade.active_session_count() != 0 {
        return Err(format!(
            "Expected 0 leaked sessions after M5 T05 suite, found {}",
            facade.active_session_count()
        ));
    }

    println!(
        "[M5-T05] PASS: Golden offline parity (mysql_sha256={mysql_golden_sha}, pg_sha256={pg_golden_sha}), \
         MySQL 8.4.4 & PostgreSQL 17.2 live compare + replica replay re-diff + Protected/ReadOnlyGuard non-persistence verified."
    );
    Ok(())
}

fn locate_snapshots_dir() -> Result<PathBuf, String> {
    let candidates = [
        PathBuf::from("fixtures/snapshots"),
        PathBuf::from("../fixtures/snapshots"),
        PathBuf::from("../../fixtures/snapshots"),
    ];
    for path in candidates {
        if path.join("mysql84_desired.json").is_file() {
            return Ok(path);
        }
    }
    Err("Could not locate fixtures/snapshots/ directory from current working directory".to_owned())
}

fn load_golden_snapshot(dir: &Path, filename: &str) -> Result<DatabaseSchemaSnapshot, String> {
    let raw =
        std::fs::read_to_string(dir.join(filename)).map_err(|e| format!("read {filename}: {e}"))?;
    serde_json::from_str(&raw).map_err(|e| format!("parse {filename}: {e}"))
}

fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn verify_golden_offline_fixtures(facade: &CoreEngineFacade) -> Result<(String, String), String> {
    let snap_dir = locate_snapshots_dir()?;

    // --- MySQL 8.4 golden fixtures ---
    let mysql_desired = load_golden_snapshot(&snap_dir, "mysql84_desired.json")?;
    let mysql_target = load_golden_snapshot(&snap_dir, "mysql84_target.json")?;

    let mysql_diff = facade
        .diff_schema_snapshots(
            &mysql_desired,
            &mysql_target,
            &SchemaCompareOptions {
                filter_metadata_only: false,
            },
        )
        .map_err(|e| format!("mysql golden diff: {e}"))?;

    // Verify AUTO_INCREMENT count (1001 vs 99999) and bigint(20) display width produce zero false diffs
    if mysql_diff.all_items().any(|it| it.object_name == "id") {
        return Err("MySQL golden diff falsely reported `id` column (bigint(20) display width or auto_increment)".to_owned());
    }

    // Verify remark is default-selected Low risk AddColumn
    let remark_item = mysql_diff
        .all_items()
        .find(|it| matches!(&it.action, SchemaDiffAction::AddColumn { desired_column, .. } if desired_column.name == "remark"))
        .ok_or_else(|| "MySQL golden diff missing AddColumn `remark`".to_owned())?;
    if !remark_item.default_selected || remark_item.risk_level != SchemaRiskLevel::Low {
        return Err(format!(
            "MySQL `remark` expected Low + default_selected: {remark_item:?}"
        ));
    }

    // Verify legacy_code is High risk DropColumn and NOT default-selected
    let legacy_item = mysql_diff
        .all_items()
        .find(|it| matches!(&it.action, SchemaDiffAction::DropColumn { target_column, .. } if target_column.name == "legacy_code"))
        .ok_or_else(|| "MySQL golden diff missing DropColumn `legacy_code`".to_owned())?;
    if legacy_item.default_selected || legacy_item.risk_level != SchemaRiskLevel::High {
        return Err(format!(
            "MySQL `legacy_code` expected High + unselected: {legacy_item:?}"
        ));
    }

    // Verify metadata-only comment diff
    let comment_item = mysql_diff
        .all_items()
        .find(|it| it.significance == DiffSignificance::MetadataOnly)
        .ok_or_else(|| "MySQL golden diff missing MetadataOnly table comment diff".to_owned())?;

    // Verify RenameCandidate customer_phone -> buyer_phone
    let mysql_rename = mysql_diff
        .rename_candidates
        .iter()
        .find(|c| c.old_column_name == "customer_phone" && c.new_column_name == "buyer_phone")
        .ok_or_else(|| {
            "MySQL golden diff missing RenameCandidate customer_phone -> buyer_phone".to_owned()
        })?;

    // Verify uncovered items (FK, Trigger, View)
    if mysql_diff.unsupported_or_uncovered.len() < 3 {
        return Err(format!(
            "MySQL golden diff expected >=3 uncovered items (FK/Trigger/View), got {}",
            mysql_diff.unsupported_or_uncovered.len()
        ));
    }

    // Default selection OfflineSnapshots plan
    let default_mysql_selected: Vec<String> = mysql_diff
        .all_items()
        .filter(|it| it.default_selected)
        .map(|it| it.diff_item_id.clone())
        .collect();
    let mysql_plan = facade
        .prepare_migration_plan(
            &mysql_desired,
            &mysql_target,
            &MigrationPlanRequest {
                binding_mode: PlanBindingMode::OfflineSnapshots,
                selected_item_ids: default_mysql_selected.clone(),
                rename_decisions: BTreeMap::new(),
                filter_metadata_only: false,
                pg_index_concurrently: false,
            },
        )
        .map_err(|e| format!("mysql golden plan: {e}"))?;

    if mysql_plan.allowed_action != MigrationAllowedAction::ExportOnly {
        return Err("MySQL golden plan must be strictly ExportOnly (PlanOnly)".to_owned());
    }
    if mysql_plan.persisted_to_local_store {
        return Err("OfflineSnapshots plan must NOT persist to local store".to_owned());
    }
    if !mysql_plan
        .rendered_sql_deterministic
        .contains("ADD COLUMN `remark`")
    {
        return Err(format!(
            "MySQL golden SQL missing ADD COLUMN `remark`: {}",
            mysql_plan.rendered_sql_deterministic
        ));
    }
    if mysql_plan
        .rendered_sql_deterministic
        .contains("DROP COLUMN `legacy_code`")
    {
        return Err("MySQL default golden SQL must NOT drop `legacy_code`".to_owned());
    }
    if mysql_plan.unresolved_renames.is_empty() {
        return Err("MySQL golden plan must report unresolved rename candidate".to_owned());
    }

    // Verify explicit RenameColumn adjudication suppresses redundant idx_orders_phone rebuild
    let mut rename_selected = default_mysql_selected;
    rename_selected.push(mysql_rename.candidate_id.clone());
    // Include any index diff IDs to verify suppression works even if user selected them
    for it in mysql_diff.all_items() {
        if it.object_name == "idx_orders_phone" && !rename_selected.contains(&it.diff_item_id) {
            rename_selected.push(it.diff_item_id.clone());
        }
    }
    let mut decisions = BTreeMap::new();
    decisions.insert(
        mysql_rename.candidate_id.clone(),
        RenameDecision::RenameColumn,
    );
    let mysql_rename_plan = facade
        .prepare_migration_plan(
            &mysql_desired,
            &mysql_target,
            &MigrationPlanRequest {
                binding_mode: PlanBindingMode::OfflineSnapshots,
                selected_item_ids: rename_selected,
                rename_decisions: decisions,
                filter_metadata_only: false,
                pg_index_concurrently: false,
            },
        )
        .map_err(|e| format!("mysql rename plan: {e}"))?;
    if !mysql_rename_plan
        .rendered_sql_deterministic
        .contains("RENAME COLUMN `customer_phone` TO `buyer_phone`")
    {
        return Err(format!(
            "MySQL rename plan missing RENAME COLUMN SQL: {}",
            mysql_rename_plan.rendered_sql_deterministic
        ));
    }
    if mysql_rename_plan
        .rendered_sql_deterministic
        .contains("DROP INDEX `idx_orders_phone`")
    {
        return Err("MySQL rename plan should suppress redundant idx_orders_phone drop/add after RENAME COLUMN".to_owned());
    }

    // Ensure metadata-only exclusion actually removes table comment change
    let mysql_no_meta_plan = facade
        .prepare_migration_plan(
            &mysql_desired,
            &mysql_target,
            &MigrationPlanRequest {
                binding_mode: PlanBindingMode::OfflineSnapshots,
                selected_item_ids: vec![
                    remark_item.diff_item_id.clone(),
                    comment_item.diff_item_id.clone(),
                ],
                rename_decisions: BTreeMap::new(),
                filter_metadata_only: true,
                pg_index_concurrently: false,
            },
        )
        .map_err(|e| format!("mysql filter_metadata_only plan: {e}"))?;
    if mysql_no_meta_plan
        .rendered_sql_deterministic
        .contains("Orders table v2")
    {
        return Err(
            "filter_metadata_only=true must exclude MetadataOnly comment change from SQL"
                .to_owned(),
        );
    }

    let mysql_sha = sha256_hex(&mysql_plan.rendered_sql_deterministic);

    // --- PostgreSQL 17 golden fixtures ---
    let pg_desired = load_golden_snapshot(&snap_dir, "postgres17_desired.json")?;
    let pg_target = load_golden_snapshot(&snap_dir, "postgres17_target.json")?;

    let pg_diff = facade
        .diff_schema_snapshots(
            &pg_desired,
            &pg_target,
            &SchemaCompareOptions {
                filter_metadata_only: false,
            },
        )
        .map_err(|e| format!("pg golden diff: {e}"))?;

    // Verify alias folding: bigint==int8, character varying(64)==varchar(64), timestamp with time zone==timestamptz
    for no_diff_col in ["id", "order_no", "created_at"] {
        if pg_diff.all_items().any(|it| it.object_name == no_diff_col) {
            return Err(format!(
                "PG golden diff falsely reported equivalent column `{no_diff_col}`"
            ));
        }
    }

    let default_pg_selected: Vec<String> = pg_diff
        .all_items()
        .filter(|it| it.default_selected)
        .map(|it| it.diff_item_id.clone())
        .collect();
    let pg_plan = facade
        .prepare_migration_plan(
            &pg_desired,
            &pg_target,
            &MigrationPlanRequest {
                binding_mode: PlanBindingMode::OfflineSnapshots,
                selected_item_ids: default_pg_selected.clone(),
                rename_decisions: BTreeMap::new(),
                filter_metadata_only: false,
                pg_index_concurrently: false,
            },
        )
        .map_err(|e| format!("pg golden plan: {e}"))?;

    if !pg_plan
        .rendered_sql_deterministic
        .contains("ALTER TABLE \"public\".\"orders\" ADD COLUMN \"remark\"")
    {
        return Err(format!(
            "PG golden SQL missing schema-qualified ADD COLUMN remark: {}",
            pg_plan.rendered_sql_deterministic
        ));
    }
    if !pg_plan
        .rendered_sql_deterministic
        .contains("CREATE INDEX \"idx_orders_created_at\"")
    {
        return Err("PG golden SQL missing CREATE INDEX idx_orders_created_at".to_owned());
    }
    if pg_plan
        .rendered_sql_deterministic
        .contains("DROP COLUMN \"legacy_code\"")
    {
        return Err("PG default golden SQL must NOT drop legacy_code".to_owned());
    }

    // Verify PG CONCURRENTLY mode
    let pg_concurrent_plan = facade
        .prepare_migration_plan(
            &pg_desired,
            &pg_target,
            &MigrationPlanRequest {
                binding_mode: PlanBindingMode::OfflineSnapshots,
                selected_item_ids: default_pg_selected,
                rename_decisions: BTreeMap::new(),
                filter_metadata_only: false,
                pg_index_concurrently: true,
            },
        )
        .map_err(|e| format!("pg concurrently plan: {e}"))?;
    if !pg_concurrent_plan
        .rendered_sql_deterministic
        .contains("CREATE INDEX CONCURRENTLY \"idx_orders_created_at\"")
    {
        return Err("PG CONCURRENTLY mode did not emit CREATE INDEX CONCURRENTLY".to_owned());
    }

    let pg_sha = sha256_hex(&pg_plan.rendered_sql_deterministic);

    // Determinism check: second invocation must match byte-for-byte
    let mysql_plan_2 = facade
        .prepare_migration_plan(
            &mysql_desired,
            &mysql_target,
            &MigrationPlanRequest {
                binding_mode: PlanBindingMode::OfflineSnapshots,
                selected_item_ids: mysql_diff
                    .all_items()
                    .filter(|it| it.default_selected)
                    .map(|it| it.diff_item_id.clone())
                    .collect(),
                rename_decisions: BTreeMap::new(),
                filter_metadata_only: false,
                pg_index_concurrently: false,
            },
        )
        .map_err(|e| format!("mysql golden plan 2: {e}"))?;
    if mysql_plan.rendered_sql_deterministic != mysql_plan_2.rendered_sql_deterministic {
        return Err(
            "MySQL deterministic SQL rendering is non-deterministic across runs".to_owned(),
        );
    }

    Ok((mysql_sha, pg_sha))
}

fn verify_hard_boundaries(facade: &CoreEngineFacade) -> Result<(), String> {
    let snap_dir = locate_snapshots_dir()?;
    let mysql_desired = load_golden_snapshot(&snap_dir, "mysql84_desired.json")?;
    let pg_target = load_golden_snapshot(&snap_dir, "postgres17_target.json")?;

    // 1. Cross-dialect rejection
    let cross_dialect =
        facade.diff_schema_snapshots(&mysql_desired, &pg_target, &SchemaCompareOptions::default());
    if cross_dialect.is_ok() {
        return Err("Cross-dialect diff (MySQL vs PostgreSQL) must be rejected".to_owned());
    }

    // 2. Cross-major.minor version rejection (MySQL 8.0 vs 8.4)
    let mut mysql_80 = mysql_desired.clone();
    mysql_80.endpoint.dialect_version = "8.0.36".to_owned();
    let cross_mysql_ver =
        facade.diff_schema_snapshots(&mysql_desired, &mysql_80, &SchemaCompareOptions::default());
    if cross_mysql_ver.is_ok() {
        return Err("Cross-major.minor diff (MySQL 8.4 vs 8.0) must be rejected".to_owned());
    }

    // 3. Cross-major version rejection (PG 16 vs 17)
    let mut pg_16 = pg_target.clone();
    pg_16.endpoint.dialect_version = "16.4".to_owned();
    let cross_pg_ver =
        facade.diff_schema_snapshots(&pg_target, &pg_16, &SchemaCompareOptions::default());
    if cross_pg_ver.is_ok() {
        return Err("Cross-major diff (PostgreSQL 17 vs 16) must be rejected".to_owned());
    }

    Ok(())
}

async fn verify_mysql_t05_live(
    facade: &CoreEngineFacade,
    data_dir: &Path,
    port: u16,
    ca_pem: &str,
) -> Result<(), String> {
    let suffix = ulid::Ulid::new().to_string().to_lowercase();
    let suffix = &suffix[suffix.len() - 8..];
    let dev_db = format!("t05_my_dev_{suffix}");
    let target_db = format!("t05_my_tgt_{suffix}");

    let admin_conn_id = ConnectionId(format!("conn_t05_my_admin_{suffix}"));
    let admin_session = facade
        .open_session(mysql_req(
            &admin_conn_id,
            port,
            "root",
            "tableray_m0_root_pass",
            None,
            TlsPolicy::VerifyCa {
                custom_ca_pem: Some(ca_pem.to_owned()),
            },
            SafetyProfile::Standard,
            SessionPurpose::Query,
        ))
        .await
        .map_err(|e| format!("mysql root open: {e}"))?;

    let setup_result = async {
        let setup_sql = format!(
            "CREATE DATABASE `{dev_db}` DEFAULT CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci;\n\
             CREATE DATABASE `{target_db}` DEFAULT CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci;\n\
             CREATE TABLE `{dev_db}`.`customers` (\n\
               `customer_no` VARCHAR(64) NOT NULL,\n\
               PRIMARY KEY (`customer_no`)\n\
             ) ENGINE=InnoDB;\n\
             CREATE TABLE `{dev_db}`.`orders` (\n\
               `id` BIGINT NOT NULL AUTO_INCREMENT,\n\
               `order_no` VARCHAR(64) NOT NULL,\n\
               `buyer_phone` VARCHAR(32) NULL,\n\
               `remark` VARCHAR(255) NULL COMMENT 'Customer remark',\n\
               PRIMARY KEY (`id`),\n\
               KEY `idx_orders_phone` (`buyer_phone`),\n\
               CONSTRAINT `fk_orders_customer` FOREIGN KEY (`order_no`) REFERENCES `{dev_db}`.`customers` (`customer_no`)\n\
             ) ENGINE=InnoDB AUTO_INCREMENT=1001 COMMENT='Orders table v2';\n\
             CREATE VIEW `{dev_db}`.`v_active_orders` AS SELECT `id`, `order_no` FROM `{dev_db}`.`orders`;\n\
             CREATE TABLE `{dev_db}`.`audit_logs` (\n\
               `id` BIGINT NOT NULL AUTO_INCREMENT,\n\
               `message` VARCHAR(200) NOT NULL,\n\
               PRIMARY KEY (`id`)\n\
             ) ENGINE=InnoDB;\n\
             CREATE TABLE `{target_db}`.`customers` (\n\
               `customer_no` VARCHAR(64) NOT NULL,\n\
               PRIMARY KEY (`customer_no`)\n\
             ) ENGINE=InnoDB;\n\
             CREATE TABLE `{target_db}`.`orders` (\n\
               `id` BIGINT NOT NULL AUTO_INCREMENT,\n\
               `order_no` VARCHAR(64) NOT NULL,\n\
               `customer_phone` VARCHAR(32) NULL,\n\
               `legacy_code` BIGINT NULL,\n\
               PRIMARY KEY (`id`),\n\
               KEY `idx_orders_phone` (`customer_phone`)\n\
             ) ENGINE=InnoDB AUTO_INCREMENT=88888 COMMENT='Orders table v1';"
        );
        run_sql_strict(facade, admin_session.session_id, Dialect::MySql84, &setup_sql).await?;

        // Test Protected / ReadOnlyGuard non-persistence boundary FIRST (before any Standard save)
        let db_path = data_dir.join("tableray.db");
        let dev_protected = register_profile(
            facade,
            &format!("t05_my_dev_prot_{suffix}"),
            Dialect::MySql84,
            port,
            "root",
            &dev_db,
            EnvironmentTag::dev(),
            SafetyProfile::Standard,
            ca_pem,
        )?;
        let tgt_protected = register_profile(
            facade,
            &format!("t05_my_tgt_prot_{suffix}"),
            Dialect::MySql84,
            port,
            "root",
            &target_db,
            EnvironmentTag::prod(),
            SafetyProfile::Protected,
            ca_pem,
        )?;
        let snap_dev_prot = facade
            .capture_database_schema_snapshot_direct(
                &dev_protected,
                &dev_db,
                None,
                SnapshotScopeKind::WholeDatabase,
                EphemeralCredential::new("tableray_m0_root_pass"),
                None,
                true,
            )
            .await
            .map_err(|e| format!("capture mysql dev_prot: {e}"))?;
        let snap_tgt_prot = facade
            .capture_database_schema_snapshot_direct(
                &tgt_protected,
                &target_db,
                None,
                SnapshotScopeKind::WholeDatabase,
                EphemeralCredential::new("tableray_m0_root_pass"),
                None,
                true,
            )
            .await
            .map_err(|e| format!("capture mysql tgt_prot: {e}"))?;

        let prot_diff = facade
            .diff_schema_snapshots(&snap_dev_prot, &snap_tgt_prot, &SchemaCompareOptions::default())
            .map_err(|e| format!("mysql prot diff: {e}"))?;
        let prot_plan = facade
            .prepare_migration_plan(
                &snap_dev_prot,
                &snap_tgt_prot,
                &MigrationPlanRequest {
                    binding_mode: PlanBindingMode::OnlineProfiles,
                    selected_item_ids: prot_diff
                        .all_items()
                        .filter(|i| i.default_selected)
                        .map(|i| i.diff_item_id.clone())
                        .collect(),
                    rename_decisions: BTreeMap::new(),
                    filter_metadata_only: false,
                    pg_index_concurrently: false,
                },
            )
            .map_err(|e| format!("mysql prot plan: {e}"))?;
        if prot_plan.persisted_to_local_store {
            return Err("MySQL plan targeting Protected profile must NOT persist to local SQLite".to_owned());
        }
        let tgt_snap_rows = count_sqlite_rows_for_snapshot(&db_path, &snap_tgt_prot.snapshot_id)?;
        let prot_plan_rows = count_sqlite_rows_for_plan(&db_path, &prot_plan.plan_id)?;
        if tgt_snap_rows != 0 || prot_plan_rows != 0 {
            return Err(format!(
                "Protected non-persistence violated: target_snap_rows={tgt_snap_rows}, plan_rows={prot_plan_rows}"
            ));
        }

        // Standard <-> Standard full T05 end-to-end flow
        let dev_std = register_profile(
            facade,
            &format!("t05_my_dev_std_{suffix}"),
            Dialect::MySql84,
            port,
            "root",
            &dev_db,
            EnvironmentTag::dev(),
            SafetyProfile::Standard,
            ca_pem,
        )?;
        let tgt_std = register_profile(
            facade,
            &format!("t05_my_tgt_std_{suffix}"),
            Dialect::MySql84,
            port,
            "root",
            &target_db,
            EnvironmentTag::test(),
            SafetyProfile::Standard,
            ca_pem,
        )?;

        let snap_dev = facade
            .capture_database_schema_snapshot_direct(
                &dev_std,
                &dev_db,
                None,
                SnapshotScopeKind::WholeDatabase,
                EphemeralCredential::new("tableray_m0_root_pass"),
                None,
                true,
            )
            .await
            .map_err(|e| format!("capture mysql dev: {e}"))?;
        let snap_tgt = facade
            .capture_database_schema_snapshot_direct(
                &tgt_std,
                &target_db,
                None,
                SnapshotScopeKind::WholeDatabase,
                EphemeralCredential::new("tableray_m0_root_pass"),
                None,
                true,
            )
            .await
            .map_err(|e| format!("capture mysql tgt: {e}"))?;

        let diff = facade
            .diff_schema_snapshots(&snap_dev, &snap_tgt, &SchemaCompareOptions::default())
            .map_err(|e| format!("mysql live diff: {e}"))?;

        // Check AUTO_INCREMENT ignored, remark default selected, legacy_code unselected, rename candidate detected
        if diff.all_items().any(|i| i.object_name == "id") {
            return Err("MySQL live diff falsely reported AUTO_INCREMENT `id`".to_owned());
        }
        let has_remark = diff.all_items().any(|i| {
            matches!(&i.action, SchemaDiffAction::AddColumn { desired_column, .. } if desired_column.name == "remark")
                && i.default_selected
        });
        let has_legacy_unselected = diff.all_items().any(|i| {
            matches!(&i.action, SchemaDiffAction::DropColumn { target_column, .. } if target_column.name == "legacy_code")
                && !i.default_selected
        });
        if !has_remark || !has_legacy_unselected {
            return Err(format!(
                "MySQL live diff missing remark/legacy_code expectations: items={:?}",
                diff.all_items().map(|i| &i.summary).collect::<Vec<_>>()
            ));
        }

        let selected_ids: Vec<String> = diff
            .all_items()
            .filter(|i| i.default_selected)
            .map(|i| i.diff_item_id.clone())
            .collect();
        let plan = facade
            .prepare_migration_plan(
                &snap_dev,
                &snap_tgt,
                &MigrationPlanRequest {
                    binding_mode: PlanBindingMode::OnlineProfiles,
                    selected_item_ids: selected_ids,
                    rename_decisions: BTreeMap::new(),
                    filter_metadata_only: false,
                    pg_index_concurrently: false,
                },
            )
            .map_err(|e| format!("mysql live plan: {e}"))?;

        if plan.allowed_action != MigrationAllowedAction::ExportOnly || !plan.persisted_to_local_store {
            return Err("MySQL Standard<->Standard plan expected ExportOnly + persisted_to_local_store=true".to_owned());
        }

        // Export atomic single SQL & directory bundle
        let export_dir = tempfile::tempdir().map_err(|e| format!("export tempdir: {e}"))?;
        let single_sql_path = export_dir.path().join("mysql_migration.sql");
        let single_receipt = facade
            .export_migration_bundle(&plan, &single_sql_path, MigrationBundleMode::SingleSqlFile)
            .map_err(|e| format!("mysql export single sql: {e}"))?;
        if single_receipt.total_bytes == 0 || !single_sql_path.is_file() {
            return Err("MySQL single SQL export missing output file".to_owned());
        }

        let bundle_dir = export_dir.path().join("mysql_bundle");
        let bundle_receipt = facade
            .export_migration_bundle(&plan, &bundle_dir, MigrationBundleMode::DirectoryBundle)
            .map_err(|e| format!("mysql export bundle: {e}"))?;
        for req_file in ["migration.sql", "prechecks.sql", "report.md"] {
            if !bundle_dir.join(req_file).is_file() {
                return Err(format!("MySQL bundle missing {req_file}"));
            }
        }
        if bundle_receipt.written_files.len() != 3 {
            return Err(format!(
                "MySQL bundle expected 3 files, got {:?}",
                bundle_receipt.written_files
            ));
        }

        // Replay exported migration.sql on the target database replica, then re-capture & re-diff!
        let target_exec_conn = ConnectionId(format!("conn_t05_my_exec_{suffix}"));
        let target_session = facade
            .open_session(mysql_req(
                &target_exec_conn,
                port,
                "root",
                "tableray_m0_root_pass",
                Some(&target_db),
                TlsPolicy::VerifyCa {
                    custom_ca_pem: Some(ca_pem.to_owned()),
                },
                SafetyProfile::Standard,
                SessionPurpose::Query,
            ))
            .await
            .map_err(|e| format!("mysql target exec session: {e}"))?;
        let exported_sql = std::fs::read_to_string(&single_sql_path)
            .map_err(|e| format!("read exported mysql sql: {e}"))?;
        let exec_res = run_sql_strict(
            facade,
            target_session.session_id,
            Dialect::MySql84,
            &exported_sql,
        )
        .await;
        let _ = facade.close_session(target_session.session_id).await;
        exec_res?;

        // Re-capture target after applying migration & re-diff
        let snap_tgt_after = facade
            .capture_database_schema_snapshot_direct(
                &tgt_std,
                &target_db,
                None,
                SnapshotScopeKind::WholeDatabase,
                EphemeralCredential::new("tableray_m0_root_pass"),
                None,
                false,
            )
            .await
            .map_err(|e| format!("recapture mysql tgt: {e}"))?;
        let diff_after = facade
            .diff_schema_snapshots(&snap_dev, &snap_tgt_after, &SchemaCompareOptions::default())
            .map_err(|e| format!("mysql re-diff: {e}"))?;

        if diff_after.all_items().any(|i| {
            matches!(&i.action, SchemaDiffAction::AddColumn { desired_column, .. } if desired_column.name == "remark")
        }) {
            return Err("MySQL re-diff still shows `remark` after applying exported migration.sql!".to_owned());
        }
        if !diff_after.all_items().any(|i| {
            matches!(&i.action, SchemaDiffAction::DropColumn { target_column, .. } if target_column.name == "legacy_code")
        }) {
            return Err("MySQL re-diff lost unselected `legacy_code` column!".to_owned());
        }
        if diff_after.unsupported_or_uncovered.is_empty() {
            return Err("MySQL re-diff lost uncovered items (FK / View)!".to_owned());
        }

        // SingleTable missing on target -> clean CreateTable (no false error)
        let snap_single_dev = facade
            .capture_database_schema_snapshot_direct(
                &dev_std,
                &dev_db,
                None,
                SnapshotScopeKind::SingleTable {
                    schema_name: None,
                    table_name: "audit_logs".to_owned(),
                },
                EphemeralCredential::new("tableray_m0_root_pass"),
                None,
                false,
            )
            .await
            .map_err(|e| format!("mysql single table dev: {e}"))?;
        // Use a non-existent table name on target after dropping audit_logs from target (since migration created it)
        run_sql_strict(
            facade,
            admin_session.session_id,
            Dialect::MySql84,
            &format!("DROP TABLE IF EXISTS `{target_db}`.`audit_logs`;"),
        )
        .await?;
        let snap_single_tgt = facade
            .capture_database_schema_snapshot_direct(
                &tgt_std,
                &target_db,
                None,
                SnapshotScopeKind::SingleTable {
                    schema_name: None,
                    table_name: "audit_logs".to_owned(),
                },
                EphemeralCredential::new("tableray_m0_root_pass"),
                None,
                false,
            )
            .await
            .map_err(|e| format!("mysql single table tgt: {e}"))?;
        if !snap_single_tgt.tables.is_empty() {
            return Err("MySQL SingleTable missing table should yield empty tables vec".to_owned());
        }
        let single_diff = facade
            .diff_schema_snapshots(
                &snap_single_dev,
                &snap_single_tgt,
                &SchemaCompareOptions::default(),
            )
            .map_err(|e| format!("mysql single table diff: {e}"))?;
        if !single_diff
            .all_items()
            .any(|i| matches!(i.action, SchemaDiffAction::CreateTable { .. }))
        {
            return Err("MySQL missing SingleTable should produce CreateTable diff item".to_owned());
        }

        Ok::<(), String>(())
    }
    .await;

    // Always drop temporary databases
    let cleanup_sql =
        format!("DROP DATABASE IF EXISTS `{dev_db}`;\nDROP DATABASE IF EXISTS `{target_db}`;");
    let _ = run_sql_strict(
        facade,
        admin_session.session_id,
        Dialect::MySql84,
        &cleanup_sql,
    )
    .await;
    let _ = facade.close_session(admin_session.session_id).await;

    setup_result
}

async fn verify_postgres_t05_live(
    facade: &CoreEngineFacade,
    data_dir: &Path,
    port: u16,
    ca_pem: &str,
) -> Result<(), String> {
    let suffix = ulid::Ulid::new().to_string().to_lowercase();
    let suffix = &suffix[suffix.len() - 8..];
    let dev_db = format!("t05_pg_dev_{suffix}");
    let target_db = format!("t05_pg_tgt_{suffix}");

    let admin_conn_id = ConnectionId(format!("conn_t05_pg_admin_{suffix}"));
    let admin_session = facade
        .open_session(pg_req(
            &admin_conn_id,
            port,
            "postgres",
            "tableray_m0_root_pass",
            Some("postgres"),
            TlsPolicy::VerifyCa {
                custom_ca_pem: Some(ca_pem.to_owned()),
            },
            SafetyProfile::Standard,
            SessionPurpose::Query,
        ))
        .await
        .map_err(|e| format!("pg admin open: {e}"))?;

    let test_result = async {
        run_sql_strict(
            facade,
            admin_session.session_id,
            Dialect::Postgres17,
            &format!("CREATE DATABASE \"{dev_db}\";"),
        )
        .await?;
        run_sql_strict(
            facade,
            admin_session.session_id,
            Dialect::Postgres17,
            &format!("CREATE DATABASE \"{target_db}\";"),
        )
        .await?;

        // Populate dev DB (public + billing schemas for multi-schema disambiguation, RLS, FK, view, sequence advance)
        let dev_setup_sess = facade
            .open_session(pg_req(
                &ConnectionId(format!("conn_t05_pg_dev_init_{suffix}")),
                port,
                "postgres",
                "tableray_m0_root_pass",
                Some(&dev_db),
                TlsPolicy::VerifyCa {
                    custom_ca_pem: Some(ca_pem.to_owned()),
                },
                SafetyProfile::Standard,
                SessionPurpose::Query,
            ))
            .await
            .map_err(|e| format!("pg dev init open: {e}"))?;
        let dev_ddl = r#"
CREATE SCHEMA billing;
CREATE TABLE public.customers (
  customer_no VARCHAR(64) PRIMARY KEY
);
CREATE TABLE public.orders (
  id BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  order_no CHARACTER VARYING(64) NOT NULL REFERENCES public.customers(customer_no),
  buyer_phone VARCHAR(32),
  created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now(),
  remark TEXT
);
COMMENT ON TABLE public.orders IS 'Orders table v2';
CREATE INDEX idx_orders_created_at ON public.orders (created_at DESC);
ALTER TABLE public.orders ENABLE ROW LEVEL SECURITY;
CREATE VIEW public.v_active_orders AS SELECT id, order_no FROM public.orders;
CREATE TABLE billing.orders (
  id BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  invoice_code VARCHAR(64) NOT NULL
);
SELECT setval(pg_get_serial_sequence('public.orders', 'id'), 500);
"#;
        let dev_init_res = run_sql_strict(facade, dev_setup_sess.session_id, Dialect::Postgres17, dev_ddl).await;
        let _ = facade.close_session(dev_setup_sess.session_id).await;
        dev_init_res?;

        // Populate target DB
        let tgt_setup_sess = facade
            .open_session(pg_req(
                &ConnectionId(format!("conn_t05_pg_tgt_init_{suffix}")),
                port,
                "postgres",
                "tableray_m0_root_pass",
                Some(&target_db),
                TlsPolicy::VerifyCa {
                    custom_ca_pem: Some(ca_pem.to_owned()),
                },
                SafetyProfile::Standard,
                SessionPurpose::Query,
            ))
            .await
            .map_err(|e| format!("pg tgt init open: {e}"))?;
        let tgt_ddl = r#"
CREATE SCHEMA billing;
CREATE TABLE public.customers (
  customer_no VARCHAR(64) PRIMARY KEY
);
CREATE TABLE public.orders (
  id INT8 GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  order_no VARCHAR(64) NOT NULL REFERENCES public.customers(customer_no),
  customer_phone VARCHAR(32),
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  legacy_code BIGINT
);
COMMENT ON TABLE public.orders IS 'Orders table v1';
CREATE TABLE billing.orders (
  id BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  invoice_code VARCHAR(64) NOT NULL
);
SELECT setval(pg_get_serial_sequence('public.orders', 'id'), 99999);
"#;
        let tgt_init_res = run_sql_strict(facade, tgt_setup_sess.session_id, Dialect::Postgres17, tgt_ddl).await;
        let _ = facade.close_session(tgt_setup_sess.session_id).await;
        tgt_init_res?;

        // ReadOnlyGuard non-persistence check
        let db_path = data_dir.join("tableray.db");
        let dev_ro = register_profile(
            facade,
            &format!("t05_pg_dev_ro_{suffix}"),
            Dialect::Postgres17,
            port,
            "postgres",
            &dev_db,
            EnvironmentTag::dev(),
            SafetyProfile::ReadOnlyGuard,
            ca_pem,
        )?;
        let tgt_std = register_profile(
            facade,
            &format!("t05_pg_tgt_std_{suffix}"),
            Dialect::Postgres17,
            port,
            "postgres",
            &target_db,
            EnvironmentTag::test(),
            SafetyProfile::Standard,
            ca_pem,
        )?;
        let snap_dev_ro = facade
            .capture_database_schema_snapshot_direct(
                &dev_ro,
                &dev_db,
                None,
                SnapshotScopeKind::WholeDatabase,
                EphemeralCredential::new("tableray_m0_root_pass"),
                None,
                true,
            )
            .await
            .map_err(|e| format!("capture pg dev_ro: {e}"))?;
        let snap_tgt = facade
            .capture_database_schema_snapshot_direct(
                &tgt_std,
                &target_db,
                None,
                SnapshotScopeKind::WholeDatabase,
                EphemeralCredential::new("tableray_m0_root_pass"),
                None,
                true,
            )
            .await
            .map_err(|e| format!("capture pg tgt: {e}"))?;

        let ro_diff = facade
            .diff_schema_snapshots(&snap_dev_ro, &snap_tgt, &SchemaCompareOptions::default())
            .map_err(|e| format!("pg ro diff: {e}"))?;
        let ro_plan = facade
            .prepare_migration_plan(
                &snap_dev_ro,
                &snap_tgt,
                &MigrationPlanRequest {
                    binding_mode: PlanBindingMode::OnlineProfiles,
                    selected_item_ids: ro_diff
                        .all_items()
                        .filter(|i| i.default_selected)
                        .map(|i| i.diff_item_id.clone())
                        .collect(),
                    rename_decisions: BTreeMap::new(),
                    filter_metadata_only: false,
                    pg_index_concurrently: true,
                },
            )
            .map_err(|e| format!("pg ro plan: {e}"))?;
        if ro_plan.persisted_to_local_store {
            return Err("PG plan with ReadOnlyGuard endpoint must NOT persist to local SQLite".to_owned());
        }
        if count_sqlite_rows_for_snapshot(&db_path, &snap_dev_ro.snapshot_id)? != 0
            || count_sqlite_rows_for_plan(&db_path, &ro_plan.plan_id)? != 0
        {
            return Err("PG ReadOnlyGuard non-persistence boundary violated in SQLite!".to_owned());
        }

        // Verify multi-schema disambiguation: billing.orders is identical -> 0 diffs on billing.orders
        if ro_diff.all_items().any(|i| i.table_key.contains("billing.orders")) {
            return Err("PG multi-schema diff falsely reported identical billing.orders!".to_owned());
        }
        // Verify sequence last_value (500 vs 99999) and type aliases produced 0 diffs on id/order_no/created_at
        for col in ["id", "order_no", "created_at"] {
            if ro_diff
                .all_items()
                .any(|i| i.table_key == "public.orders" && i.object_name == col)
            {
                return Err(format!(
                    "PG live diff falsely reported normalized column `public.orders.{col}`"
                ));
            }
        }
        // Verify uncovered items include RLS / FK / View
        if ro_diff.unsupported_or_uncovered.is_empty() {
            return Err("PG live diff expected uncovered items (RLS/FK/View)".to_owned());
        }

        // Replay exported PG migration SQL (with CONCURRENTLY) on target DB replica in AutoCommit mode
        let target_exec_sess = facade
            .open_session(pg_req(
                &ConnectionId(format!("conn_t05_pg_exec_{suffix}")),
                port,
                "postgres",
                "tableray_m0_root_pass",
                Some(&target_db),
                TlsPolicy::VerifyCa {
                    custom_ca_pem: Some(ca_pem.to_owned()),
                },
                SafetyProfile::Standard,
                SessionPurpose::Query,
            ))
            .await
            .map_err(|e| format!("pg target exec open: {e}"))?;
        let exec_res = run_sql_strict(
            facade,
            target_exec_sess.session_id,
            Dialect::Postgres17,
            &ro_plan.rendered_sql_deterministic,
        )
        .await;
        let _ = facade.close_session(target_exec_sess.session_id).await;
        exec_res?;

        // Re-capture target and re-diff
        let snap_tgt_after = facade
            .capture_database_schema_snapshot_direct(
                &tgt_std,
                &target_db,
                None,
                SnapshotScopeKind::WholeDatabase,
                EphemeralCredential::new("tableray_m0_root_pass"),
                None,
                false,
            )
            .await
            .map_err(|e| format!("pg recapture tgt: {e}"))?;
        let diff_after = facade
            .diff_schema_snapshots(&snap_dev_ro, &snap_tgt_after, &SchemaCompareOptions::default())
            .map_err(|e| format!("pg re-diff: {e}"))?;

        if diff_after.all_items().any(|i| {
            matches!(&i.action, SchemaDiffAction::AddColumn { desired_column, .. } if desired_column.name == "remark")
                || matches!(&i.action, SchemaDiffAction::AddIndex { desired_index, .. } if desired_index.name == "idx_orders_created_at")
        }) {
            return Err("PG re-diff still shows `remark` or `idx_orders_created_at` after replay!".to_owned());
        }
        if !diff_after.all_items().any(|i| {
            matches!(&i.action, SchemaDiffAction::DropColumn { target_column, .. } if target_column.name == "legacy_code")
        }) {
            return Err("PG re-diff lost unselected `legacy_code` column!".to_owned());
        }

        Ok::<(), String>(())
    }
    .await;

    // Terminate any lingering backends and drop temporary PG databases
    let cleanup = format!(
        "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname IN ('{dev_db}', '{target_db}') AND pid <> pg_backend_pid();\n\
         DROP DATABASE IF EXISTS \"{dev_db}\";\n\
         DROP DATABASE IF EXISTS \"{target_db}\";"
    );
    let _ = run_sql_strict(
        facade,
        admin_session.session_id,
        Dialect::Postgres17,
        &cleanup,
    )
    .await;
    let _ = facade.close_session(admin_session.session_id).await;

    test_result
}

#[allow(clippy::too_many_arguments)]
fn register_profile(
    facade: &CoreEngineFacade,
    name: &str,
    dialect: Dialect,
    port: u16,
    username: &str,
    database: &str,
    env_tag: EnvironmentTag,
    safety: SafetyProfile,
    ca_pem: &str,
) -> Result<ConnectionProfile, String> {
    facade
        .save_profile(ProfileDraft {
            connection_id: None,
            name: name.to_owned(),
            group_name: "T05 Acceptance".to_owned(),
            environment_tag: env_tag,
            safety_profile: safety,
            dialect,
            host: "127.0.0.1".to_owned(),
            port,
            username: username.to_owned(),
            default_database: Some(database.to_owned()),
            timezone_policy: None,
            tls_policy: TlsPolicy::VerifyCa {
                custom_ca_pem: Some(ca_pem.to_owned()),
            },
            ssh_policy: SshPolicy::None,
            credential_ref: None,
        })
        .map(|saved| saved.profile)
        .map_err(|e| format!("save_profile {name}: {e}"))
}

async fn run_sql_strict(
    facade: &CoreEngineFacade,
    session_id: u64,
    dialect: Dialect,
    sql: &str,
) -> Result<(), String> {
    let outcome = facade
        .execute_sql_multi(session_id, dialect, sql, ExecScope::AllStatements, None)
        .await
        .map_err(|e| format!("execute_sql_multi transport error: {e}"))?;
    if let Some(err) = outcome.error {
        return Err(format!("SQL execution error: {err} (sql={sql})"));
    }
    Ok(())
}

fn count_sqlite_rows_for_snapshot(db_path: &Path, snapshot_id: &str) -> Result<i64, String> {
    let conn = rusqlite::Connection::open(db_path).map_err(|e| format!("open sqlite: {e}"))?;
    conn.query_row(
        "SELECT COUNT(*) FROM schema_snapshots WHERE snapshot_id = ?1",
        [snapshot_id],
        |r| r.get(0),
    )
    .map_err(|e| format!("query schema_snapshots: {e}"))
}

fn count_sqlite_rows_for_plan(db_path: &Path, plan_id: &str) -> Result<i64, String> {
    let conn = rusqlite::Connection::open(db_path).map_err(|e| format!("open sqlite: {e}"))?;
    conn.query_row(
        "SELECT COUNT(*) FROM change_plans WHERE plan_id = ?1",
        [plan_id],
        |r| r.get(0),
    )
    .map_err(|e| format!("query change_plans: {e}"))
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
        dialect: Dialect::MySql84,
        host: "127.0.0.1".to_owned(),
        port,
        username: user.to_owned(),
        database: db.map(ToOwned::to_owned),
        schema: None,
        timezone_policy: None,
        tls_policy: tls,
        ssh_policy: SshPolicy::None,
        safety_profile: safety,
        purpose,
        credential: EphemeralCredential::new(pass),
        ssh_credential: None,
    }
}

#[allow(clippy::too_many_arguments)]
fn pg_req(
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
        dialect: Dialect::Postgres17,
        host: "127.0.0.1".to_owned(),
        port,
        username: user.to_owned(),
        database: db.map(ToOwned::to_owned),
        schema: None,
        timezone_policy: None,
        tls_policy: tls,
        ssh_policy: SshPolicy::None,
        safety_profile: safety,
        purpose,
        credential: EphemeralCredential::new(pass),
        ssh_credential: None,
    }
}
