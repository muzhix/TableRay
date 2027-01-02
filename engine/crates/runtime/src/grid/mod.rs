pub(crate) mod apply;
pub(crate) mod compare;
pub(crate) mod plan;

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use tableray_domain::{
        BatchLimits, BatchSink, BoxFuture, BrowsePageResult, BrowseSpec, CancelDispatchOutcome,
        CapabilityLevel, CapabilityMatrix, ColumnEditInfo, ColumnEditMode, ColumnMeta,
        ConflictKind, ConnectionId, ConnectionProfile, DatabaseDriver, DatabaseEntry,
        DialectSyntax, DialectTableMeta, DriverCancelHandle, DriverDescriptor, DriverSession,
        EditDraftSubmission, EngineError, EngineKind, EnvironmentTag, EphemeralCredential,
        ErrorCategory, ExecutionPhase, KnownEffect, MultiResultExecutionReport, NamedTypedValue,
        ObjectIdentity, ObjectSummary, ObjectType, RowApplyOutcome, RowDeleteDraft, RowIdentity,
        RowUpdateDraft, SafetyProfile, SchemaNamespaceEntry, ServerFlavor, SessionConnectRequest,
        SessionGeneration, SessionPurpose, SqlLexerProfile, SqlStatementSpan, SshPolicy,
        StreamFinishSummary, SupportTier, TableEditCapability, TableKeyInfo, TlsPolicy,
        TransactionState, TypedValue, VerificationProbeVerdict, WriteApproval,
        compute_table_schema_digest, quote_mysql_ident, quote_sql_string,
    };

    use crate::{CoreEngineConfig, CoreEngineFacade};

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
        fn format_preview_literal(&self, value: &TypedValue) -> String {
            match value {
                TypedValue::Null => "NULL".to_owned(),
                TypedValue::EmptyString => "''".to_owned(),
                TypedValue::DbDefault => "DEFAULT".to_owned(),
                TypedValue::Int64(v) => v.to_string(),
                TypedValue::UInt64(v) => v.to_string(),
                TypedValue::Decimal { raw, .. } => raw.clone(),
                TypedValue::Text(s) => quote_sql_string(s),
                TypedValue::Temporal { raw, .. } => quote_sql_string(raw),
                TypedValue::Blob { .. } => "X''".to_owned(),
                TypedValue::Unknown { .. } => "/* unknown */".to_owned(),
                TypedValue::Unloaded { byte_len, .. } => format!("/* unloaded {byte_len} B */"),
            }
        }
        fn sample_preview_create_table_sql(&self) -> &'static str {
            "CREATE TABLE `orders` (`id` bigint NOT NULL);"
        }
    }

    #[derive(Clone, Copy)]
    enum CommitBehavior {
        Ok,
        DropBeforeCommit,
        DropAfterCommit,
    }

    struct InMemoryTableState {
        rows: HashMap<i64, HashMap<String, TypedValue>>,
        commit_behavior: CommitBehavior,
        rollback_count: u32,
        update_calls: u32,
    }

    struct MockEditDriver {
        state: Arc<Mutex<InMemoryTableState>>,
    }

    struct MockNoopCancel;
    impl DriverCancelHandle for MockNoopCancel {
        fn session_gen(&self) -> SessionGeneration {
            SessionGeneration(1)
        }
        fn backend_id(&self) -> String {
            "mock-edit".to_owned()
        }
        fn cancel_in_flight<'a>(
            &'a self,
        ) -> BoxFuture<'a, Result<CancelDispatchOutcome, EngineError>> {
            Box::pin(async { Ok(CancelDispatchOutcome::AlreadyFinished) })
        }
    }

    struct MockEditSession {
        state: Arc<Mutex<InMemoryTableState>>,
        pending_rows: Option<HashMap<i64, HashMap<String, TypedValue>>>,
    }

    impl DatabaseDriver for MockEditDriver {
        fn descriptor(&self) -> DriverDescriptor {
            DriverDescriptor {
                engine_kind: EngineKind::MySql,
                driver_crate: "mock-edit".to_owned(),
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
            Box::pin(async move {
                Ok(Box::new(MockEditSession {
                    state,
                    pending_rows: None,
                }) as Box<dyn DriverSession>)
            })
        }
    }

    impl DriverSession for MockEditSession {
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
            "mock".to_owned()
        }
        fn transaction_state(&self) -> TransactionState {
            TransactionState::AutoCommit
        }
        fn current_database(&self) -> Option<String> {
            Some("sales".to_owned())
        }
        fn current_search_path(&self) -> Option<String> {
            None
        }
        fn cancel_handle(&self) -> Arc<dyn DriverCancelHandle> {
            Arc::new(MockNoopCancel)
        }
        fn inspect_capabilities<'a>(
            &'a mut self,
        ) -> BoxFuture<'a, Result<CapabilityMatrix, EngineError>> {
            Box::pin(async {
                Ok(CapabilityMatrix {
                    engine_kind: EngineKind::MySql,
                    server_version: "8.4.4".to_owned(),
                    parsed_version: None,
                    server_flavor: ServerFlavor::MySqlOfficial,
                    support_tier: SupportTier::Tier1Verified,
                    baseline_verified: true,
                    features: Default::default(),
                    degraded_reasons: Vec::new(),
                    account_context: "mock@127.0.0.1".to_owned(),
                    safety_profile: SafetyProfile::Standard,
                    server_read_only_enforced: false,
                    browse_data: CapabilityLevel::ReadOnly,
                    execute_query: CapabilityLevel::Executable,
                    row_edit: CapabilityLevel::Executable,
                    single_table_ddl: CapabilityLevel::Executable,
                    cross_env_compare: CapabilityLevel::PlanOnly,
                    export_data: CapabilityLevel::Executable,
                    import_data: CapabilityLevel::Executable,
                })
            })
        }
        fn list_databases<'a>(
            &'a mut self,
        ) -> BoxFuture<'a, Result<Vec<DatabaseEntry>, EngineError>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn list_schemas<'a>(
            &'a mut self,
            _db: &'a str,
        ) -> BoxFuture<'a, Result<Vec<SchemaNamespaceEntry>, EngineError>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn list_objects<'a>(
            &'a mut self,
            _c: &'a ConnectionId,
            _r: u64,
            _d: &'a str,
            _s: Option<&'a str>,
        ) -> BoxFuture<'a, Result<Vec<ObjectSummary>, EngineError>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn describe_table_keys<'a>(
            &'a mut self,
            _t: &'a ObjectIdentity,
        ) -> BoxFuture<'a, Result<TableKeyInfo, EngineError>> {
            Box::pin(async {
                Ok(TableKeyInfo {
                    primary_key_columns: vec!["id".to_owned()],
                    columns: Vec::new(),
                    is_partitioned_parent: false,
                    is_foreign_table: false,
                })
            })
        }
        fn describe_table_edit_capability<'a>(
            &'a mut self,
            t: &'a ObjectIdentity,
        ) -> BoxFuture<'a, Result<TableEditCapability, EngineError>> {
            let cap = sample_capability(t);
            Box::pin(async move { Ok(cap) })
        }
        fn table_exists<'a>(
            &'a mut self,
            _t: &'a ObjectIdentity,
        ) -> BoxFuture<'a, Result<bool, EngineError>> {
            Box::pin(async { Ok(true) })
        }
        fn capture_table_schema_snapshot<'a>(
            &'a mut self,
            _t: &'a ObjectIdentity,
        ) -> BoxFuture<'a, Result<tableray_domain::TableSchemaSnapshot, EngineError>> {
            Box::pin(async {
                Err(EngineError::new(
                    ErrorCategory::Internal,
                    ExecutionPhase::Execute,
                    KnownEffect::None,
                    false,
                    "mock schema snapshot not implemented",
                    "n/a",
                ))
            })
        }
        fn execute_ddl_step<'a>(
            &'a mut self,
            _sql: &'a str,
        ) -> BoxFuture<'a, Result<(), EngineError>> {
            Box::pin(async { Ok(()) })
        }
        fn browse_table<'a>(
            &'a mut self,
            _s: &'a BrowseSpec,
            _k: &'a TableKeyInfo,
            _p: usize,
        ) -> BoxFuture<'a, Result<BrowsePageResult, EngineError>> {
            Box::pin(async {
                Err(EngineError::new(
                    ErrorCategory::Protocol,
                    ExecutionPhase::Execute,
                    KnownEffect::None,
                    false,
                    "unused",
                    "",
                ))
            })
        }
        fn execute_statements_multi<'a>(
            &'a mut self,
            _s: &'a [SqlStatementSpan],
            _r: Option<u64>,
            _p: usize,
        ) -> BoxFuture<'a, Result<MultiResultExecutionReport, EngineError>> {
            Box::pin(async {
                Err(EngineError::new(
                    ErrorCategory::Protocol,
                    ExecutionPhase::Execute,
                    KnownEffect::None,
                    false,
                    "unused",
                    "",
                ))
            })
        }
        fn commit_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<TransactionState, EngineError>> {
            Box::pin(async { Ok(TransactionState::AutoCommit) })
        }
        fn rollback_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<TransactionState, EngineError>> {
            Box::pin(async { Ok(TransactionState::AutoCommit) })
        }
        fn execute_streaming<'a>(
            &'a mut self,
            _sql: &'a str,
            _limits: BatchLimits,
            _sink: &'a mut dyn BatchSink,
        ) -> BoxFuture<'a, Result<StreamFinishSummary, EngineError>> {
            Box::pin(async {
                Ok(StreamFinishSummary {
                    total_rows: 0,
                    truncated: false,
                    cancelled: false,
                    protocol_dirty: false,
                })
            })
        }
        fn fetch_cell_full_value<'a>(
            &'a mut self,
            _r: &'a RowIdentity,
            _c: &'a str,
            _m: usize,
        ) -> BoxFuture<'a, Result<TypedValue, EngineError>> {
            Box::pin(async { Ok(TypedValue::Null) })
        }
        fn begin_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>> {
            let snapshot = self.state.lock().expect("lock").rows.clone();
            self.pending_rows = Some(snapshot);
            Box::pin(async { Ok(()) })
        }
        fn lock_and_read_row_for_update<'a>(
            &'a mut self,
            _target: &'a ObjectIdentity,
            row_identity: &'a RowIdentity,
            columns_to_read: &'a [String],
        ) -> BoxFuture<'a, Result<Option<Vec<NamedTypedValue>>, EngineError>> {
            let pk = match row_identity.pk_values[0].value {
                TypedValue::Int64(v) => v,
                _ => -1,
            };
            let result = self
                .pending_rows
                .as_ref()
                .and_then(|rows| rows.get(&pk))
                .map(|row| {
                    columns_to_read
                        .iter()
                        .map(|c| NamedTypedValue {
                            column_name: c.clone(),
                            value: row.get(c).cloned().unwrap_or(TypedValue::Null),
                        })
                        .collect()
                });
            Box::pin(async move { Ok(result) })
        }
        fn read_row_by_pk_readonly<'a>(
            &'a mut self,
            _target: &'a ObjectIdentity,
            row_identity: &'a RowIdentity,
            columns_to_read: &'a [String],
        ) -> BoxFuture<'a, Result<Option<Vec<NamedTypedValue>>, EngineError>> {
            let pk = match row_identity.pk_values[0].value {
                TypedValue::Int64(v) => v,
                _ => -1,
            };
            let guard = self.state.lock().expect("lock");
            let result = guard.rows.get(&pk).map(|row| {
                columns_to_read
                    .iter()
                    .map(|c| NamedTypedValue {
                        column_name: c.clone(),
                        value: row.get(c).cloned().unwrap_or(TypedValue::Null),
                    })
                    .collect()
            });
            Box::pin(async move { Ok(result) })
        }
        fn execute_row_update<'a>(
            &'a mut self,
            _target: &'a ObjectIdentity,
            row_identity: &'a RowIdentity,
            changed_cells: &'a [NamedTypedValue],
        ) -> BoxFuture<'a, Result<u64, EngineError>> {
            let pk = match row_identity.pk_values[0].value {
                TypedValue::Int64(v) => v,
                _ => -1,
            };
            self.state.lock().expect("lock").update_calls += 1;
            if let Some(rows) = self.pending_rows.as_mut()
                && let Some(row) = rows.get_mut(&pk)
            {
                for cell in changed_cells {
                    row.insert(cell.column_name.clone(), cell.value.clone());
                }
            }
            Box::pin(async { Ok(1) })
        }
        fn execute_row_delete<'a>(
            &'a mut self,
            _target: &'a ObjectIdentity,
            row_identity: &'a RowIdentity,
        ) -> BoxFuture<'a, Result<u64, EngineError>> {
            let pk = match row_identity.pk_values[0].value {
                TypedValue::Int64(v) => v,
                _ => -1,
            };
            if let Some(rows) = self.pending_rows.as_mut() {
                rows.remove(&pk);
            }
            Box::pin(async { Ok(1) })
        }
        fn execute_row_insert<'a>(
            &'a mut self,
            _target: &'a ObjectIdentity,
            _cells: &'a [NamedTypedValue],
        ) -> BoxFuture<'a, Result<u64, EngineError>> {
            Box::pin(async { Ok(1) })
        }
        fn commit_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>> {
            let mut guard = self.state.lock().expect("lock");
            match guard.commit_behavior {
                CommitBehavior::Ok => {
                    if let Some(next) = self.pending_rows.take() {
                        guard.rows = next;
                    }
                    Box::pin(async { Ok(()) })
                }
                CommitBehavior::DropBeforeCommit => {
                    self.pending_rows = None;
                    Box::pin(async {
                        Err(EngineError::new(
                            ErrorCategory::UnknownCommit,
                            ExecutionPhase::Commit,
                            KnownEffect::Unknown,
                            false,
                            "simulated TCP RST before forwarding COMMIT",
                            "probe verification",
                        ))
                    })
                }
                CommitBehavior::DropAfterCommit => {
                    if let Some(next) = self.pending_rows.take() {
                        guard.rows = next;
                    }
                    Box::pin(async {
                        Err(EngineError::new(
                            ErrorCategory::UnknownCommit,
                            ExecutionPhase::Commit,
                            KnownEffect::Unknown,
                            false,
                            "simulated TCP RST after COMMIT before OK ack",
                            "probe verification",
                        ))
                    })
                }
            }
        }
        fn rollback_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>> {
            self.pending_rows = None;
            self.state.lock().expect("lock").rollback_count += 1;
            Box::pin(async { Ok(()) })
        }
        fn probe_reusable<'a>(&'a mut self) -> BoxFuture<'a, bool> {
            Box::pin(async { true })
        }
        fn close(self: Box<Self>) -> BoxFuture<'static, Result<(), EngineError>> {
            Box::pin(async { Ok(()) })
        }
    }

    fn sample_profile() -> ConnectionProfile {
        ConnectionProfile {
            connection_id: ConnectionId("conn_m3".to_owned()),
            name: "Test MySQL".to_owned(),
            group_name: "Test".to_owned(),
            environment_tag: EnvironmentTag::test(),
            safety_profile: SafetyProfile::Standard,
            engine_kind: EngineKind::MySql,
            endpoint: tableray_domain::ConnectionEndpoint::Tcp {
                host: "127.0.0.1".to_owned(),
                port: 13306,
                username: "root".to_owned(),
                tls_policy: TlsPolicy::Disabled,
                ssh_policy: SshPolicy::None,
                credential_ref: None,
            },
            default_database: Some("sales".to_owned()),
            timezone_policy: None,
            config_revision: 1,
            updated_at: "2026-12-27T00:00:00Z".to_owned(),
        }
    }

    fn sample_target() -> ObjectIdentity {
        ObjectIdentity {
            connection_id: ConnectionId("conn_m3".to_owned()),
            config_revision: 1,
            account_context: "root@127.0.0.1".to_owned(),
            database: "sales".to_owned(),
            schema: None,
            object_type: ObjectType::Table,
            object_name: "orders".to_owned(),
        }
    }

    fn sample_capability(target: &ObjectIdentity) -> TableEditCapability {
        let columns = vec![
            ColumnEditInfo {
                meta: ColumnMeta {
                    ordinal: 0,
                    name: "id".to_owned(),
                    dialect_type: "bigint".to_owned(),
                    nullable: false,
                },
                is_primary_key: true,
                is_generated: false,
                is_auto_increment_or_identity: true,
                has_default: true,
                edit_mode: ColumnEditMode::ReadOnly {
                    reason: "PK".to_owned(),
                },
            },
            ColumnEditInfo {
                meta: ColumnMeta {
                    ordinal: 1,
                    name: "status".to_owned(),
                    dialect_type: "varchar(32)".to_owned(),
                    nullable: false,
                },
                is_primary_key: false,
                is_generated: false,
                is_auto_increment_or_identity: false,
                has_default: false,
                edit_mode: ColumnEditMode::Editable,
            },
            ColumnEditInfo {
                meta: ColumnMeta {
                    ordinal: 2,
                    name: "remark".to_owned(),
                    dialect_type: "varchar(255)".to_owned(),
                    nullable: true,
                },
                is_primary_key: false,
                is_generated: false,
                is_auto_increment_or_identity: false,
                has_default: false,
                edit_mode: ColumnEditMode::Editable,
            },
            ColumnEditInfo {
                meta: ColumnMeta {
                    ordinal: 3,
                    name: "payload_json".to_owned(),
                    dialect_type: "longtext".to_owned(),
                    nullable: true,
                },
                is_primary_key: false,
                is_generated: false,
                is_auto_increment_or_identity: false,
                has_default: false,
                edit_mode: ColumnEditMode::Editable,
            },
        ];
        let digest = compute_table_schema_digest(target, &["id".to_owned()], &columns);
        TableEditCapability {
            target: target.clone(),
            schema_digest: digest,
            editable: true,
            read_only_reason: None,
            primary_key_columns: vec!["id".to_owned()],
            columns,
        }
    }

    fn mk_row_id(target: &ObjectIdentity, id: i64) -> RowIdentity {
        RowIdentity {
            target: target.clone(),
            pk_values: vec![NamedTypedValue {
                column_name: "id".to_owned(),
                value: TypedValue::Int64(id),
            }],
        }
    }

    fn seed_state(behavior: CommitBehavior) -> Arc<Mutex<InMemoryTableState>> {
        let mut rows = HashMap::new();
        for (id, status, remark) in [
            (1001_i64, "pending", "init-1"),
            (1002_i64, "pending", "init-2"),
        ] {
            let mut r = HashMap::new();
            r.insert("id".to_owned(), TypedValue::Int64(id));
            r.insert("status".to_owned(), TypedValue::Text(status.to_owned()));
            r.insert("remark".to_owned(), TypedValue::Text(remark.to_owned()));
            r.insert(
                "payload_json".to_owned(),
                TypedValue::Text("{\"big\":true}".to_owned()),
            );
            rows.insert(id, r);
        }
        Arc::new(Mutex::new(InMemoryTableState {
            rows,
            commit_behavior: behavior,
            rollback_count: 0,
            update_calls: 0,
        }))
    }

    #[tokio::test]
    async fn adr0001_cross_column_conflict_and_deleted_row_rollback_entire_batch() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = seed_state(CommitBehavior::Ok);
        let driver = Arc::new(MockEditDriver {
            state: Arc::clone(&state),
        });
        let facade = CoreEngineFacade::initialize_with_spi_adapters(
            CoreEngineConfig::with_data_dir(dir.path()),
            vec![driver],
            vec![Arc::new(StubMySqlSyntax)],
            vec![],
            vec![],
            vec![],
            vec![],
        )
        .expect("init");
        let profile = sample_profile();
        let target = sample_target();
        let cap = sample_capability(&target);

        let submission = EditDraftSubmission {
            target: target.clone(),
            base_schema_digest: cap.schema_digest.clone(),
            inserts: Vec::new(),
            updates: vec![
                RowUpdateDraft {
                    row_identity: mk_row_id(&target, 1001),
                    loaded_original_cells: vec![
                        NamedTypedValue {
                            column_name: "status".to_owned(),
                            value: TypedValue::Text("pending".to_owned()),
                        },
                        NamedTypedValue {
                            column_name: "remark".to_owned(),
                            value: TypedValue::Text("init-1".to_owned()),
                        },
                        // Unloaded large column must be skipped cleanly!
                        NamedTypedValue {
                            column_name: "payload_json".to_owned(),
                            value: TypedValue::Unloaded {
                                byte_len: 9000,
                                preview: Some("{\"big...".to_owned()),
                            },
                        },
                    ],
                    changed_cells: vec![NamedTypedValue {
                        column_name: "remark".to_owned(),
                        value: TypedValue::Text("edited-1".to_owned()),
                    }],
                },
                RowUpdateDraft {
                    row_identity: mk_row_id(&target, 1002),
                    loaded_original_cells: vec![
                        NamedTypedValue {
                            column_name: "status".to_owned(),
                            value: TypedValue::Text("pending".to_owned()),
                        },
                        NamedTypedValue {
                            column_name: "remark".to_owned(),
                            value: TypedValue::Text("init-2".to_owned()),
                        },
                    ],
                    changed_cells: vec![NamedTypedValue {
                        column_name: "remark".to_owned(),
                        value: TypedValue::Text("edited-2".to_owned()),
                    }],
                },
            ],
            deletes: Vec::new(),
        };

        let plan = facade
            .prepare_row_changes_with_capability(&profile, &cap, submission)
            .expect("prepare");

        // Concurrent session cancels order 1001 (non-edited column `status` changed!)
        // and deletes order 1002!
        {
            let mut g = state.lock().expect("lock");
            g.rows.get_mut(&1001).unwrap().insert(
                "status".to_owned(),
                TypedValue::Text("cancelled".to_owned()),
            );
            g.rows.remove(&1002);
        }

        let outcome = facade
            .apply_row_changes_for_profile(
                &profile,
                &plan,
                "prepared",
                &WriteApproval {
                    expected_config_revision: 1,
                    protected_confirmation_text: None,
                    acknowledged_db_verifications: Vec::new(),
                    risk_confirmed: false,
                },
                EphemeralCredential::new("pw"),
            )
            .await
            .expect("apply returns conflict outcome");

        match outcome {
            RowApplyOutcome::Conflict { conflicts, .. } => {
                assert_eq!(conflicts.len(), 2);
                assert_eq!(conflicts[0].column_name, "status");
                assert_eq!(conflicts[0].kind, ConflictKind::ValueChanged);
                assert_eq!(
                    conflicts[0].current_value,
                    TypedValue::Text("cancelled".to_owned())
                );
                assert_eq!(conflicts[1].kind, ConflictKind::RowAlreadyDeleted);
            }
            other => panic!("expected Conflict, got {other:?}"),
        }

        let g = state.lock().expect("lock");
        assert_eq!(g.rollback_count, 1);
        assert_eq!(
            g.update_calls, 0,
            "no UPDATE must execute when verification fails"
        );
    }

    #[tokio::test]
    async fn adr0002_unknown_commit_blocks_same_table_and_probes_committed_vs_original() {
        for (behavior, expected_verdict) in [
            (
                CommitBehavior::DropAfterCommit,
                VerificationProbeVerdict::AllMatchedCommitted,
            ),
            (
                CommitBehavior::DropBeforeCommit,
                VerificationProbeVerdict::StillAtOriginal,
            ),
        ] {
            let dir = tempfile::tempdir().expect("tempdir");
            let state = seed_state(behavior);
            let driver = Arc::new(MockEditDriver {
                state: Arc::clone(&state),
            });
            let facade = CoreEngineFacade::initialize_with_spi_adapters(
                CoreEngineConfig::with_data_dir(dir.path()),
                vec![driver],
                vec![Arc::new(StubMySqlSyntax)],
                vec![],
                vec![],
                vec![],
                vec![],
            )
            .expect("init");
            let profile = sample_profile();
            let target = sample_target();
            let cap = sample_capability(&target);

            let submission = EditDraftSubmission {
                target: target.clone(),
                base_schema_digest: cap.schema_digest.clone(),
                inserts: Vec::new(),
                updates: vec![RowUpdateDraft {
                    row_identity: mk_row_id(&target, 1001),
                    loaded_original_cells: vec![
                        NamedTypedValue {
                            column_name: "status".to_owned(),
                            value: TypedValue::Text("pending".to_owned()),
                        },
                        NamedTypedValue {
                            column_name: "remark".to_owned(),
                            value: TypedValue::Text("init-1".to_owned()),
                        },
                    ],
                    changed_cells: vec![NamedTypedValue {
                        column_name: "remark".to_owned(),
                        value: TypedValue::Text("final-1".to_owned()),
                    }],
                }],
                deletes: vec![RowDeleteDraft {
                    row_identity: mk_row_id(&target, 1002),
                    loaded_original_cells: vec![NamedTypedValue {
                        column_name: "status".to_owned(),
                        value: TypedValue::Text("pending".to_owned()),
                    }],
                }],
            };

            let plan = facade
                .prepare_row_changes_with_capability(&profile, &cap, submission.clone())
                .expect("prepare");
            let outcome = facade
                .apply_row_changes_for_profile(
                    &profile,
                    &plan,
                    "prepared",
                    &WriteApproval {
                        expected_config_revision: 1,
                        protected_confirmation_text: None,
                        acknowledged_db_verifications: Vec::new(),
                        risk_confirmed: false,
                    },
                    EphemeralCredential::new("pw"),
                )
                .await
                .expect("pending verification");

            let verif_id = match outcome {
                RowApplyOutcome::PendingVerification {
                    verification_id, ..
                } => verification_id,
                other => panic!("expected PendingVerification, got {other:?}"),
            };

            // Object-level gate MUST hard-block new prepare on the same table!
            assert!(
                facade
                    .prepare_row_changes_with_capability(&profile, &cap, submission.clone())
                    .is_err()
            );

            // Readback probe accurately distinguishes committed vs unapplied!
            let probe = facade
                .probe_verification_for_profile(&profile, &verif_id, EphemeralCredential::new("pw"))
                .await
                .expect("probe");
            assert_eq!(probe.verdict, expected_verdict);

            // Clearing unlocks the table.
            facade
                .resolve_verification_by_readback(&verif_id, "verified")
                .expect("resolve");
            assert!(
                facade
                    .prepare_row_changes_with_capability(&profile, &cap, submission)
                    .is_ok()
            );
        }
    }

    #[test]
    fn preview_row_changes_is_stateless_and_matches_prepare_sql() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = seed_state(CommitBehavior::Ok);
        let driver = Arc::new(MockEditDriver { state });
        let facade = CoreEngineFacade::initialize_with_spi_adapters(
            CoreEngineConfig::with_data_dir(dir.path()),
            vec![driver],
            vec![Arc::new(StubMySqlSyntax)],
            vec![],
            vec![],
            vec![],
            vec![],
        )
        .expect("init");
        let profile = sample_profile();
        let target = sample_target();
        let cap = sample_capability(&target);
        let submission = EditDraftSubmission {
            target: target.clone(),
            base_schema_digest: cap.schema_digest.clone(),
            updates: vec![RowUpdateDraft {
                row_identity: mk_row_id(&target, 1001),
                loaded_original_cells: vec![
                    NamedTypedValue {
                        column_name: "status".to_owned(),
                        value: TypedValue::Text("pending".to_owned()),
                    },
                    NamedTypedValue {
                        column_name: "remark".to_owned(),
                        value: TypedValue::Text("init-1".to_owned()),
                    },
                ],
                changed_cells: vec![NamedTypedValue {
                    column_name: "status".to_owned(),
                    value: TypedValue::Text("paid".to_owned()),
                }],
            }],
            deletes: vec![],
            inserts: vec![],
        };

        let preview = facade
            .preview_row_changes_with_capability(&profile, &cap, submission.clone())
            .expect("preview");
        assert_eq!(preview.plan_id, "preview_only");
        assert_eq!(preview.update_count, 1);
        assert_eq!(preview.preview_sql.len(), 1);
        assert_eq!(preview.readable_preview_sql.len(), 1);
        assert!(preview.readable_preview_sql[0].contains("'paid'"));
        assert!(preview.readable_preview_sql[0].contains("1001"));
        assert!(
            facade
                .store
                .get_row_change_plan("preview_only")
                .expect("store query")
                .is_none()
        );

        let prepared = facade
            .prepare_row_changes_with_capability(&profile, &cap, submission)
            .expect("prepare");
        assert_eq!(preview.preview_sql, prepared.preview_sql);
        assert!(
            facade
                .store
                .get_row_change_plan(&prepared.plan_id)
                .expect("store query")
                .is_some()
        );
    }
}
