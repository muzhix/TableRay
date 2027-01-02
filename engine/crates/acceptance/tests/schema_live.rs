use std::time::{SystemTime, UNIX_EPOCH};

use tableray_domain::{
    ColumnDefaultKind, ColumnPosition, ConnectionId, CreateTableDraft, DdlApplyOutcome,
    DdlExecutionEligibility, DraftAddColumn, DraftAddIndex, DraftAlterColumn, DraftAlterTable,
    DraftCreateColumn, DraftIndexKeyPart, EngineKind, EnvironmentTag, EphemeralCredential,
    ErrorCategory, ExecScope, IndexKind, IndexSortDirection, ObjectIdentity, ObjectType,
    ProfileDraft, SafetyProfile, SessionPurpose, SshPolicy, TableSchemaDraft, TlsPolicy,
    WriteApproval,
};
use tableray_runtime::{CoreEngineConfig, CoreEngineFacade};

fn run_tag() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(1)
}

#[tokio::test]
#[ignore = "requires local Docker mysql:8.4.4 (13306) and postgres:17.2 (15432)"]
async fn live_dual_engine_schema_snapshot_and_whitelist_ddl() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let engine = CoreEngineFacade::initialize_with_drivers(
        CoreEngineConfig::with_data_dir(tmp.path().to_string_lossy().to_string()),
        vec![tableray_mysql::driver(), tableray_postgres::driver()],
    )
    .expect("engine init");

    let tag = run_tag();

    // --- 1. MySQL 8.4.4 ---
    let mysql_saved = engine
        .save_profile(ProfileDraft {
            connection_id: None,
            name: "mysql-schema-test".to_owned(),
            group_name: "test".to_owned(),
            environment_tag: EnvironmentTag::dev(),
            safety_profile: SafetyProfile::Standard,
            engine_kind: EngineKind::MySql,
            endpoint: tableray_domain::ConnectionEndpoint::Tcp {
                host: "127.0.0.1".to_owned(),
                port: 13306,
                username: "tableray_rw".to_owned(),
                tls_policy: TlsPolicy::Disabled,
                ssh_policy: SshPolicy::None,
                credential_ref: Some("test-mysql".to_owned()),
            },
            default_database: Some("tableray_m0".to_owned()),
            timezone_policy: None,
        })
        .expect("save mysql profile");

    let mysql_cred = || EphemeralCredential::new("tableray_m0_rw_pass");
    let mysql_req = tableray_runtime::connect_request_from_profile(
        &mysql_saved.profile,
        mysql_cred(),
        Some("sales_dev".to_owned()),
        None,
        SessionPurpose::Query,
    );
    let mysql_sess = engine.open_session(mysql_req).await.expect("open mysql");

    let mysql_tbl = format!("tr_schema_test_{tag}");
    let create_mysql = format!(
        "CREATE TABLE `sales_dev`.`{mysql_tbl}` (
            `id` bigint unsigned NOT NULL AUTO_INCREMENT,
            `order_no` varchar(64) NOT NULL,
            `amount` decimal(20,6) NOT NULL DEFAULT 0.000000,
            `payload_json` mediumtext NULL,
            `created_at` datetime(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
            PRIMARY KEY (`id`),
            UNIQUE KEY `uk_order_no` (`order_no`)
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci COMMENT='测试结构表'"
    );
    engine
        .execute_sql_multi(
            mysql_sess.session_id,
            EngineKind::MySql,
            &create_mysql,
            ExecScope::AllStatements,
            None,
        )
        .await
        .expect("create mysql table");

    let mysql_target = ObjectIdentity {
        connection_id: mysql_saved.profile.connection_id.clone(),
        config_revision: mysql_saved.profile.config_revision,
        account_context: "root".to_owned(),
        database: "sales_dev".to_owned(),
        schema: None,
        object_type: ObjectType::Table,
        object_name: mysql_tbl.clone(),
    };

    let snap = engine
        .capture_table_schema_snapshot(mysql_sess.session_id, mysql_target.clone())
        .await
        .expect("capture mysql snapshot");

    assert_eq!(snap.columns.len(), 5);
    assert_eq!(snap.columns[0].data_type, "bigint unsigned");
    assert_eq!(snap.columns[1].data_type, "varchar(64)");
    assert_eq!(snap.columns[2].data_type, "decimal(20,6)");
    assert_eq!(snap.columns[3].data_type, "mediumtext");
    assert_eq!(snap.columns[4].data_type, "datetime(6)");
    assert_eq!(snap.indexes.len(), 2);
    assert_eq!(snap.indexes[0].kind, IndexKind::Primary);
    assert_eq!(snap.indexes[1].name, "uk_order_no");
    assert_eq!(snap.indexes[1].kind, IndexKind::Unique);
    assert!(snap.raw_ddl.contains("CREATE TABLE"));

    let mysql_draft = TableSchemaDraft {
        target: mysql_target.clone(),
        engine_kind: EngineKind::MySql,
        base_snapshot_revision: snap.snapshot_revision,
        base_schema_digest: snap.schema_digest.clone(),
        alter_table: Some(DraftAlterTable {
            comment_changed: true,
            comment: Some("已更新的表注释".to_owned()),
            charset: Some("utf8mb4".to_owned()),
            collation: Some("utf8mb4_unicode_ci".to_owned()),
            ..DraftAlterTable::default()
        }),
        add_columns: vec![DraftAddColumn {
            name: "remark".to_owned(),
            data_type: "varchar(128)".to_owned(),
            nullable: true,
            default_value: ColumnDefaultKind::Null,
            auto_increment_or_identity: false,
            charset: None,
            collation: None,
            comment: Some("备注".to_owned()),
            position: ColumnPosition::End,
        }],
        alter_columns: Vec::new(),
        drop_columns: Vec::new(),
        add_indexes: vec![DraftAddIndex {
            name: "idx_remark".to_owned(),
            kind: IndexKind::Regular,
            method: "BTREE".to_owned(),
            key_parts: vec![DraftIndexKeyPart {
                column_name: "remark".to_owned(),
                direction: IndexSortDirection::Asc,
                prefix_length: Some(32),
            }],
            comment: None,
            concurrently: false,
        }],
        drop_indexes: Vec::new(),
    };
    let plan = engine
        .prepare_single_table_ddl_plan(&mysql_draft)
        .expect("prepare mysql ddl");
    assert_eq!(plan.eligibility, DdlExecutionEligibility::DirectLowRisk);
    let outcome = engine
        .apply_single_table_ddl_plan(
            &plan.plan_id,
            WriteApproval {
                expected_config_revision: mysql_saved.profile.config_revision,
                protected_confirmation_text: None,
                acknowledged_db_verifications: Vec::new(),
                risk_confirmed: false,
            },
            mysql_cred(),
        )
        .await
        .expect("apply mysql ddl");

    let snap_after_add = match outcome {
        DdlApplyOutcome::Succeeded {
            refreshed_snapshot, ..
        } => {
            assert_eq!(
                refreshed_snapshot.comment.as_deref(),
                Some("已更新的表注释")
            );
            assert_eq!(refreshed_snapshot.columns.len(), 6);
            assert!(
                refreshed_snapshot
                    .columns
                    .iter()
                    .any(|c| c.name == "remark" && c.data_type == "varchar(128)")
            );
            assert!(
                refreshed_snapshot
                    .indexes
                    .iter()
                    .any(|i| i.name == "idx_remark")
            );
            refreshed_snapshot
        }
        other => panic!("expected MySQL Succeeded, got {other:?}"),
    };

    // 1b. Low-risk MySQL alter default only (uses instant ALTER COLUMN SET DEFAULT '1')
    let mysql_default_draft = TableSchemaDraft {
        target: mysql_target.clone(),
        engine_kind: EngineKind::MySql,
        base_snapshot_revision: snap_after_add.snapshot_revision,
        base_schema_digest: snap_after_add.schema_digest.clone(),
        alter_table: None,
        add_columns: Vec::new(),
        alter_columns: vec![DraftAlterColumn {
            original_name: "order_no".to_owned(),
            new_name: "order_no".to_owned(),
            data_type: "varchar(64)".to_owned(),
            nullable: false,
            default_value: ColumnDefaultKind::Literal("1".to_owned()),
            charset: None,
            collation: None,
            comment: None,
            data_type_changed: false,
            nullable_changed: false,
            default_changed: true,
            comment_changed: false,
            charset_or_collation_changed: false,
            preserve_auto_increment: false,
            preserve_on_update: None,
            is_generated_column: false,
        }],
        drop_columns: Vec::new(),
        add_indexes: Vec::new(),
        drop_indexes: Vec::new(),
    };
    let mysql_def_plan = engine
        .prepare_single_table_ddl_plan(&mysql_default_draft)
        .expect("prepare mysql default alter");
    assert_eq!(
        mysql_def_plan.eligibility,
        DdlExecutionEligibility::DirectLowRisk
    );
    let snap_after_def = match engine
        .apply_single_table_ddl_plan(
            &mysql_def_plan.plan_id,
            WriteApproval {
                expected_config_revision: mysql_saved.profile.config_revision,
                protected_confirmation_text: None,
                acknowledged_db_verifications: Vec::new(),
                risk_confirmed: false,
            },
            mysql_cred(),
        )
        .await
        .expect("apply mysql default alter")
    {
        DdlApplyOutcome::Succeeded {
            refreshed_snapshot, ..
        } => refreshed_snapshot,
        other => panic!("expected MySQL default alter Succeeded, got {other:?}"),
    };

    // 1c. High-risk MySQL alter (widen column + rename table) must reject without risk_confirmed, succeed with it.
    let mysql_renamed_tbl = format!("{mysql_tbl}_v2");
    let mysql_high_draft = TableSchemaDraft {
        target: mysql_target.clone(),
        engine_kind: EngineKind::MySql,
        base_snapshot_revision: snap_after_def.snapshot_revision,
        base_schema_digest: snap_after_def.schema_digest.clone(),
        alter_table: Some(DraftAlterTable {
            new_name: Some(mysql_renamed_tbl.clone()),
            ..DraftAlterTable::default()
        }),
        add_columns: Vec::new(),
        alter_columns: vec![DraftAlterColumn {
            original_name: "remark".to_owned(),
            new_name: "remark".to_owned(),
            data_type: "varchar(256)".to_owned(),
            nullable: true,
            default_value: ColumnDefaultKind::Null,
            charset: None,
            collation: None,
            comment: Some("已扩容备注".to_owned()),
            data_type_changed: true,
            nullable_changed: false,
            default_changed: false,
            comment_changed: true,
            charset_or_collation_changed: false,
            preserve_auto_increment: false,
            preserve_on_update: None,
            is_generated_column: false,
        }],
        drop_columns: Vec::new(),
        add_indexes: Vec::new(),
        drop_indexes: Vec::new(),
    };
    let mysql_high_plan = engine
        .prepare_single_table_ddl_plan(&mysql_high_draft)
        .expect("prepare mysql high risk");
    assert_eq!(
        mysql_high_plan.eligibility,
        DdlExecutionEligibility::ConfirmRequired
    );
    assert!(
        engine
            .apply_single_table_ddl_plan(
                &mysql_high_plan.plan_id,
                WriteApproval {
                    expected_config_revision: mysql_saved.profile.config_revision,
                    protected_confirmation_text: None,
                    acknowledged_db_verifications: Vec::new(),
                    risk_confirmed: false,
                },
                mysql_cred(),
            )
            .await
            .is_err(),
        "ConfirmRequired DDL must reject when risk_confirmed=false"
    );
    match engine
        .apply_single_table_ddl_plan(
            &mysql_high_plan.plan_id,
            WriteApproval {
                expected_config_revision: mysql_saved.profile.config_revision,
                protected_confirmation_text: None,
                acknowledged_db_verifications: Vec::new(),
                risk_confirmed: true,
            },
            mysql_cred(),
        )
        .await
        .expect("apply mysql high risk")
    {
        DdlApplyOutcome::Succeeded {
            refreshed_snapshot, ..
        } => {
            assert_eq!(refreshed_snapshot.identity.object_name, mysql_renamed_tbl);
            assert!(
                refreshed_snapshot
                    .columns
                    .iter()
                    .any(|c| c.name == "remark" && c.data_type == "varchar(256)")
            );
        }
        other => panic!("expected MySQL high-risk Succeeded, got {other:?}"),
    }

    let _ = engine
        .execute_sql_multi(
            mysql_sess.session_id,
            EngineKind::MySql,
            &format!(
                "DROP TABLE IF EXISTS `sales_dev`.`{mysql_tbl}`, `sales_dev`.`{mysql_renamed_tbl}`"
            ),
            ExecScope::AllStatements,
            None,
        )
        .await;
    let _ = engine.close_session(mysql_sess.session_id).await;

    // --- 2. PostgreSQL 17.2 ---
    let pg_saved = engine
        .save_profile(ProfileDraft {
            connection_id: Some(ConnectionId("conn_pg_schema_test".to_owned())),
            name: "pg-schema-test".to_owned(),
            group_name: "test".to_owned(),
            environment_tag: EnvironmentTag::dev(),
            safety_profile: SafetyProfile::Standard,
            engine_kind: EngineKind::Postgres,
            endpoint: tableray_domain::ConnectionEndpoint::Tcp {
                host: "127.0.0.1".to_owned(),
                port: 15432,
                username: "tableray_rw".to_owned(),
                tls_policy: TlsPolicy::Disabled,
                ssh_policy: SshPolicy::None,
                credential_ref: Some("test-pg".to_owned()),
            },
            default_database: Some("tableray_m0".to_owned()),
            timezone_policy: None,
        })
        .expect("save pg profile");

    let pg_cred = || EphemeralCredential::new("tableray_m0_rw_pass");
    let pg_req = tableray_runtime::connect_request_from_profile(
        &pg_saved.profile,
        pg_cred(),
        Some("tableray_m0".to_owned()),
        Some("public".to_owned()),
        SessionPurpose::Query,
    );
    let pg_sess = engine.open_session(pg_req).await.expect("open pg");

    let pg_tbl = format!("tr_schema_test_{tag}");
    let create_pg = format!(
        "CREATE TABLE \"public\".\"{pg_tbl}\" (
            id bigint GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
            order_no varchar(64) NOT NULL,
            amount numeric(20,6) NOT NULL DEFAULT 0,
            created_at timestamptz(6) NOT NULL DEFAULT now()
        );
        CREATE UNIQUE INDEX uk_{pg_tbl}_order_no ON \"public\".\"{pg_tbl}\" (order_no);"
    );
    engine
        .execute_sql_multi(
            pg_sess.session_id,
            EngineKind::Postgres,
            &create_pg,
            ExecScope::AllStatements,
            None,
        )
        .await
        .expect("create pg table");

    let pg_target = ObjectIdentity {
        connection_id: pg_saved.profile.connection_id.clone(),
        config_revision: pg_saved.profile.config_revision,
        account_context: "postgres".to_owned(),
        database: "tableray_m0".to_owned(),
        schema: Some("public".to_owned()),
        object_type: ObjectType::Table,
        object_name: pg_tbl.clone(),
    };

    let pg_snap = engine
        .capture_table_schema_snapshot(pg_sess.session_id, pg_target.clone())
        .await
        .expect("capture pg snapshot");

    assert_eq!(pg_snap.columns.len(), 4);
    assert_eq!(pg_snap.columns[0].data_type, "bigint");
    assert_eq!(pg_snap.columns[1].data_type, "character varying(64)");
    assert_eq!(pg_snap.columns[2].data_type, "numeric(20,6)");
    assert_eq!(pg_snap.columns[3].data_type, "timestamp(6) with time zone");
    assert_eq!(pg_snap.indexes.len(), 2);
    assert_eq!(pg_snap.indexes[0].kind, IndexKind::Primary);
    assert_eq!(pg_snap.indexes[1].kind, IndexKind::Unique);
    assert!(pg_snap.raw_ddl.contains("CREATE TABLE \"public\"."));

    let pg_draft = TableSchemaDraft {
        target: pg_target.clone(),
        engine_kind: EngineKind::Postgres,
        base_snapshot_revision: pg_snap.snapshot_revision,
        base_schema_digest: pg_snap.schema_digest.clone(),
        alter_table: Some(DraftAlterTable {
            comment_changed: true,
            comment: Some("PG 已更新表注释".to_owned()),
            ..DraftAlterTable::default()
        }),
        add_columns: vec![DraftAddColumn {
            name: "remark".to_owned(),
            data_type: "varchar(128)".to_owned(),
            nullable: true,
            default_value: ColumnDefaultKind::None,
            auto_increment_or_identity: false,
            charset: None,
            collation: None,
            comment: Some("PG备注".to_owned()),
            position: ColumnPosition::End,
        }],
        alter_columns: Vec::new(),
        drop_columns: Vec::new(),
        add_indexes: vec![DraftAddIndex {
            name: format!("idx_{pg_tbl}_remark"),
            kind: IndexKind::Regular,
            method: "btree".to_owned(),
            key_parts: vec![DraftIndexKeyPart {
                column_name: "remark".to_owned(),
                direction: IndexSortDirection::Desc,
                prefix_length: None,
            }],
            comment: None,
            concurrently: false,
        }],
        drop_indexes: Vec::new(),
    };
    let pg_plan = engine
        .prepare_single_table_ddl_plan(&pg_draft)
        .expect("prepare pg ddl");
    assert_eq!(pg_plan.eligibility, DdlExecutionEligibility::DirectLowRisk);
    let pg_outcome = engine
        .apply_single_table_ddl_plan(
            &pg_plan.plan_id,
            WriteApproval {
                expected_config_revision: pg_saved.profile.config_revision,
                protected_confirmation_text: None,
                acknowledged_db_verifications: Vec::new(),
                risk_confirmed: false,
            },
            pg_cred(),
        )
        .await
        .expect("apply pg ddl");

    let pg_snap_after = match pg_outcome {
        DdlApplyOutcome::Succeeded {
            refreshed_snapshot, ..
        } => {
            assert_eq!(
                refreshed_snapshot.comment.as_deref(),
                Some("PG 已更新表注释")
            );
            assert_eq!(refreshed_snapshot.columns.len(), 5);
            assert!(
                refreshed_snapshot
                    .columns
                    .iter()
                    .any(|c| c.name == "remark" && c.comment.as_deref() == Some("PG备注"))
            );
            assert!(
                refreshed_snapshot
                    .indexes
                    .iter()
                    .any(|i| i.name == format!("idx_{pg_tbl}_remark"))
            );
            refreshed_snapshot
        }
        other => panic!("expected PG Succeeded, got {other:?}"),
    };

    // 2b. PG CONCURRENTLY index (non-tx execution) + string default '1'
    let pg_conc_draft = TableSchemaDraft {
        target: pg_target.clone(),
        engine_kind: EngineKind::Postgres,
        base_snapshot_revision: pg_snap_after.snapshot_revision,
        base_schema_digest: pg_snap_after.schema_digest.clone(),
        alter_table: None,
        add_columns: Vec::new(),
        alter_columns: vec![DraftAlterColumn {
            original_name: "order_no".to_owned(),
            new_name: "order_no".to_owned(),
            data_type: "character varying(64)".to_owned(),
            nullable: false,
            default_value: ColumnDefaultKind::Literal("1".to_owned()),
            charset: None,
            collation: None,
            comment: None,
            data_type_changed: false,
            nullable_changed: false,
            default_changed: true,
            comment_changed: false,
            charset_or_collation_changed: false,
            preserve_auto_increment: false,
            preserve_on_update: None,
            is_generated_column: false,
        }],
        drop_columns: Vec::new(),
        add_indexes: vec![DraftAddIndex {
            name: format!("idx_{pg_tbl}_conc"),
            kind: IndexKind::Regular,
            method: "btree".to_owned(),
            key_parts: vec![DraftIndexKeyPart {
                column_name: "order_no".to_owned(),
                direction: IndexSortDirection::Asc,
                prefix_length: None,
            }],
            comment: None,
            concurrently: true,
        }],
        drop_indexes: Vec::new(),
    };
    let pg_conc_plan = engine
        .prepare_single_table_ddl_plan(&pg_conc_draft)
        .expect("prepare pg conc");
    assert_eq!(
        pg_conc_plan.eligibility,
        DdlExecutionEligibility::ConfirmRequired
    );
    match engine
        .apply_single_table_ddl_plan(
            &pg_conc_plan.plan_id,
            WriteApproval {
                expected_config_revision: pg_saved.profile.config_revision,
                protected_confirmation_text: None,
                acknowledged_db_verifications: Vec::new(),
                risk_confirmed: true,
            },
            pg_cred(),
        )
        .await
        .expect("apply pg conc")
    {
        DdlApplyOutcome::Succeeded {
            refreshed_snapshot, ..
        } => {
            assert!(
                refreshed_snapshot
                    .indexes
                    .iter()
                    .any(|i| i.name == format!("idx_{pg_tbl}_conc"))
            );
        }
        other => panic!("expected PG conc Succeeded, got {other:?}"),
    }

    let _ = engine
        .execute_sql_multi(
            pg_sess.session_id,
            EngineKind::Postgres,
            &format!("DROP TABLE IF EXISTS \"public\".\"{pg_tbl}\""),
            ExecScope::AllStatements,
            None,
        )
        .await;
    let _ = engine.close_session(pg_sess.session_id).await;
}

#[tokio::test]
#[ignore = "requires local Docker mysql:8.4.4 (13306) and postgres:17.2 (15432)"]
async fn live_dual_engine_create_table_plan_apply_and_duplicate_guard() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let engine = CoreEngineFacade::initialize_with_drivers(
        CoreEngineConfig::with_data_dir(tmp.path().to_string_lossy().to_string()),
        vec![tableray_mysql::driver(), tableray_postgres::driver()],
    )
    .expect("engine init");

    let tag = run_tag();

    // --- 1. MySQL 8.4.4: exact table definition from bug report ---
    let mysql_saved = engine
        .save_profile(ProfileDraft {
            connection_id: None,
            name: "mysql-create-table-test".to_owned(),
            group_name: "test".to_owned(),
            environment_tag: EnvironmentTag::dev(),
            safety_profile: SafetyProfile::Standard,
            engine_kind: EngineKind::MySql,
            endpoint: tableray_domain::ConnectionEndpoint::Tcp {
                host: "127.0.0.1".to_owned(),
                port: 13306,
                username: "tableray_rw".to_owned(),
                tls_policy: TlsPolicy::Disabled,
                ssh_policy: SshPolicy::None,
                credential_ref: Some("test-mysql".to_owned()),
            },
            default_database: Some("sales_dev".to_owned()),
            timezone_policy: None,
        })
        .expect("save mysql profile");

    let mysql_cred = || EphemeralCredential::new("tableray_m0_rw_pass");
    let mysql_tbl = format!("test_table_{tag}");
    let mysql_target = ObjectIdentity {
        connection_id: mysql_saved.profile.connection_id.clone(),
        config_revision: mysql_saved.profile.config_revision,
        account_context: "tableray_rw@127.0.0.1:13306".to_owned(),
        database: "sales_dev".to_owned(),
        schema: None,
        object_type: ObjectType::Table,
        object_name: mysql_tbl.clone(),
    };
    let mysql_draft = CreateTableDraft {
        target: mysql_target.clone(),
        engine_kind: EngineKind::MySql,
        comment: Some("新建表测试".to_owned()),
        engine: Some("InnoDB".to_owned()),
        charset: Some("utf8mb4".to_owned()),
        collation: Some("utf8mb4_general_ci".to_owned()),
        columns: vec![
            DraftCreateColumn {
                name: "id".to_owned(),
                data_type: "bigint".to_owned(),
                nullable: false,
                is_primary_key: true,
                auto_increment_or_identity: true,
                default_value: ColumnDefaultKind::None,
                comment: None,
            },
            DraftCreateColumn {
                name: "name".to_owned(),
                data_type: "varchar(64)".to_owned(),
                nullable: false,
                is_primary_key: false,
                auto_increment_or_identity: false,
                default_value: ColumnDefaultKind::None,
                comment: Some("姓名".to_owned()),
            },
            DraftCreateColumn {
                name: "age".to_owned(),
                data_type: "int".to_owned(),
                nullable: false,
                is_primary_key: false,
                auto_increment_or_identity: false,
                default_value: ColumnDefaultKind::None,
                comment: Some("年龄".to_owned()),
            },
            DraftCreateColumn {
                name: "gender".to_owned(),
                data_type: "tinyint(1)".to_owned(),
                nullable: true,
                is_primary_key: false,
                auto_increment_or_identity: false,
                default_value: ColumnDefaultKind::None,
                comment: Some("性别".to_owned()),
            },
        ],
    };

    let mysql_plan = engine
        .prepare_create_table_plan(&mysql_draft)
        .expect("prepare mysql create table plan");
    let mysql_outcome = engine
        .apply_single_table_ddl_plan(
            &mysql_plan.plan_id,
            WriteApproval {
                expected_config_revision: mysql_saved.profile.config_revision,
                protected_confirmation_text: None,
                acknowledged_db_verifications: Vec::new(),
                risk_confirmed: true,
            },
            mysql_cred(),
        )
        .await
        .expect("apply mysql create table should succeed");

    match mysql_outcome {
        DdlApplyOutcome::Succeeded {
            refreshed_snapshot, ..
        } => {
            assert_eq!(refreshed_snapshot.identity.object_name, mysql_tbl);
            assert_eq!(refreshed_snapshot.comment.as_deref(), Some("新建表测试"));
            assert_eq!(refreshed_snapshot.columns.len(), 4);
            assert_eq!(refreshed_snapshot.columns[0].name, "id");
            assert!(refreshed_snapshot.columns[0].is_primary_key);
            assert_eq!(refreshed_snapshot.columns[3].name, "gender");
            assert!(refreshed_snapshot.columns[3].nullable);
        }
        other => panic!("expected MySQL CreateTable Succeeded, got {other:?}"),
    }

    // Duplicate create on the same MySQL table must fail with Conflict.
    let dup_mysql_plan = engine
        .prepare_create_table_plan(&mysql_draft)
        .expect("prepare duplicate mysql create plan");
    let dup_mysql_err = engine
        .apply_single_table_ddl_plan(
            &dup_mysql_plan.plan_id,
            WriteApproval {
                expected_config_revision: mysql_saved.profile.config_revision,
                protected_confirmation_text: None,
                acknowledged_db_verifications: Vec::new(),
                risk_confirmed: true,
            },
            mysql_cred(),
        )
        .await
        .expect_err("duplicate mysql create table must return Conflict");
    assert_eq!(dup_mysql_err.category, ErrorCategory::Conflict);

    // Cleanup MySQL table
    let mysql_sess = engine
        .open_session(tableray_runtime::connect_request_from_profile(
            &mysql_saved.profile,
            mysql_cred(),
            Some("sales_dev".to_owned()),
            None,
            SessionPurpose::Query,
        ))
        .await
        .expect("open mysql cleanup");
    let _ = engine
        .execute_sql_multi(
            mysql_sess.session_id,
            EngineKind::MySql,
            &format!("DROP TABLE IF EXISTS `sales_dev`.`{mysql_tbl}`"),
            ExecScope::AllStatements,
            None,
        )
        .await;
    let _ = engine.close_session(mysql_sess.session_id).await;

    // --- 2. PostgreSQL 17.2 ---
    let pg_saved = engine
        .save_profile(ProfileDraft {
            connection_id: None,
            name: "pg-create-table-test".to_owned(),
            group_name: "test".to_owned(),
            environment_tag: EnvironmentTag::dev(),
            safety_profile: SafetyProfile::Standard,
            engine_kind: EngineKind::Postgres,
            endpoint: tableray_domain::ConnectionEndpoint::Tcp {
                host: "127.0.0.1".to_owned(),
                port: 15432,
                username: "tableray_rw".to_owned(),
                tls_policy: TlsPolicy::Disabled,
                ssh_policy: SshPolicy::None,
                credential_ref: Some("test-pg".to_owned()),
            },
            default_database: Some("tableray_m0".to_owned()),
            timezone_policy: None,
        })
        .expect("save pg profile");

    let pg_cred = || EphemeralCredential::new("tableray_m0_rw_pass");
    let pg_tbl = format!("test_table_{tag}");
    let pg_draft = CreateTableDraft {
        target: ObjectIdentity {
            connection_id: pg_saved.profile.connection_id.clone(),
            config_revision: pg_saved.profile.config_revision,
            account_context: "tableray_rw@127.0.0.1:15432".to_owned(),
            database: "tableray_m0".to_owned(),
            schema: Some("public".to_owned()),
            object_type: ObjectType::Table,
            object_name: pg_tbl.clone(),
        },
        engine_kind: EngineKind::Postgres,
        comment: Some("PG 新建表测试".to_owned()),
        engine: None,
        charset: None,
        collation: None,
        columns: vec![
            DraftCreateColumn {
                name: "id".to_owned(),
                data_type: "bigint".to_owned(),
                nullable: false,
                is_primary_key: true,
                auto_increment_or_identity: true,
                default_value: ColumnDefaultKind::None,
                comment: None,
            },
            DraftCreateColumn {
                name: "name".to_owned(),
                data_type: "varchar(64)".to_owned(),
                nullable: false,
                is_primary_key: false,
                auto_increment_or_identity: false,
                default_value: ColumnDefaultKind::None,
                comment: Some("姓名".to_owned()),
            },
        ],
    };

    let pg_plan = engine
        .prepare_create_table_plan(&pg_draft)
        .expect("prepare pg create table plan");
    let pg_outcome = engine
        .apply_single_table_ddl_plan(
            &pg_plan.plan_id,
            WriteApproval {
                expected_config_revision: pg_saved.profile.config_revision,
                protected_confirmation_text: None,
                acknowledged_db_verifications: Vec::new(),
                risk_confirmed: true,
            },
            pg_cred(),
        )
        .await
        .expect("apply pg create table should succeed");

    match pg_outcome {
        DdlApplyOutcome::Succeeded {
            refreshed_snapshot, ..
        } => {
            assert_eq!(refreshed_snapshot.identity.object_name, pg_tbl);
            assert_eq!(refreshed_snapshot.comment.as_deref(), Some("PG 新建表测试"));
            assert_eq!(refreshed_snapshot.columns.len(), 2);
        }
        other => panic!("expected PG CreateTable Succeeded, got {other:?}"),
    }

    let dup_pg_plan = engine
        .prepare_create_table_plan(&pg_draft)
        .expect("prepare duplicate pg create plan");
    let dup_pg_err = engine
        .apply_single_table_ddl_plan(
            &dup_pg_plan.plan_id,
            WriteApproval {
                expected_config_revision: pg_saved.profile.config_revision,
                protected_confirmation_text: None,
                acknowledged_db_verifications: Vec::new(),
                risk_confirmed: true,
            },
            pg_cred(),
        )
        .await
        .expect_err("duplicate pg create table must return Conflict");
    assert_eq!(dup_pg_err.category, ErrorCategory::Conflict);

    // Cleanup PG table
    let pg_sess = engine
        .open_session(tableray_runtime::connect_request_from_profile(
            &pg_saved.profile,
            pg_cred(),
            Some("tableray_m0".to_owned()),
            Some("public".to_owned()),
            SessionPurpose::Query,
        ))
        .await
        .expect("open pg cleanup");
    let _ = engine
        .execute_sql_multi(
            pg_sess.session_id,
            EngineKind::Postgres,
            &format!("DROP TABLE IF EXISTS \"public\".\"{pg_tbl}\""),
            ExecScope::AllStatements,
            None,
        )
        .await;
    let _ = engine.close_session(pg_sess.session_id).await;
}
