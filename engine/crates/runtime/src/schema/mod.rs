pub(crate) mod apply;
pub(crate) mod compare;
pub(crate) mod migration;
pub(crate) mod plan;

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tableray_domain::{
        BatchLimits, BatchSink, BoxFuture, BrowsePageResult, BrowseSpec, CancelDispatchOutcome,
        CapabilityMatrix, ColumnDefaultKind, ColumnPosition, CompiledDdlSteps, ConnectionId,
        CreateTableDraft, DatabaseDriver, DatabaseEntry, DdlApplyOutcome, DdlExecutionEligibility,
        DdlPlanStep, DdlStepTargetKind, DialectDdlPlanner, DialectSyntax, DialectTableMeta,
        DraftAddColumn, DraftCreateColumn, DriverCancelHandle, DriverDescriptor, DriverSession,
        EngineError, EngineFeatureFlags, EngineKind, EnvironmentTag, EphemeralCredential,
        ErrorCategory, ExecutionPhase, KnownEffect, MultiResultExecutionReport, NamedTypedValue,
        ObjectIdentity, ObjectSummary, ObjectType, ProfileDraft, RowIdentity, SafetyProfile,
        SchemaNamespaceEntry, SchemaRiskLevel, ServerVersion, SessionConnectRequest,
        SessionGeneration, SessionPurpose, SqlLexerProfile, SqlStatementSpan, SshPolicy,
        StreamFinishSummary, TableEditCapability, TableKeyInfo, TableSchemaDraft,
        TableSchemaSnapshot, TlsPolicy, TransactionState, TypedValue, WriteApproval,
        parse_server_version, quote_mysql_ident,
    };

    use super::plan::{build_create_table_ddl_plan, build_single_table_ddl_plan};

    struct StubMySqlSyntax;
    impl DialectSyntax for StubMySqlSyntax {
        fn engine_kind(&self) -> EngineKind {
            EngineKind::MySql
        }
        fn default_port(&self) -> u16 {
            3306
        }
        fn uses_schema_namespace(&self) -> bool {
            false
        }
        fn default_schema_name(&self) -> Option<&'static str> {
            None
        }
        fn requires_reconnect_on_database_switch(&self) -> bool {
            false
        }
        fn quote_identifier(&self, ident: &str) -> String {
            quote_mysql_ident(ident)
        }
        fn qualify_object(&self, target: &ObjectIdentity) -> String {
            format!(
                "{}.{}",
                quote_mysql_ident(&target.database),
                quote_mysql_ident(&target.object_name)
            )
        }
        fn bind_placeholder(&self, _one_based_index: usize) -> String {
            "?".to_owned()
        }
        fn case_insensitive_like_op(&self) -> &'static str {
            "LIKE"
        }
        fn supports_drop_table_cascade(&self) -> bool {
            false
        }
        fn emit_empty_insert_sql(&self, qualified_table: &str) -> String {
            format!("INSERT INTO {qualified_table} () VALUES ();")
        }
        fn empty_table_meta_fallback(&self) -> DialectTableMeta {
            DialectTableMeta::MySql {
                engine: None,
                charset: None,
                collation: None,
                row_format: None,
                auto_increment: None,
                is_partitioned: false,
            }
        }
        fn lexer_profile(&self) -> SqlLexerProfile {
            SqlLexerProfile::mysql_default()
        }
        fn format_preview_literal(&self, _value: &TypedValue) -> String {
            "NULL".to_owned()
        }
        fn sample_preview_create_table_sql(&self) -> &'static str {
            "CREATE TABLE `orders` (`id` bigint);"
        }
    }

    struct StubMySqlPlanner;
    impl DialectDdlPlanner for StubMySqlPlanner {
        fn engine_kind(&self) -> EngineKind {
            EngineKind::MySql
        }
        fn supports_transactional_ddl(&self) -> bool {
            false
        }
        fn compile_alter_table_steps(
            &self,
            _snapshot: Option<&TableSchemaSnapshot>,
            draft: &TableSchemaDraft,
            _server_version: Option<&ServerVersion>,
            _features: Option<&EngineFeatureFlags>,
        ) -> Result<CompiledDdlSteps, EngineError> {
            let steps = draft
                .add_columns
                .iter()
                .enumerate()
                .map(|(i, col)| DdlPlanStep {
                    step_index: i as u32,
                    target_kind: DdlStepTargetKind::AddColumn,
                    target_name: col.name.clone(),
                    summary: format!("新增列 {}", col.name),
                    sql: format!(
                        "ALTER TABLE `{}`.`{}` ADD COLUMN `{}` {}",
                        draft.target.database, draft.target.object_name, col.name, col.data_type
                    ),
                    risk_level: SchemaRiskLevel::Low,
                    requires_confirmation: false,
                    requires_non_tx: false,
                    risk_reason: None,
                })
                .collect();
            Ok(CompiledDdlSteps {
                steps,
                post_apply_target: draft.target.clone(),
                transaction_notice: "MySQL DDL implicit commit".to_owned(),
                warnings: Vec::new(),
            })
        }
        fn compile_create_table_steps(
            &self,
            draft: &CreateTableDraft,
            _server_version: Option<&ServerVersion>,
            _features: Option<&EngineFeatureFlags>,
        ) -> Result<CompiledDdlSteps, EngineError> {
            Ok(CompiledDdlSteps {
                steps: vec![DdlPlanStep {
                    step_index: 0,
                    target_kind: DdlStepTargetKind::CreateTable,
                    target_name: draft.target.object_name.clone(),
                    summary: format!("新建表 {}", draft.target.object_name),
                    sql: format!(
                        "CREATE TABLE `{}`.`{}` (`id` bigint NOT NULL PRIMARY KEY)",
                        draft.target.database, draft.target.object_name
                    ),
                    risk_level: SchemaRiskLevel::Low,
                    requires_confirmation: false,
                    requires_non_tx: false,
                    risk_reason: None,
                }],
                post_apply_target: draft.target.clone(),
                transaction_notice: "MySQL DDL implicit commit".to_owned(),
                warnings: Vec::new(),
            })
        }
    }

    fn sample_target() -> ObjectIdentity {
        ObjectIdentity {
            connection_id: ConnectionId("conn_test".to_owned()),
            config_revision: 1,
            account_context: "dev".to_owned(),
            database: "sales_dev".to_owned(),
            schema: None,
            object_type: ObjectType::Table,
            object_name: "orders".to_owned(),
        }
    }

    #[test]
    fn read_only_guard_and_tier2_plan_only_mark_ddl_blocked_by_policy() {
        let draft = TableSchemaDraft {
            target: sample_target(),
            engine_kind: EngineKind::MySql,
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

        let ro_plan = build_single_table_ddl_plan(
            &StubMySqlPlanner,
            &draft,
            SafetyProfile::ReadOnlyGuard,
            None,
        )
        .expect("ro plan");
        assert_eq!(
            ro_plan.eligibility,
            DdlExecutionEligibility::BlockedByPolicy
        );

        // ADR-0014: Tier 2 (MySQL 5.7) caps single_table_ddl to PlanOnly -> BlockedByPolicy.
        let v57 = parse_server_version(EngineKind::MySql, "5.7.44").expect("5.7");
        let tier2_caps = CapabilityMatrix::derive_from_probe(
            EngineKind::MySql,
            "5.7.44".to_owned(),
            Some(v57),
            "dev@127.0.0.1".to_owned(),
            SafetyProfile::Standard,
            false,
            Vec::new(),
        );
        let t2_plan = build_single_table_ddl_plan(
            &StubMySqlPlanner,
            &draft,
            SafetyProfile::Standard,
            Some(&tier2_caps),
        )
        .expect("tier2 plan");
        assert_eq!(
            t2_plan.eligibility,
            DdlExecutionEligibility::BlockedByPolicy
        );
        assert!(!t2_plan.uncovered_warnings.is_empty());
    }

    #[test]
    fn create_table_plan_respects_tier2_plan_only_cap() {
        let draft = CreateTableDraft {
            target: sample_target(),
            engine_kind: EngineKind::MySql,
            comment: None,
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
                comment: None,
            }],
        };

        let std_plan =
            build_create_table_ddl_plan(&StubMySqlPlanner, &draft, SafetyProfile::Standard, None)
                .expect("std create");
        assert_eq!(std_plan.eligibility, DdlExecutionEligibility::DirectLowRisk);

        let v91 = parse_server_version(EngineKind::MySql, "9.1.0").expect("9.1");
        let tier2_caps = CapabilityMatrix::derive_from_probe(
            EngineKind::MySql,
            "9.1.0".to_owned(),
            Some(v91),
            "dev@127.0.0.1".to_owned(),
            SafetyProfile::Standard,
            false,
            Vec::new(),
        );
        let t2_plan = build_create_table_ddl_plan(
            &StubMySqlPlanner,
            &draft,
            SafetyProfile::Standard,
            Some(&tier2_caps),
        )
        .expect("tier2 create");
        assert_eq!(
            t2_plan.eligibility,
            DdlExecutionEligibility::BlockedByPolicy
        );
    }

    #[tokio::test]
    async fn create_table_apply_guard_distinguishes_absent_existing_permission_and_tier2_gate() {
        #[derive(Clone)]
        enum ExistsBehavior {
            Absent,
            Exists,
            PermissionDenied,
        }

        struct MockState {
            exists_behavior: ExistsBehavior,
            executed_sql: Vec<String>,
            cached_caps: Option<CapabilityMatrix>,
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
                    engine_kind: EngineKind::MySql,
                    driver_crate: "mock-create".to_owned(),
                    target_server_baseline: "mysql:8.4.4".to_owned(),
                    default_port: 3306,
                    uses_schema_namespace: false,
                    default_schema_name: None,
                    requires_reconnect_on_database_switch: false,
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
            fn engine_kind(&self) -> EngineKind {
                EngineKind::MySql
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
            fn cached_capability_matrix(&self) -> Option<CapabilityMatrix> {
                self.state.lock().unwrap().cached_caps.clone()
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
                        engine_kind: EngineKind::MySql,
                        server_version: "8.4.4".to_owned(),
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
            cached_caps: None,
        }));
        let engine = crate::CoreEngineFacade::initialize_with_spi_adapters(
            crate::CoreEngineConfig::with_data_dir(tmp.path().to_string_lossy().to_string()),
            vec![Arc::new(MockDriver {
                state: Arc::clone(&state),
            })],
            vec![Arc::new(StubMySqlSyntax)],
            vec![Arc::new(StubMySqlPlanner)],
            vec![],
            vec![],
            vec![],
        )
        .unwrap();

        let saved = engine
            .save_profile(ProfileDraft {
                connection_id: None,
                name: "test-conn".to_owned(),
                group_name: "test".to_owned(),
                environment_tag: EnvironmentTag::dev(),
                safety_profile: SafetyProfile::Standard,
                engine_kind: EngineKind::MySql,
                endpoint: tableray_domain::ConnectionEndpoint::Tcp {
                    host: "127.0.0.1".to_owned(),
                    port: 13306,
                    username: "dev".to_owned(),
                    tls_policy: TlsPolicy::Disabled,
                    ssh_policy: SshPolicy::None,
                    credential_ref: None,
                },
                default_database: Some("sales_dev".to_owned()),
                timezone_policy: None,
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
            engine_kind: EngineKind::MySql,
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
        let res_ok = engine
            .apply_single_table_ddl_plan(
                &plan_ok.plan_id,
                approval(),
                EphemeralCredential::new("pw"),
            )
            .await
            .unwrap();
        assert!(matches!(res_ok, DdlApplyOutcome::Succeeded { .. }));
        assert_eq!(state.lock().unwrap().executed_sql.len(), 1);

        // 2. Table already exists -> returns Conflict without executing DDL
        state.lock().unwrap().exists_behavior = ExistsBehavior::Exists;
        let plan_dup = engine.prepare_create_table_plan(&draft).unwrap();
        let err_dup = engine
            .apply_single_table_ddl_plan(
                &plan_dup.plan_id,
                approval(),
                EphemeralCredential::new("pw"),
            )
            .await
            .unwrap_err();
        assert_eq!(err_dup.category, ErrorCategory::Conflict);
        assert_eq!(state.lock().unwrap().executed_sql.len(), 1);

        // 3. Permission error -> propagated directly
        state.lock().unwrap().exists_behavior = ExistsBehavior::PermissionDenied;
        let plan_perm = engine.prepare_create_table_plan(&draft).unwrap();
        let err_perm = engine
            .apply_single_table_ddl_plan(
                &plan_perm.plan_id,
                approval(),
                EphemeralCredential::new("pw"),
            )
            .await
            .unwrap_err();
        assert_eq!(err_perm.category, ErrorCategory::Permission);

        // 4. ADR-0014 zero-roundtrip hard gate: Tier 2 cached CapabilityMatrix rejects apply_ddl
        let v57 = parse_server_version(EngineKind::MySql, "5.7.44").unwrap();
        state.lock().unwrap().exists_behavior = ExistsBehavior::Absent;
        state.lock().unwrap().cached_caps = Some(CapabilityMatrix::derive_from_probe(
            EngineKind::MySql,
            "5.7.44".to_owned(),
            Some(v57),
            "dev@127.0.0.1".to_owned(),
            SafetyProfile::Standard,
            false,
            Vec::new(),
        ));
        let plan_t2 = engine.prepare_create_table_plan(&draft).unwrap();
        let err_t2 = engine
            .apply_single_table_ddl_plan(
                &plan_t2.plan_id,
                approval(),
                EphemeralCredential::new("pw"),
            )
            .await
            .unwrap_err();
        assert_eq!(err_t2.category, ErrorCategory::Permission);
        assert_eq!(state.lock().unwrap().executed_sql.len(), 1);
    }
}
