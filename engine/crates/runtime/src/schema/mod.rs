pub(crate) mod apply;
pub(crate) mod compare;
pub(crate) mod migration;
pub(crate) mod plan;

#[cfg(test)]
mod tests {
    use tableray_domain::{
        ColumnDefaultKind, ColumnPosition, ConnectionId, DdlExecutionEligibility,
        DdlStepTargetKind, Dialect, DraftAddColumn, DraftAddIndex, DraftAlterColumn,
        DraftAlterTable, DraftIndexKeyPart, IndexKind, IndexSortDirection, ObjectIdentity,
        ObjectType, SafetyProfile, SchemaRiskLevel, TableSchemaDraft,
    };

    use super::plan::build_single_table_ddl_plan;

    fn sample_target(dialect: Dialect) -> ObjectIdentity {
        ObjectIdentity {
            connection_id: ConnectionId("conn_test".to_owned()),
            config_revision: 1,
            account_context: "dev".to_owned(),
            database: "sales_dev".to_owned(),
            schema: if dialect == Dialect::Postgres17 {
                Some("public".to_owned())
            } else {
                None
            },
            object_type: ObjectType::Table,
            object_name: "orders".to_owned(),
        }
    }

    #[test]
    fn mysql_add_column_and_index_plan_is_direct_low_risk() {
        let draft = TableSchemaDraft {
            target: sample_target(Dialect::MySql84),
            dialect: Dialect::MySql84,
            base_snapshot_revision: 1,
            base_schema_digest: "0123456789abcdef0123456789abcdef".to_owned(),
            alter_table: None,
            add_columns: vec![DraftAddColumn {
                name: "remark".to_owned(),
                data_type: "varchar(255)".to_owned(),
                nullable: true,
                default_value: ColumnDefaultKind::Null,
                auto_increment_or_identity: false,
                charset: None,
                collation: None,
                comment: Some("订单备注".to_owned()),
                position: ColumnPosition::After("status".to_owned()),
            }],
            alter_columns: Vec::new(),
            drop_columns: Vec::new(),
            add_indexes: vec![DraftAddIndex {
                name: "idx_orders_status_remark".to_owned(),
                kind: IndexKind::Regular,
                method: "BTREE".to_owned(),
                key_parts: vec![
                    DraftIndexKeyPart {
                        column_name: "status".to_owned(),
                        direction: IndexSortDirection::Asc,
                        prefix_length: None,
                    },
                    DraftIndexKeyPart {
                        column_name: "remark".to_owned(),
                        direction: IndexSortDirection::Desc,
                        prefix_length: Some(32),
                    },
                ],
                comment: None,
                concurrently: false,
            }],
            drop_indexes: Vec::new(),
        };

        let plan = build_single_table_ddl_plan(&draft, SafetyProfile::Standard).expect("plan");
        assert_eq!(plan.eligibility, DdlExecutionEligibility::DirectLowRisk);
        assert_eq!(plan.overall_risk, SchemaRiskLevel::Low);
        assert_eq!(plan.steps.len(), 2);
        assert!(plan.steps[0].sql.contains(
            "ADD COLUMN `remark` varchar(255) NULL DEFAULT NULL COMMENT '订单备注' AFTER `status`"
        ));
        assert!(plan.steps[1].sql.contains(
            "ADD INDEX `idx_orders_status_remark` (`status`, `remark`(32) DESC) USING BTREE"
        ));
    }

    #[test]
    fn mysql_alter_default_only_uses_instant_alter_column_and_quotes_string_literals() {
        let draft = TableSchemaDraft {
            target: sample_target(Dialect::MySql84),
            dialect: Dialect::MySql84,
            base_snapshot_revision: 1,
            base_schema_digest: "0123456789abcdef0123456789abcdef".to_owned(),
            alter_table: None,
            add_columns: Vec::new(),
            alter_columns: vec![
                DraftAlterColumn {
                    original_name: "status".to_owned(),
                    new_name: "status".to_owned(),
                    data_type: "varchar(32)".to_owned(),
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
                },
                DraftAlterColumn {
                    original_name: "amount".to_owned(),
                    new_name: "amount".to_owned(),
                    data_type: "decimal(20,6)".to_owned(),
                    nullable: false,
                    default_value: ColumnDefaultKind::Literal("0.00".to_owned()),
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
                },
            ],
            drop_columns: Vec::new(),
            add_indexes: Vec::new(),
            drop_indexes: Vec::new(),
        };

        let plan = build_single_table_ddl_plan(&draft, SafetyProfile::Standard).expect("plan");
        assert_eq!(plan.eligibility, DdlExecutionEligibility::DirectLowRisk);
        assert_eq!(plan.overall_risk, SchemaRiskLevel::Low);
        assert_eq!(
            plan.steps[0].sql,
            "ALTER TABLE `sales_dev`.`orders` ALTER COLUMN `status` SET DEFAULT '1'"
        );
        assert_eq!(
            plan.steps[1].sql,
            "ALTER TABLE `sales_dev`.`orders` ALTER COLUMN `amount` SET DEFAULT 0.00"
        );
    }

    #[test]
    fn postgres_alter_column_rename_and_type_requires_confirmation() {
        let draft = TableSchemaDraft {
            target: sample_target(Dialect::Postgres17),
            dialect: Dialect::Postgres17,
            base_snapshot_revision: 1,
            base_schema_digest: "0123456789abcdef0123456789abcdef".to_owned(),
            alter_table: None,
            add_columns: Vec::new(),
            alter_columns: vec![DraftAlterColumn {
                original_name: "status".to_owned(),
                new_name: "order_status".to_owned(),
                data_type: "varchar(64)".to_owned(),
                nullable: false,
                default_value: ColumnDefaultKind::Literal("1".to_owned()),
                charset: None,
                collation: None,
                comment: Some("新状态".to_owned()),
                data_type_changed: true,
                nullable_changed: true,
                default_changed: true,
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

        let plan = build_single_table_ddl_plan(&draft, SafetyProfile::Standard).expect("plan");
        assert_eq!(plan.eligibility, DdlExecutionEligibility::ConfirmRequired);
        assert_eq!(plan.overall_risk, SchemaRiskLevel::High);
        assert!(
            plan.combined_sql
                .contains("RENAME COLUMN \"status\" TO \"order_status\"")
        );
        assert!(
            plan.combined_sql
                .contains("ALTER COLUMN \"order_status\" SET DEFAULT '1'")
        );
        assert!(
            plan.combined_sql
                .contains("COMMENT ON COLUMN \"public\".\"orders\".\"order_status\" IS '新状态'")
        );
    }

    #[test]
    fn read_only_guard_blocks_ddl_execution() {
        let draft = TableSchemaDraft {
            target: sample_target(Dialect::Postgres17),
            dialect: Dialect::Postgres17,
            base_snapshot_revision: 1,
            base_schema_digest: "0123456789abcdef0123456789abcdef".to_owned(),
            alter_table: None,
            add_columns: vec![DraftAddColumn {
                name: "tag".to_owned(),
                data_type: "text".to_owned(),
                nullable: true,
                default_value: ColumnDefaultKind::None,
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
        let plan = build_single_table_ddl_plan(&draft, SafetyProfile::ReadOnlyGuard).expect("plan");
        assert_eq!(plan.eligibility, DdlExecutionEligibility::BlockedByPolicy);
    }

    #[test]
    fn postgres_alter_column_comment_only_is_low_risk_and_emits_only_comment() {
        let draft = TableSchemaDraft {
            target: sample_target(Dialect::Postgres17),
            dialect: Dialect::Postgres17,
            base_snapshot_revision: 1,
            base_schema_digest: "0123456789abcdef0123456789abcdef".to_owned(),
            alter_table: None,
            add_columns: Vec::new(),
            alter_columns: vec![DraftAlterColumn {
                original_name: "id".to_owned(),
                new_name: "id".to_owned(),
                data_type: "bigint".to_owned(),
                nullable: false,
                default_value: ColumnDefaultKind::Expression(
                    "nextval('orders_id_seq'::regclass)".to_owned(),
                ),
                charset: None,
                collation: None,
                comment: Some("主键 ID".to_owned()),
                data_type_changed: false,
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

        let plan = build_single_table_ddl_plan(&draft, SafetyProfile::Standard).expect("plan");
        assert_eq!(plan.eligibility, DdlExecutionEligibility::DirectLowRisk);
        assert_eq!(plan.overall_risk, SchemaRiskLevel::Low);
        assert_eq!(plan.steps.len(), 1);
        assert_eq!(
            plan.steps[0].sql,
            "COMMENT ON COLUMN \"public\".\"orders\".\"id\" IS '主键 ID'"
        );
        assert!(!plan.combined_sql.contains("DROP DEFAULT"));
        assert!(!plan.combined_sql.contains("ALTER COLUMN \"id\" TYPE"));
    }

    #[test]
    fn mysql_alter_column_preserves_auto_increment_on_update_and_warns_generated() {
        let draft = TableSchemaDraft {
            target: sample_target(Dialect::MySql84),
            dialect: Dialect::MySql84,
            base_snapshot_revision: 1,
            base_schema_digest: "0123456789abcdef0123456789abcdef".to_owned(),
            alter_table: None,
            add_columns: Vec::new(),
            alter_columns: vec![
                DraftAlterColumn {
                    original_name: "id".to_owned(),
                    new_name: "id".to_owned(),
                    data_type: "bigint unsigned".to_owned(),
                    nullable: false,
                    default_value: ColumnDefaultKind::None,
                    charset: None,
                    collation: None,
                    comment: Some("主键".to_owned()),
                    data_type_changed: false,
                    nullable_changed: false,
                    default_changed: false,
                    comment_changed: true,
                    charset_or_collation_changed: false,
                    preserve_auto_increment: true,
                    preserve_on_update: None,
                    is_generated_column: false,
                },
                DraftAlterColumn {
                    original_name: "updated_at".to_owned(),
                    new_name: "updated_at".to_owned(),
                    data_type: "datetime(6)".to_owned(),
                    nullable: false,
                    default_value: ColumnDefaultKind::Expression("CURRENT_TIMESTAMP(6)".to_owned()),
                    charset: None,
                    collation: None,
                    comment: None,
                    data_type_changed: false,
                    nullable_changed: false,
                    default_changed: false,
                    comment_changed: true,
                    charset_or_collation_changed: false,
                    preserve_auto_increment: false,
                    preserve_on_update: Some("CURRENT_TIMESTAMP(6)".to_owned()),
                    is_generated_column: true,
                },
            ],
            drop_columns: Vec::new(),
            add_indexes: Vec::new(),
            drop_indexes: Vec::new(),
        };

        let plan = build_single_table_ddl_plan(&draft, SafetyProfile::Standard).expect("plan");
        assert_eq!(plan.steps.len(), 2);
        assert_eq!(plan.steps[0].risk_level, SchemaRiskLevel::Low);
        assert_eq!(plan.steps[1].risk_level, SchemaRiskLevel::High);
        assert!(
            plan.steps[0].sql.contains(
                "MODIFY COLUMN `id` bigint unsigned NOT NULL AUTO_INCREMENT COMMENT '主键'"
            )
        );
        assert!(
            plan.steps[1]
                .sql
                .contains("DEFAULT CURRENT_TIMESTAMP(6) ON UPDATE CURRENT_TIMESTAMP(6)")
        );
        assert_eq!(plan.uncovered_warnings.len(), 1);
        assert!(plan.uncovered_warnings[0].contains("updated_at"));
    }

    #[test]
    fn mysql_alter_table_comment_and_default_charset_is_direct_low_risk() {
        let draft = TableSchemaDraft {
            target: sample_target(Dialect::MySql84),
            dialect: Dialect::MySql84,
            base_snapshot_revision: 1,
            base_schema_digest: "0123456789abcdef0123456789abcdef".to_owned(),
            alter_table: Some(DraftAlterTable {
                new_name: None,
                comment_changed: true,
                comment: Some("订单主表".to_owned()),
                engine: None,
                charset: Some("utf8mb4".to_owned()),
                collation: Some("utf8mb4_unicode_ci".to_owned()),
                convert_existing_columns: false,
                row_format: None,
                auto_increment: Some(2000),
            }),
            add_columns: Vec::new(),
            alter_columns: Vec::new(),
            drop_columns: Vec::new(),
            add_indexes: Vec::new(),
            drop_indexes: Vec::new(),
        };

        let plan = build_single_table_ddl_plan(&draft, SafetyProfile::Standard).expect("plan");
        assert_eq!(plan.eligibility, DdlExecutionEligibility::DirectLowRisk);
        assert_eq!(plan.overall_risk, SchemaRiskLevel::Low);
        assert_eq!(plan.steps.len(), 3);
        assert_eq!(plan.steps[0].target_kind, DdlStepTargetKind::AlterTable);
        assert_eq!(
            plan.steps[0].sql,
            "ALTER TABLE `sales_dev`.`orders` COMMENT = '订单主表'"
        );
        assert_eq!(
            plan.steps[1].sql,
            "ALTER TABLE `sales_dev`.`orders` DEFAULT CHARACTER SET utf8mb4 DEFAULT COLLATE utf8mb4_unicode_ci"
        );
        assert_eq!(
            plan.steps[2].sql,
            "ALTER TABLE `sales_dev`.`orders` AUTO_INCREMENT = 2000"
        );
    }

    #[test]
    fn mysql_convert_to_and_rename_table_require_confirmation_and_update_post_apply_target() {
        let draft = TableSchemaDraft {
            target: sample_target(Dialect::MySql84),
            dialect: Dialect::MySql84,
            base_snapshot_revision: 1,
            base_schema_digest: "0123456789abcdef0123456789abcdef".to_owned(),
            alter_table: Some(DraftAlterTable {
                new_name: Some("orders_v2".to_owned()),
                comment_changed: true,
                comment: Some("v2".to_owned()),
                engine: Some("InnoDB".to_owned()),
                charset: Some("utf8mb4".to_owned()),
                collation: Some("utf8mb4_0900_ai_ci".to_owned()),
                convert_existing_columns: true,
                row_format: None,
                auto_increment: None,
            }),
            add_columns: vec![DraftAddColumn {
                name: "tag".to_owned(),
                data_type: "varchar(32)".to_owned(),
                nullable: true,
                default_value: ColumnDefaultKind::None,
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

        let plan = build_single_table_ddl_plan(&draft, SafetyProfile::Standard).expect("plan");
        assert_eq!(plan.eligibility, DdlExecutionEligibility::ConfirmRequired);
        assert_eq!(plan.overall_risk, SchemaRiskLevel::High);
        assert_eq!(plan.post_apply_target.object_name, "orders_v2");
        assert!(
            plan.combined_sql
                .contains("CONVERT TO CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci")
        );
        assert!(
            plan.steps
                .last()
                .expect("last step")
                .sql
                .contains("RENAME TABLE `sales_dev`.`orders` TO `sales_dev`.`orders_v2`")
        );
    }

    #[test]
    fn postgres_concurrently_index_marks_non_tx_and_confirm_required() {
        let draft = TableSchemaDraft {
            target: sample_target(Dialect::Postgres17),
            dialect: Dialect::Postgres17,
            base_snapshot_revision: 1,
            base_schema_digest: "0123456789abcdef0123456789abcdef".to_owned(),
            alter_table: None,
            add_columns: Vec::new(),
            alter_columns: Vec::new(),
            drop_columns: Vec::new(),
            add_indexes: vec![DraftAddIndex {
                name: "idx_orders_status_conc".to_owned(),
                kind: IndexKind::Regular,
                method: "btree".to_owned(),
                key_parts: vec![DraftIndexKeyPart {
                    column_name: "status".to_owned(),
                    direction: IndexSortDirection::Asc,
                    prefix_length: None,
                }],
                comment: None,
                concurrently: true,
            }],
            drop_indexes: Vec::new(),
        };
        let plan = build_single_table_ddl_plan(&draft, SafetyProfile::Standard).expect("plan");
        assert_eq!(plan.eligibility, DdlExecutionEligibility::ConfirmRequired);
        assert_eq!(plan.overall_risk, SchemaRiskLevel::Medium);
        assert!(plan.steps[0].requires_non_tx);
        assert!(plan.transaction_notice.contains("CONCURRENTLY"));
    }

    #[test]
    fn postgres_alter_table_comment_is_direct_and_rename_requires_confirmation() {
        let draft = TableSchemaDraft {
            target: sample_target(Dialect::Postgres17),
            dialect: Dialect::Postgres17,
            base_snapshot_revision: 1,
            base_schema_digest: "0123456789abcdef0123456789abcdef".to_owned(),
            alter_table: Some(DraftAlterTable {
                new_name: None,
                comment_changed: true,
                comment: Some("PG 订单表".to_owned()),
                ..DraftAlterTable::default()
            }),
            add_columns: Vec::new(),
            alter_columns: Vec::new(),
            drop_columns: Vec::new(),
            add_indexes: Vec::new(),
            drop_indexes: Vec::new(),
        };
        let plan = build_single_table_ddl_plan(&draft, SafetyProfile::Standard).expect("plan");
        assert_eq!(plan.eligibility, DdlExecutionEligibility::DirectLowRisk);
        assert_eq!(
            plan.steps[0].sql,
            "COMMENT ON TABLE \"public\".\"orders\" IS 'PG 订单表'"
        );

        let rename_draft = TableSchemaDraft {
            alter_table: Some(DraftAlterTable {
                new_name: Some("orders_archive".to_owned()),
                ..DraftAlterTable::default()
            }),
            ..draft
        };
        let rename_plan =
            build_single_table_ddl_plan(&rename_draft, SafetyProfile::Standard).expect("plan");
        assert_eq!(
            rename_plan.eligibility,
            DdlExecutionEligibility::ConfirmRequired
        );
        assert_eq!(rename_plan.post_apply_target.object_name, "orders_archive");
        assert_eq!(
            rename_plan.steps[0].sql,
            "ALTER TABLE \"public\".\"orders\" RENAME TO \"orders_archive\""
        );
    }

    #[test]
    fn mysql_and_postgres_create_table_plans_are_direct_low_risk_and_type_aware() {
        use super::plan;
        use tableray_domain::{CREATE_TABLE_BASE_DIGEST, CreateTableDraft, DraftCreateColumn};

        let mysql_draft = CreateTableDraft {
            target: ObjectIdentity {
                connection_id: ConnectionId("conn_mysql".to_owned()),
                config_revision: 1,
                account_context: "dev@127.0.0.1:3306".to_owned(),
                database: "sales".to_owned(),
                schema: None,
                object_type: ObjectType::Table,
                object_name: "audit_events".to_owned(),
            },
            dialect: Dialect::MySql84,
            comment: Some("审计日志表".to_owned()),
            engine: Some("InnoDB".to_owned()),
            charset: Some("utf8mb4".to_owned()),
            collation: Some("utf8mb4_0900_ai_ci".to_owned()),
            columns: vec![
                DraftCreateColumn {
                    name: "id".to_owned(),
                    data_type: "bigint".to_owned(),
                    nullable: false,
                    is_primary_key: true,
                    auto_increment_or_identity: true,
                    default_value: ColumnDefaultKind::None,
                    comment: Some("主键".to_owned()),
                },
                DraftCreateColumn {
                    name: "status_code".to_owned(),
                    data_type: "varchar(16)".to_owned(),
                    nullable: false,
                    is_primary_key: false,
                    auto_increment_or_identity: false,
                    default_value: ColumnDefaultKind::Literal("1".to_owned()),
                    comment: None,
                },
            ],
        };
        let mysql_plan =
            plan::build_create_table_ddl_plan(&mysql_draft, SafetyProfile::Standard).unwrap();
        assert_eq!(mysql_plan.base_schema_digest, CREATE_TABLE_BASE_DIGEST);
        assert_eq!(mysql_plan.overall_risk, SchemaRiskLevel::Low);
        assert_eq!(
            mysql_plan.eligibility,
            DdlExecutionEligibility::DirectLowRisk
        );
        assert_eq!(
            mysql_plan.steps[0].target_kind,
            DdlStepTargetKind::CreateTable
        );
        assert!(
            mysql_plan
                .combined_sql
                .contains("CREATE TABLE `sales`.`audit_events`")
        );
        assert!(mysql_plan.combined_sql.contains("AUTO_INCREMENT"));
        assert!(mysql_plan.combined_sql.contains("DEFAULT '1'"));
        assert!(mysql_plan.combined_sql.contains("PRIMARY KEY (`id`)"));
        assert!(mysql_plan.combined_sql.contains("COMMENT='审计日志表'"));

        let ro_plan =
            plan::build_create_table_ddl_plan(&mysql_draft, SafetyProfile::ReadOnlyGuard).unwrap();
        assert_eq!(
            ro_plan.eligibility,
            DdlExecutionEligibility::BlockedByPolicy
        );

        let pg_draft = CreateTableDraft {
            target: ObjectIdentity {
                connection_id: ConnectionId("conn_pg".to_owned()),
                config_revision: 1,
                account_context: "dev@127.0.0.1:5432".to_owned(),
                database: "sales".to_owned(),
                schema: Some("public".to_owned()),
                object_type: ObjectType::Table,
                object_name: "audit_events".to_owned(),
            },
            dialect: Dialect::Postgres17,
            comment: Some("PG 审计表".to_owned()),
            engine: None,
            charset: None,
            collation: None,
            columns: vec![DraftCreateColumn {
                name: "id".to_owned(),
                data_type: "bigint".to_owned(),
                nullable: false,
                is_primary_key: true,
                auto_increment_or_identity: true,
                default_value: ColumnDefaultKind::None,
                comment: Some("自增主键".to_owned()),
            }],
        };
        let pg_plan =
            plan::build_create_table_ddl_plan(&pg_draft, SafetyProfile::Standard).unwrap();
        assert_eq!(pg_plan.steps.len(), 3); // CREATE TABLE + COMMENT ON TABLE + COMMENT ON COLUMN
        assert!(
            pg_plan.steps[0]
                .sql
                .contains("GENERATED BY DEFAULT AS IDENTITY")
        );
        assert!(
            pg_plan.steps[1]
                .sql
                .contains("COMMENT ON TABLE \"public\".\"audit_events\"")
        );
        assert!(
            pg_plan.steps[2]
                .sql
                .contains("COMMENT ON COLUMN \"public\".\"audit_events\".\"id\"")
        );
    }

    #[tokio::test]
    async fn create_table_apply_guard_distinguishes_absent_existing_and_permission_error() {
        use std::sync::{Arc, Mutex};
        use tableray_domain::{
            BatchLimits, BatchSink, BoxFuture, BrowsePageResult, BrowseSpec, CancelDispatchOutcome,
            CapabilityMatrix, CreateTableDraft, DatabaseDriver, DatabaseEntry, DdlApplyOutcome,
            DialectTableMeta, DraftCreateColumn, DriverCancelHandle, DriverDescriptor,
            DriverSession, EngineError, EnvironmentTag, EphemeralCredential, ErrorCategory,
            ExecutionPhase, KnownEffect, MultiResultExecutionReport, NamedTypedValue,
            ObjectSummary, ProfileDraft, RowIdentity, SchemaNamespaceEntry, SessionConnectRequest,
            SessionGeneration, SessionPurpose, SqlStatementSpan, SshPolicy, StreamFinishSummary,
            TableEditCapability, TableKeyInfo, TableSchemaSnapshot, TlsPolicy, TransactionState,
            TypedValue, WriteApproval,
        };

        #[derive(Clone)]
        enum ExistsBehavior {
            Absent,
            Exists,
            PermissionDenied,
        }

        struct MockState {
            exists_behavior: ExistsBehavior,
            executed_sql: Vec<String>,
        }

        struct MockCancel;
        impl DriverCancelHandle for MockCancel {
            fn session_gen(&self) -> SessionGeneration {
                SessionGeneration(1)
            }
            fn backend_id(&self) -> String {
                "mock-create".to_owned()
            }
            fn cancel_in_flight<'a>(
                &'a self,
            ) -> BoxFuture<'a, Result<CancelDispatchOutcome, EngineError>> {
                Box::pin(async { Ok(CancelDispatchOutcome::AlreadyFinished) })
            }
        }

        struct MockDriver {
            state: Arc<Mutex<MockState>>,
        }

        struct MockSession {
            state: Arc<Mutex<MockState>>,
        }

        impl DatabaseDriver for MockDriver {
            fn descriptor(&self) -> DriverDescriptor {
                DriverDescriptor {
                    dialect: Dialect::MySql84,
                    driver_crate: "mock-create".to_owned(),
                    target_server_baseline: "mysql:8.4.4".to_owned(),
                }
            }
            fn connect<'a>(
                &'a self,
                _req: SessionConnectRequest,
                _session_gen: SessionGeneration,
            ) -> BoxFuture<'a, Result<Box<dyn DriverSession>, EngineError>> {
                let state = Arc::clone(&self.state);
                Box::pin(
                    async move { Ok(Box::new(MockSession { state }) as Box<dyn DriverSession>) },
                )
            }
        }

        impl DriverSession for MockSession {
            fn dialect(&self) -> Dialect {
                Dialect::MySql84
            }
            fn session_gen(&self) -> SessionGeneration {
                SessionGeneration(1)
            }
            fn purpose(&self) -> SessionPurpose {
                SessionPurpose::Apply
            }
            fn session_tz(&self) -> &str {
                "UTC"
            }
            fn backend_id(&self) -> String {
                "mock-create".to_owned()
            }
            fn transaction_state(&self) -> TransactionState {
                TransactionState::AutoCommit
            }
            fn current_database(&self) -> Option<String> {
                Some("sales_dev".to_owned())
            }
            fn current_search_path(&self) -> Option<String> {
                None
            }
            fn cancel_handle(&self) -> Arc<dyn DriverCancelHandle> {
                Arc::new(MockCancel)
            }
            fn inspect_capabilities<'a>(
                &'a mut self,
            ) -> BoxFuture<'a, Result<CapabilityMatrix, EngineError>> {
                Box::pin(async { unimplemented!() })
            }
            fn list_databases<'a>(
                &'a mut self,
            ) -> BoxFuture<'a, Result<Vec<DatabaseEntry>, EngineError>> {
                Box::pin(async { Ok(Vec::new()) })
            }
            fn list_schemas<'a>(
                &'a mut self,
                _database: &'a str,
            ) -> BoxFuture<'a, Result<Vec<SchemaNamespaceEntry>, EngineError>> {
                Box::pin(async { Ok(Vec::new()) })
            }
            fn list_objects<'a>(
                &'a mut self,
                _connection_id: &'a ConnectionId,
                _config_revision: u64,
                _database: &'a str,
                _schema: Option<&'a str>,
            ) -> BoxFuture<'a, Result<Vec<ObjectSummary>, EngineError>> {
                Box::pin(async { Ok(Vec::new()) })
            }
            fn describe_table_keys<'a>(
                &'a mut self,
                _target: &'a ObjectIdentity,
            ) -> BoxFuture<'a, Result<TableKeyInfo, EngineError>> {
                Box::pin(async { unimplemented!() })
            }
            fn describe_table_edit_capability<'a>(
                &'a mut self,
                _target: &'a ObjectIdentity,
            ) -> BoxFuture<'a, Result<TableEditCapability, EngineError>> {
                Box::pin(async { unimplemented!() })
            }
            fn table_exists<'a>(
                &'a mut self,
                _target: &'a ObjectIdentity,
            ) -> BoxFuture<'a, Result<bool, EngineError>> {
                let behavior = self.state.lock().unwrap().exists_behavior.clone();
                Box::pin(async move {
                    match behavior {
                        ExistsBehavior::Absent => Ok(false),
                        ExistsBehavior::Exists => Ok(true),
                        ExistsBehavior::PermissionDenied => Err(EngineError::new(
                            ErrorCategory::Permission,
                            ExecutionPhase::Execute,
                            KnownEffect::None,
                            false,
                            "SELECT command denied on information_schema.TABLES",
                            "请检查账号权限。",
                        )),
                    }
                })
            }
            fn capture_table_schema_snapshot<'a>(
                &'a mut self,
                target: &'a ObjectIdentity,
            ) -> BoxFuture<'a, Result<TableSchemaSnapshot, EngineError>> {
                let target = target.clone();
                Box::pin(async move {
                    Ok(TableSchemaSnapshot {
                        identity: target,
                        dialect: Dialect::MySql84,
                        dialect_version: "8.4.4".to_owned(),
                        captured_at: "2026-12-30T00:00:00Z".to_owned(),
                        snapshot_revision: 1,
                        schema_digest: "digest_after_create".to_owned(),
                        comment: Some("新建表测试".to_owned()),
                        table_meta: DialectTableMeta::MySql {
                            engine: Some("InnoDB".to_owned()),
                            charset: Some("utf8mb4".to_owned()),
                            collation: Some("utf8mb4_general_ci".to_owned()),
                            row_format: None,
                            auto_increment: None,
                            is_partitioned: false,
                        },
                        columns: Vec::new(),
                        indexes: Vec::new(),
                        foreign_keys: Vec::new(),
                        check_constraints: Vec::new(),
                        triggers: Vec::new(),
                        raw_ddl: "CREATE TABLE `sales_dev`.`test_table` ...".to_owned(),
                        uncovered_items: Vec::new(),
                    })
                })
            }
            fn execute_ddl_step<'a>(
                &'a mut self,
                sql: &'a str,
            ) -> BoxFuture<'a, Result<(), EngineError>> {
                self.state.lock().unwrap().executed_sql.push(sql.to_owned());
                Box::pin(async { Ok(()) })
            }
            fn browse_table<'a>(
                &'a mut self,
                _spec: &'a BrowseSpec,
                _key_info: &'a TableKeyInfo,
                _preview_threshold: usize,
            ) -> BoxFuture<'a, Result<BrowsePageResult, EngineError>> {
                Box::pin(async { unimplemented!() })
            }
            fn execute_statements_multi<'a>(
                &'a mut self,
                _statements: &'a [SqlStatementSpan],
                _row_cap: Option<u64>,
                _preview_threshold: usize,
            ) -> BoxFuture<'a, Result<MultiResultExecutionReport, EngineError>> {
                Box::pin(async { unimplemented!() })
            }
            fn commit_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<TransactionState, EngineError>> {
                Box::pin(async { Ok(TransactionState::AutoCommit) })
            }
            fn rollback_tx<'a>(
                &'a mut self,
            ) -> BoxFuture<'a, Result<TransactionState, EngineError>> {
                Box::pin(async { Ok(TransactionState::AutoCommit) })
            }
            fn execute_streaming<'a>(
                &'a mut self,
                _sql: &'a str,
                _limits: BatchLimits,
                _sink: &'a mut dyn BatchSink,
            ) -> BoxFuture<'a, Result<StreamFinishSummary, EngineError>> {
                Box::pin(async { unimplemented!() })
            }
            fn fetch_cell_full_value<'a>(
                &'a mut self,
                _row_id: &'a RowIdentity,
                _column_name: &'a str,
                _max_bytes: usize,
            ) -> BoxFuture<'a, Result<TypedValue, EngineError>> {
                Box::pin(async { unimplemented!() })
            }
            fn begin_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>> {
                Box::pin(async { Ok(()) })
            }
            fn lock_and_read_row_for_update<'a>(
                &'a mut self,
                _target: &'a ObjectIdentity,
                _row_identity: &'a RowIdentity,
                _columns_to_read: &'a [String],
            ) -> BoxFuture<'a, Result<Option<Vec<NamedTypedValue>>, EngineError>> {
                Box::pin(async { Ok(None) })
            }
            fn read_row_by_pk_readonly<'a>(
                &'a mut self,
                _target: &'a ObjectIdentity,
                _row_identity: &'a RowIdentity,
                _columns_to_read: &'a [String],
            ) -> BoxFuture<'a, Result<Option<Vec<NamedTypedValue>>, EngineError>> {
                Box::pin(async { Ok(None) })
            }
            fn execute_row_update<'a>(
                &'a mut self,
                _target: &'a ObjectIdentity,
                _row_identity: &'a RowIdentity,
                _changed_cells: &'a [NamedTypedValue],
            ) -> BoxFuture<'a, Result<u64, EngineError>> {
                Box::pin(async { Ok(0) })
            }
            fn execute_row_delete<'a>(
                &'a mut self,
                _target: &'a ObjectIdentity,
                _row_identity: &'a RowIdentity,
            ) -> BoxFuture<'a, Result<u64, EngineError>> {
                Box::pin(async { Ok(0) })
            }
            fn execute_row_insert<'a>(
                &'a mut self,
                _target: &'a ObjectIdentity,
                _cells: &'a [NamedTypedValue],
            ) -> BoxFuture<'a, Result<u64, EngineError>> {
                Box::pin(async { Ok(0) })
            }
            fn commit_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>> {
                Box::pin(async { Ok(()) })
            }
            fn rollback_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>> {
                Box::pin(async { Ok(()) })
            }
            fn probe_reusable<'a>(&'a mut self) -> BoxFuture<'a, bool> {
                Box::pin(async { true })
            }
            fn close(self: Box<Self>) -> BoxFuture<'static, Result<(), EngineError>> {
                Box::pin(async { Ok(()) })
            }
        }

        let tmp = tempfile::tempdir().unwrap();
        let state = Arc::new(Mutex::new(MockState {
            exists_behavior: ExistsBehavior::Absent,
            executed_sql: Vec::new(),
        }));
        let engine = crate::CoreEngineFacade::initialize_with_drivers(
            crate::CoreEngineConfig::with_data_dir(tmp.path().to_string_lossy().to_string()),
            vec![Arc::new(MockDriver {
                state: Arc::clone(&state),
            })],
        )
        .unwrap();

        let saved = engine
            .save_profile(ProfileDraft {
                connection_id: None,
                name: "test-conn".to_owned(),
                group_name: "test".to_owned(),
                environment_tag: EnvironmentTag::dev(),
                safety_profile: SafetyProfile::Standard,
                dialect: Dialect::MySql84,
                host: "127.0.0.1".to_owned(),
                port: 13306,
                username: "dev".to_owned(),
                default_database: Some("sales_dev".to_owned()),
                timezone_policy: None,
                tls_policy: TlsPolicy::Disabled,
                ssh_policy: SshPolicy::None,
                credential_ref: None,
            })
            .unwrap();

        let draft = CreateTableDraft {
            target: ObjectIdentity {
                connection_id: saved.profile.connection_id.clone(),
                config_revision: saved.profile.config_revision,
                account_context: "dev@127.0.0.1:13306".to_owned(),
                database: "sales_dev".to_owned(),
                schema: None,
                object_type: ObjectType::Table,
                object_name: "test_table".to_owned(),
            },
            dialect: Dialect::MySql84,
            comment: Some("新建表测试".to_owned()),
            engine: Some("InnoDB".to_owned()),
            charset: Some("utf8mb4".to_owned()),
            collation: Some("utf8mb4_general_ci".to_owned()),
            columns: vec![DraftCreateColumn {
                name: "id".to_owned(),
                data_type: "bigint".to_owned(),
                nullable: false,
                is_primary_key: true,
                auto_increment_or_identity: true,
                default_value: ColumnDefaultKind::None,
                comment: None,
            }],
        };

        let approval = || WriteApproval {
            expected_config_revision: saved.profile.config_revision,
            protected_confirmation_text: None,
            acknowledged_db_verifications: Vec::new(),
            risk_confirmed: true,
        };

        // 1. Table absent -> executes CREATE TABLE and succeeds
        let plan_ok = engine.prepare_create_table_plan(&draft).unwrap();
        let outcome = engine
            .apply_single_table_ddl_plan(&plan_ok.plan_id, approval(), EphemeralCredential::new(""))
            .await
            .expect("absent table should succeed");
        assert!(matches!(outcome, DdlApplyOutcome::Succeeded { .. }));
        assert_eq!(state.lock().unwrap().executed_sql.len(), 1);

        // 2. Table already exists -> returns Conflict without executing DDL
        state.lock().unwrap().exists_behavior = ExistsBehavior::Exists;
        let plan_dup = engine.prepare_create_table_plan(&draft).unwrap();
        let err_dup = engine
            .apply_single_table_ddl_plan(
                &plan_dup.plan_id,
                approval(),
                EphemeralCredential::new(""),
            )
            .await
            .expect_err("existing table must fail with Conflict");
        assert_eq!(err_dup.category, ErrorCategory::Conflict);
        assert_eq!(state.lock().unwrap().executed_sql.len(), 1);

        // 3. Genuine Permission error on catalog query -> propagates Permission without executing DDL
        state.lock().unwrap().exists_behavior = ExistsBehavior::PermissionDenied;
        let plan_perm = engine.prepare_create_table_plan(&draft).unwrap();
        let err_perm = engine
            .apply_single_table_ddl_plan(
                &plan_perm.plan_id,
                approval(),
                EphemeralCredential::new(""),
            )
            .await
            .expect_err("permission error must propagate");
        assert_eq!(err_perm.category, ErrorCategory::Permission);
        assert_eq!(state.lock().unwrap().executed_sql.len(), 1);
    }
}
