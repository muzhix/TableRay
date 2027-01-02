use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tableray_domain::{
    BatchFlow, BatchLimits, BatchSink, BoxFuture, BrowsePageResult, BrowseSpec,
    CancelDispatchOutcome, CapabilityMatrix, ColumnDefaultKind, ColumnEditInfo, ColumnEditMode,
    ColumnMeta, ColumnSchemaSpec, ConnectionEndpoint, ConnectionId, DatabaseDriver, DatabaseEntry,
    DialectColumnMeta, DialectTableMeta, DriverCancelHandle, DriverDescriptor, DriverSession,
    EngineError, EngineKind, EphemeralCredential, ErrorCategory, ExecutionPhase, FilterOperator,
    KnownEffect, MultiResultExecutionReport, NamedTypedValue, ObjectIdentity, ObjectSummary,
    ObjectType, PaginationStability, ResultSetSummary, RowIdentity, SafetyProfile,
    SchemaNamespaceEntry, SessionConnectRequest, SessionGeneration, SessionPurpose,
    SqlStatementSpan, StreamFinishSummary, TableEditCapability, TableKeyInfo, TableSchemaSnapshot,
    TlsPolicy, TransactionState, TypedBatch, TypedRow, TypedValue, compute_schema_snapshot_digest,
    compute_table_schema_digest, parse_server_version, quote_mysql_ident, quote_sql_string,
    validate_sql_identifier,
};
use tableray_transport::http::{
    ParsedHttpEndpoint, http_post, http_post_streaming, parse_http_endpoint,
};

use crate::decode::{decode_json_compact_row, parse_names_and_types, url_encode_component};

/// Pure-Rust ClickHouse HTTP/HTTPS driver (`ME2-08`).
#[derive(Debug, Default)]
pub struct ClickHouseDriver;

impl DatabaseDriver for ClickHouseDriver {
    fn descriptor(&self) -> DriverDescriptor {
        crate::descriptor()
    }

    fn connect<'a>(
        &'a self,
        req: SessionConnectRequest,
        session_gen: SessionGeneration,
    ) -> BoxFuture<'a, Result<Box<dyn DriverSession>, EngineError>> {
        Box::pin(async move {
            let session = ClickHouseSession::connect(req, session_gen).await?;
            Ok(Box::new(session) as Box<dyn DriverSession>)
        })
    }
}

/// Generation-bound ClickHouse cancellation handle issuing `KILL QUERY WHERE query_id = '...' SYNC`.
struct ClickHouseCancelHandle {
    session_gen: SessionGeneration,
    backend_id: String,
    endpoint: ParsedHttpEndpoint,
    username: Option<String>,
    credential: EphemeralCredential,
    tls_policy: TlsPolicy,
    active_query_id: Arc<Mutex<Option<String>>>,
}

impl DriverCancelHandle for ClickHouseCancelHandle {
    fn session_gen(&self) -> SessionGeneration {
        self.session_gen
    }

    fn backend_id(&self) -> String {
        self.backend_id.clone()
    }

    fn cancel_in_flight<'a>(&'a self) -> BoxFuture<'a, Result<CancelDispatchOutcome, EngineError>> {
        let query_id_opt = self.active_query_id.lock().ok().and_then(|g| g.clone());
        let endpoint = self.endpoint.clone();
        let username = self.username.clone();
        let credential = self.credential.clone();
        let tls_policy = self.tls_policy.clone();

        Box::pin(async move {
            let Some(query_id) = query_id_opt else {
                return Ok(CancelDispatchOutcome::AlreadyFinished);
            };
            let kill_sql = format!(
                "KILL QUERY WHERE query_id = {} SYNC",
                quote_sql_string(&query_id)
            );
            let mut headers = Vec::new();
            let user_ref = username.as_deref().unwrap_or("default");
            headers.push(("X-ClickHouse-User", user_ref));
            let key_val = credential.expose_secret();
            if !key_val.is_empty() {
                headers.push(("X-ClickHouse-Key", key_val));
            }
            let resp = http_post(
                &endpoint,
                "/?wait_end_of_query=1",
                &headers,
                kill_sql.as_bytes(),
                &tls_policy,
                Duration::from_secs(5),
            )
            .await?;
            if (200..300).contains(&resp.status_code) {
                Ok(CancelDispatchOutcome::Dispatched)
            } else {
                Err(map_clickhouse_http_error(
                    resp.status_code,
                    &resp.body_text(),
                    ExecutionPhase::Cancel,
                ))
            }
        })
    }
}

/// ClickHouse HTTP/HTTPS session with header-only auth, deterministic `query_id`, and streaming NDJSON.
pub struct ClickHouseSession {
    session_gen: SessionGeneration,
    purpose: SessionPurpose,
    backend_id: String,
    endpoint: ParsedHttpEndpoint,
    username: Option<String>,
    credential: EphemeralCredential,
    tls_policy: TlsPolicy,
    safety_profile: SafetyProfile,
    current_database: String,
    account_context: String,
    server_version: String,
    capability_matrix: CapabilityMatrix,
    active_query_id: Arc<Mutex<Option<String>>>,
    cancel_handle: Arc<ClickHouseCancelHandle>,
}

impl ClickHouseSession {
    pub async fn connect(
        req: SessionConnectRequest,
        session_gen: SessionGeneration,
    ) -> Result<Self, EngineError> {
        let ConnectionEndpoint::CloudHttp {
            endpoint_url,
            username,
            tls_policy,
            ..
        } = req.endpoint.clone()
        else {
            return Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                "ClickHouse 驱动仅支持 CloudHttp（HTTP/HTTPS）连接端点。",
                "请检查连接配置端点类型是否为 HTTP/HTTPS 端点。",
            ));
        };

        let endpoint = parse_http_endpoint(&endpoint_url, 8443, 8123)?;
        let current_database = req
            .database
            .filter(|d| !d.trim().is_empty())
            .unwrap_or_else(|| "default".to_owned());
        let account_context = req.endpoint.account_context();
        let active_query_id = Arc::new(Mutex::new(None));

        let mut headers = Vec::new();
        let user_ref = username.as_deref().unwrap_or("default");
        headers.push(("X-ClickHouse-User", user_ref));
        let key_val = req.credential.expose_secret();
        if !key_val.is_empty() {
            headers.push(("X-ClickHouse-Key", key_val));
        }

        let ro_param = if req.safety_profile == SafetyProfile::ReadOnlyGuard {
            "&readonly=1"
        } else {
            ""
        };
        let probe_path = format!(
            "/?database={}{ro_param}",
            url_encode_component(&current_database)
        );
        let resp = http_post(
            &endpoint,
            &probe_path,
            &headers,
            b"SELECT version() FORMAT TabSeparated",
            &tls_policy,
            Duration::from_secs(10),
        )
        .await?;
        if !(200..300).contains(&resp.status_code) {
            return Err(map_clickhouse_http_error(
                resp.status_code,
                &resp.body_text(),
                ExecutionPhase::Connect,
            ));
        }
        let server_version = resp.body_text().trim().to_owned();
        let parsed = parse_server_version(EngineKind::ClickHouse, &server_version);
        let capability_matrix = CapabilityMatrix::derive_from_probe(
            EngineKind::ClickHouse,
            server_version.clone(),
            parsed,
            account_context.clone(),
            req.safety_profile,
            req.safety_profile == SafetyProfile::ReadOnlyGuard,
            Vec::new(),
        );
        let backend_id = format!(
            "clickhouse:{}:{}:{}",
            endpoint.host, endpoint.port, session_gen.0
        );
        let cancel_handle = Arc::new(ClickHouseCancelHandle {
            session_gen,
            backend_id: backend_id.clone(),
            endpoint: endpoint.clone(),
            username: username.clone(),
            credential: req.credential.clone(),
            tls_policy: tls_policy.clone(),
            active_query_id: Arc::clone(&active_query_id),
        });

        Ok(Self {
            session_gen,
            purpose: req.purpose,
            backend_id,
            endpoint,
            username,
            credential: req.credential,
            tls_policy,
            safety_profile: req.safety_profile,
            current_database,
            account_context,
            server_version,
            capability_matrix,
            active_query_id,
            cancel_handle,
        })
    }

    fn build_query_path(&self, query_id: &str, database_override: Option<&str>) -> String {
        let db = database_override.unwrap_or(&self.current_database);
        let mut path = format!(
            "/?database={}&query_id={}",
            url_encode_component(db),
            url_encode_component(query_id)
        );
        if self.safety_profile == SafetyProfile::ReadOnlyGuard {
            path.push_str("&readonly=1");
        }
        path
    }

    async fn query_compact(
        &self,
        sql: &str,
        database_override: Option<&str>,
        preview_threshold: usize,
    ) -> Result<(Vec<ColumnMeta>, Vec<TypedRow>), EngineError> {
        let query_id = format!("tr-ch-{}", ulid::Ulid::new());
        if let Ok(mut g) = self.active_query_id.lock() {
            *g = Some(query_id.clone());
        }
        let body = append_compact_format(sql);
        let path = self.build_query_path(&query_id, database_override);
        let user_ref = self.username.as_deref().unwrap_or("default");
        let key_val = self.credential.expose_secret();
        let mut headers = vec![("X-ClickHouse-User", user_ref)];
        if !key_val.is_empty() {
            headers.push(("X-ClickHouse-Key", key_val));
        }

        let result = http_post_streaming(
            &self.endpoint,
            &path,
            &headers,
            body.as_bytes(),
            &self.tls_policy,
            Duration::from_secs(15),
        )
        .await;

        let (status, _, mut reader) = match result {
            Ok(v) => v,
            Err(e) => {
                self.clear_active_query_id();
                return Err(e);
            }
        };

        if !(200..300).contains(&status) {
            let err_body = reader.read_all_capped(16 * 1024).await.unwrap_or_default();
            self.clear_active_query_id();
            return Err(map_clickhouse_http_error(
                status,
                &String::from_utf8_lossy(&err_body),
                ExecutionPhase::Execute,
            ));
        }

        let Some(names_line) = reader.next_line().await? else {
            self.clear_active_query_id();
            return Ok((Vec::new(), Vec::new()));
        };
        let Some(types_line) = reader.next_line().await? else {
            self.clear_active_query_id();
            return Ok((Vec::new(), Vec::new()));
        };
        let columns = parse_names_and_types(&names_line, &types_line)?;
        let mut rows = Vec::new();
        while let Some(line) = reader.next_line().await? {
            if line.trim().is_empty() {
                continue;
            }
            rows.push(decode_json_compact_row(&line, &columns, preview_threshold)?);
        }
        self.clear_active_query_id();
        Ok((columns, rows))
    }

    fn clear_active_query_id(&self) {
        if let Ok(mut g) = self.active_query_id.lock() {
            *g = None;
        }
    }
}

fn append_compact_format(sql: &str) -> String {
    let trimmed = sql.trim().trim_end_matches(';').trim();
    let upper = trimmed.to_ascii_uppercase();
    if upper.contains(" FORMAT ") {
        trimmed.to_owned()
    } else if upper.starts_with("SELECT")
        || upper.starts_with("WITH")
        || upper.starts_with("SHOW")
        || upper.starts_with("DESCRIBE")
        || upper.starts_with("DESC ")
        || upper.starts_with("EXPLAIN")
    {
        format!("{trimmed} FORMAT JSONCompactEachRowWithNamesAndTypes")
    } else {
        trimmed.to_owned()
    }
}

fn map_clickhouse_http_error(status: u16, body: &str, phase: ExecutionPhase) -> EngineError {
    let trimmed = body.trim();
    let category = match status {
        401 => ErrorCategory::Auth,
        403 => ErrorCategory::Permission,
        _ if trimmed.contains("QUERY_WAS_CANCELLED") || trimmed.contains("Code: 394") => {
            ErrorCategory::Cancelled
        }
        _ if trimmed.contains("READONLY") || trimmed.contains("Code: 164") => {
            ErrorCategory::Permission
        }
        _ if trimmed.contains("SYNTAX_ERROR") || trimmed.contains("Code: 62") => {
            ErrorCategory::Syntax
        }
        _ => ErrorCategory::Protocol,
    };
    EngineError::new(
        category,
        phase,
        KnownEffect::None,
        false,
        format!("ClickHouse HTTP {status} 错误：{trimmed}"),
        "请检查 SQL 语法、权限或 ClickHouse 服务日志。",
    )
    .with_server_meta(Some(u32::from(status)), None, trimmed.to_owned())
}

fn olap_write_blocked_error(action: &str) -> EngineError {
    EngineError::new(
        ErrorCategory::Permission,
        ExecutionPhase::Prepare,
        KnownEffect::None,
        false,
        format!(
            "ClickHouse 为分析型列存引擎，禁止图形{action}（严禁隐式下发 ALTER UPDATE/DELETE mutation）。"
        ),
        "如需批量写入请使用 SQL 编辑器或标准数据导入通道。",
    )
}

impl DriverSession for ClickHouseSession {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::ClickHouse
    }

    fn session_gen(&self) -> SessionGeneration {
        self.session_gen
    }

    fn purpose(&self) -> SessionPurpose {
        self.purpose
    }

    fn session_tz(&self) -> &str {
        "UTC"
    }

    fn backend_id(&self) -> String {
        self.backend_id.clone()
    }

    fn transaction_state(&self) -> TransactionState {
        TransactionState::AutoCommit
    }

    fn current_database(&self) -> Option<String> {
        Some(self.current_database.clone())
    }

    fn current_search_path(&self) -> Option<String> {
        None
    }

    fn cancel_handle(&self) -> Arc<dyn DriverCancelHandle> {
        Arc::clone(&self.cancel_handle) as Arc<dyn DriverCancelHandle>
    }

    fn cached_capability_matrix(&self) -> Option<CapabilityMatrix> {
        Some(self.capability_matrix.clone())
    }

    fn inspect_capabilities<'a>(
        &'a mut self,
    ) -> BoxFuture<'a, Result<CapabilityMatrix, EngineError>> {
        let matrix = self.capability_matrix.clone();
        Box::pin(async move { Ok(matrix) })
    }

    fn list_databases<'a>(&'a mut self) -> BoxFuture<'a, Result<Vec<DatabaseEntry>, EngineError>> {
        Box::pin(async move {
            let (_, rows) = self
                .query_compact(
                    "SELECT name FROM system.databases ORDER BY name ASC",
                    None,
                    4096,
                )
                .await?;
            Ok(rows
                .into_iter()
                .filter_map(|r| match r.values.first() {
                    Some(TypedValue::Text(name)) => Some(DatabaseEntry {
                        is_system: matches!(
                            name.as_str(),
                            "system" | "information_schema" | "INFORMATION_SCHEMA"
                        ),
                        name: name.clone(),
                        accessible: true,
                    }),
                    _ => None,
                })
                .collect())
        })
    }

    fn list_schemas<'a>(
        &'a mut self,
        _database: &'a str,
    ) -> BoxFuture<'a, Result<Vec<SchemaNamespaceEntry>, EngineError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn list_objects<'a>(
        &'a mut self,
        connection_id: &'a ConnectionId,
        config_revision: u64,
        database: &'a str,
        _schema: Option<&'a str>,
    ) -> BoxFuture<'a, Result<Vec<ObjectSummary>, EngineError>> {
        let connection_id = connection_id.clone();
        let account_context = self.account_context.clone();
        let database = database.to_owned();
        Box::pin(async move {
            let sql = format!(
                "SELECT name, engine, total_rows, comment \
                 FROM system.tables WHERE database = {} ORDER BY name ASC",
                quote_sql_string(&database)
            );
            let (_, rows) = self.query_compact(&sql, Some(&database), 4096).await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                let Some(TypedValue::Text(name)) = row.values.first() else {
                    continue;
                };
                let engine = match row.values.get(1) {
                    Some(TypedValue::Text(e)) => e.as_str(),
                    _ => "",
                };
                let estimated_rows = match row.values.get(2) {
                    Some(TypedValue::UInt64(n)) => Some(*n),
                    Some(TypedValue::Int64(n)) => u64::try_from(*n).ok(),
                    _ => None,
                };
                let comment = match row.values.get(3) {
                    Some(TypedValue::Text(c)) if !c.is_empty() => Some(c.clone()),
                    _ => None,
                };
                let object_type = if engine.to_ascii_lowercase().contains("view") {
                    ObjectType::View
                } else {
                    ObjectType::Table
                };
                out.push(ObjectSummary {
                    identity: ObjectIdentity {
                        connection_id: connection_id.clone(),
                        config_revision,
                        account_context: account_context.clone(),
                        database: database.clone(),
                        schema: None,
                        object_type,
                        object_name: name.clone(),
                    },
                    estimated_rows,
                    comment,
                    is_accessible: true,
                });
            }
            Ok(out)
        })
    }

    fn describe_table_keys<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
    ) -> BoxFuture<'a, Result<TableKeyInfo, EngineError>> {
        let target = target.clone();
        Box::pin(async move {
            let sql = format!(
                "SELECT name, type, is_in_primary_key \
                 FROM system.columns WHERE database = {} AND table = {} ORDER BY position ASC",
                quote_sql_string(&target.database),
                quote_sql_string(&target.object_name)
            );
            let (_, rows) = self
                .query_compact(&sql, Some(&target.database), 4096)
                .await?;
            let mut pk_cols = Vec::new();
            let mut columns = Vec::new();
            for (idx, row) in rows.into_iter().enumerate() {
                let name = match row.values.first() {
                    Some(TypedValue::Text(s)) => s.clone(),
                    _ => continue,
                };
                let dialect_type = match row.values.get(1) {
                    Some(TypedValue::Text(s)) => s.clone(),
                    _ => "String".to_owned(),
                };
                let is_pk = matches!(
                    row.values.get(2),
                    Some(TypedValue::UInt64(1)) | Some(TypedValue::Int64(1))
                );
                if is_pk {
                    pk_cols.push(name.clone());
                }
                columns.push(ColumnMeta {
                    ordinal: u32::try_from(idx).unwrap_or(u32::MAX),
                    name,
                    nullable: dialect_type.starts_with("Nullable("),
                    dialect_type,
                });
            }
            Ok(TableKeyInfo {
                primary_key_columns: pk_cols,
                columns,
                is_partitioned_parent: false,
                is_foreign_table: false,
            })
        })
    }

    fn describe_table_edit_capability<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
    ) -> BoxFuture<'a, Result<TableEditCapability, EngineError>> {
        let target = target.clone();
        Box::pin(async move {
            let key_info = self.describe_table_keys(&target).await?;
            let reason =
                "ClickHouse 为 OLAP 列式分析引擎，按安全契约禁用图形行编辑（仅允许只读浏览与查询）。"
                    .to_owned();
            let columns: Vec<ColumnEditInfo> = key_info
                .columns
                .iter()
                .map(|c| ColumnEditInfo {
                    meta: c.clone(),
                    is_primary_key: key_info.primary_key_columns.contains(&c.name),
                    is_generated: false,
                    is_auto_increment_or_identity: false,
                    has_default: false,
                    edit_mode: ColumnEditMode::ReadOnly {
                        reason: reason.clone(),
                    },
                })
                .collect();
            let schema_digest =
                compute_table_schema_digest(&target, &key_info.primary_key_columns, &columns);
            Ok(TableEditCapability {
                target,
                schema_digest,
                editable: false,
                read_only_reason: Some(reason),
                primary_key_columns: key_info.primary_key_columns,
                columns,
            })
        })
    }

    fn table_exists<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
    ) -> BoxFuture<'a, Result<bool, EngineError>> {
        let target = target.clone();
        Box::pin(async move {
            let sql = format!(
                "SELECT count() FROM system.tables WHERE database = {} AND name = {}",
                quote_sql_string(&target.database),
                quote_sql_string(&target.object_name)
            );
            let (_, rows) = self
                .query_compact(&sql, Some(&target.database), 4096)
                .await?;
            let exists = rows
                .first()
                .and_then(|r| r.values.first())
                .is_some_and(|v| match v {
                    TypedValue::UInt64(n) => *n > 0,
                    TypedValue::Int64(n) => *n > 0,
                    _ => false,
                });
            Ok(exists)
        })
    }

    fn capture_table_schema_snapshot<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
    ) -> BoxFuture<'a, Result<TableSchemaSnapshot, EngineError>> {
        let target = target.clone();
        let server_version = self.server_version.clone();
        Box::pin(async move {
            let tbl_sql = format!(
                "SELECT engine, create_table_query, comment \
                 FROM system.tables WHERE database = {} AND name = {} LIMIT 1",
                quote_sql_string(&target.database),
                quote_sql_string(&target.object_name)
            );
            let (_, tbl_rows) = self
                .query_compact(&tbl_sql, Some(&target.database), 65_536)
                .await?;
            let (storage_engine, raw_ddl, comment) = if let Some(row) = tbl_rows.first() {
                let eng = match row.values.first() {
                    Some(TypedValue::Text(s)) => Some(s.clone()),
                    _ => None,
                };
                let ddl = match row.values.get(1) {
                    Some(TypedValue::Text(s)) => s.clone(),
                    _ => String::new(),
                };
                let cmt = match row.values.get(2) {
                    Some(TypedValue::Text(s)) if !s.is_empty() => Some(s.clone()),
                    _ => None,
                };
                (eng, ddl, cmt)
            } else {
                (None, String::new(), None)
            };

            let col_sql = format!(
                "SELECT name, type, default_kind, default_expression, is_in_primary_key, comment \
                 FROM system.columns WHERE database = {} AND table = {} ORDER BY position ASC",
                quote_sql_string(&target.database),
                quote_sql_string(&target.object_name)
            );
            let (_, col_rows) = self
                .query_compact(&col_sql, Some(&target.database), 4096)
                .await?;
            let mut columns = Vec::with_capacity(col_rows.len());
            for (idx, row) in col_rows.into_iter().enumerate() {
                let name = match row.values.first() {
                    Some(TypedValue::Text(s)) => s.clone(),
                    _ => continue,
                };
                let data_type = match row.values.get(1) {
                    Some(TypedValue::Text(s)) => s.clone(),
                    _ => "String".to_owned(),
                };
                let def_kind = match row.values.get(2) {
                    Some(TypedValue::Text(s)) => s.as_str(),
                    _ => "",
                };
                let def_expr = match row.values.get(3) {
                    Some(TypedValue::Text(s)) if !s.is_empty() => Some(s.clone()),
                    _ => None,
                };
                let is_pk = matches!(
                    row.values.get(4),
                    Some(TypedValue::UInt64(1)) | Some(TypedValue::Int64(1))
                );
                let col_comment = match row.values.get(5) {
                    Some(TypedValue::Text(s)) if !s.is_empty() => Some(s.clone()),
                    _ => None,
                };
                let is_gen = matches!(def_kind, "MATERIALIZED" | "ALIAS" | "EPHEMERAL");
                let default_value = if !is_gen {
                    def_expr
                        .clone()
                        .map(ColumnDefaultKind::Expression)
                        .unwrap_or(ColumnDefaultKind::None)
                } else {
                    ColumnDefaultKind::None
                };
                columns.push(ColumnSchemaSpec {
                    ordinal: u32::try_from(idx).unwrap_or(u32::MAX),
                    name,
                    nullable: data_type.starts_with("Nullable("),
                    data_type,
                    default_value,
                    is_primary_key: is_pk,
                    comment: col_comment,
                    dialect_meta: DialectColumnMeta::Generic {
                        extra: if def_kind.is_empty() {
                            None
                        } else {
                            Some(def_kind.to_owned())
                        },
                        generation_expression: if is_gen { def_expr } else { None },
                        generation_kind: if is_gen {
                            Some(def_kind.to_owned())
                        } else {
                            None
                        },
                    },
                });
            }

            let table_meta = DialectTableMeta::Generic {
                storage_engine,
                summary: None,
            };
            let schema_digest = compute_schema_snapshot_digest(
                &target,
                &columns,
                &[],
                &[],
                &[],
                comment.as_deref(),
                &table_meta,
            );
            Ok(TableSchemaSnapshot {
                identity: target,
                engine_kind: EngineKind::ClickHouse,
                server_version,
                snapshot_revision: 1,
                schema_digest,
                captured_at: "1970-01-01T00:00:00Z".to_owned(),
                comment,
                columns,
                indexes: Vec::new(),
                foreign_keys: Vec::new(),
                check_constraints: Vec::new(),
                triggers: Vec::new(),
                table_meta,
                raw_ddl,
                uncovered_items: Vec::new(),
            })
        })
    }

    fn execute_ddl_step<'a>(&'a mut self, _sql: &'a str) -> BoxFuture<'a, Result<(), EngineError>> {
        Box::pin(async { Err(olap_write_blocked_error("单表 DDL 直执")) })
    }

    fn browse_table<'a>(
        &'a mut self,
        spec: &'a BrowseSpec,
        key_info: &'a TableKeyInfo,
        preview_threshold: usize,
    ) -> BoxFuture<'a, Result<BrowsePageResult, EngineError>> {
        let spec = spec.clone();
        let key_info = key_info.clone();
        Box::pin(async move {
            validate_sql_identifier(&spec.target.database, "database")?;
            validate_sql_identifier(&spec.target.object_name, "table")?;
            let qualified = format!(
                "{}.{}",
                quote_mysql_ident(&spec.target.database),
                quote_mysql_ident(&spec.target.object_name)
            );
            let mut where_parts = Vec::new();
            for filter in &spec.filters {
                validate_sql_identifier(&filter.column_name, "column")?;
                let col = quote_mysql_ident(&filter.column_name);
                match filter.operator {
                    FilterOperator::IsNull => where_parts.push(format!("{col} IS NULL")),
                    FilterOperator::IsNotNull => where_parts.push(format!("{col} IS NOT NULL")),
                    op => {
                        let val_sql = match filter.value.as_ref() {
                            Some(TypedValue::Int64(v)) => v.to_string(),
                            Some(TypedValue::UInt64(v)) => v.to_string(),
                            Some(TypedValue::Decimal { raw, .. }) => raw.clone(),
                            Some(TypedValue::Text(s))
                            | Some(TypedValue::Temporal { raw: s, .. }) => quote_sql_string(s),
                            Some(TypedValue::EmptyString) => "''".to_owned(),
                            _ => "NULL".to_owned(),
                        };
                        let op_str = match op {
                            FilterOperator::Eq => "=",
                            FilterOperator::NotEq => "<>",
                            FilterOperator::Lt => "<",
                            FilterOperator::Lte => "<=",
                            FilterOperator::Gt => ">",
                            FilterOperator::Gte => ">=",
                            FilterOperator::Like => "LIKE",
                            FilterOperator::ILike => "ILIKE",
                            FilterOperator::IsNull | FilterOperator::IsNotNull => unreachable!(),
                        };
                        where_parts.push(format!("{col} {op_str} {val_sql}"));
                    }
                }
            }
            let mut sql = format!("SELECT * FROM {qualified}");
            if !where_parts.is_empty() {
                sql.push_str(" WHERE ");
                sql.push_str(&where_parts.join(" AND "));
            }
            if !spec.sorts.is_empty() {
                let mut orders = Vec::new();
                for s in &spec.sorts {
                    validate_sql_identifier(&s.column_name, "column")?;
                    let dir = if s.ascending { "ASC" } else { "DESC" };
                    orders.push(format!("{} {dir}", quote_mysql_ident(&s.column_name)));
                }
                sql.push_str(" ORDER BY ");
                sql.push_str(&orders.join(", "));
            }
            let page_size = u64::from(spec.page_size.clamp(1, 5_000));
            sql.push_str(&format!(
                " LIMIT {} OFFSET {}",
                page_size + 1,
                spec.page_offset
            ));

            let (cols, mut rows) = self
                .query_compact(&sql, Some(&spec.target.database), preview_threshold)
                .await?;
            let has_next = rows.len() as u64 > page_size;
            if has_next {
                rows.truncate(usize::try_from(page_size).unwrap_or(100));
            }
            Ok(BrowsePageResult {
                columns: if cols.is_empty() {
                    key_info.columns
                } else {
                    cols
                },
                rows,
                pk_columns: key_info.primary_key_columns,
                stability: PaginationStability::UnstableNoPrimaryKey {
                    notice: "ClickHouse 为列式分析表，翻页采用 LIMIT/OFFSET 且表数据只读。"
                        .to_owned(),
                },
                has_next,
                has_prev: spec.page_offset > 0,
                page_offset: spec.page_offset,
                session_tz: "UTC".to_owned(),
            })
        })
    }

    fn execute_statements_multi<'a>(
        &'a mut self,
        statements: &'a [SqlStatementSpan],
        row_cap: Option<u64>,
        preview_threshold: usize,
    ) -> BoxFuture<'a, Result<MultiResultExecutionReport, EngineError>> {
        let statements = statements.to_vec();
        Box::pin(async move {
            let started = Instant::now();
            let mut result_sets = Vec::new();
            for (idx, span) in statements.iter().enumerate() {
                if span.text.trim().is_empty() {
                    continue;
                }
                match self
                    .query_compact(&span.text, None, preview_threshold)
                    .await
                {
                    Ok((columns, mut rows)) => {
                        let truncated = row_cap.is_some_and(|cap| rows.len() as u64 > cap);
                        if let Some(cap) = row_cap
                            && rows.len() as u64 > cap
                        {
                            rows.truncate(usize::try_from(cap).unwrap_or(10_000));
                        }
                        result_sets.push(ResultSetSummary {
                            result_set_index: u32::try_from(result_sets.len()).unwrap_or(u32::MAX),
                            statement_index: u32::try_from(idx).unwrap_or(u32::MAX),
                            statement_start_line: span.start.line,
                            statement_start_col: span.start.column,
                            columns,
                            rows,
                            rows_affected: None,
                            truncated,
                            warnings: Vec::new(),
                        });
                    }
                    Err(err) => {
                        return Ok(MultiResultExecutionReport {
                            result_sets,
                            failed_statement_index: Some(u32::try_from(idx).unwrap_or(u32::MAX)),
                            failed_line: Some(span.start.line),
                            failed_column: Some(span.start.column),
                            error: Some(err),
                            transaction_state: TransactionState::AutoCommit,
                            current_database: Some(self.current_database.clone()),
                            current_search_path: None,
                            duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(0),
                            disconnected_unknown: false,
                            created_verification_id: None,
                        });
                    }
                }
            }
            Ok(MultiResultExecutionReport {
                result_sets,
                failed_statement_index: None,
                failed_line: None,
                failed_column: None,
                error: None,
                transaction_state: TransactionState::AutoCommit,
                current_database: Some(self.current_database.clone()),
                current_search_path: None,
                duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(0),
                disconnected_unknown: false,
                created_verification_id: None,
            })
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
        sql: &'a str,
        limits: BatchLimits,
        sink: &'a mut dyn BatchSink,
    ) -> BoxFuture<'a, Result<StreamFinishSummary, EngineError>> {
        let sql = sql.to_owned();
        Box::pin(async move {
            let query_id = format!("tr-ch-{}", ulid::Ulid::new());
            if let Ok(mut g) = self.active_query_id.lock() {
                *g = Some(query_id.clone());
            }
            let body = append_compact_format(&sql);
            let path = self.build_query_path(&query_id, None);
            let user_ref = self.username.as_deref().unwrap_or("default");
            let key_val = self.credential.expose_secret();
            let mut headers = vec![("X-ClickHouse-User", user_ref)];
            if !key_val.is_empty() {
                headers.push(("X-ClickHouse-Key", key_val));
            }

            let (status, _, mut reader) = match http_post_streaming(
                &self.endpoint,
                &path,
                &headers,
                body.as_bytes(),
                &self.tls_policy,
                Duration::from_secs(15),
            )
            .await
            {
                Ok(v) => v,
                Err(e) => {
                    self.clear_active_query_id();
                    return Err(e);
                }
            };
            if !(200..300).contains(&status) {
                let err_body = reader.read_all_capped(16 * 1024).await.unwrap_or_default();
                self.clear_active_query_id();
                return Err(map_clickhouse_http_error(
                    status,
                    &String::from_utf8_lossy(&err_body),
                    ExecutionPhase::Execute,
                ));
            }

            let Some(names_line) = reader.next_line().await? else {
                self.clear_active_query_id();
                return Ok(StreamFinishSummary {
                    total_rows: 0,
                    truncated: false,
                    cancelled: false,
                    protocol_dirty: false,
                });
            };
            let Some(types_line) = reader.next_line().await? else {
                self.clear_active_query_id();
                return Ok(StreamFinishSummary {
                    total_rows: 0,
                    truncated: false,
                    cancelled: false,
                    protocol_dirty: false,
                });
            };
            let columns = parse_names_and_types(&names_line, &types_line)?;

            let mut total_rows: u64 = 0;
            let mut batch_seq: u64 = 0;
            let mut current_rows: Vec<TypedRow> = Vec::with_capacity(limits.max_rows.min(512));
            let mut current_bytes: usize = 0;
            let mut truncated = false;
            let mut cancelled = false;

            while let Some(line) = reader.next_line().await? {
                if line.trim().is_empty() {
                    continue;
                }
                if let Some(cap) = limits.max_total_rows
                    && total_rows >= cap
                {
                    truncated = true;
                    break;
                }
                let row = decode_json_compact_row(&line, &columns, limits.preview_threshold_bytes)?;
                current_bytes = current_bytes.saturating_add(row.approx_byte_len());
                current_rows.push(row);
                total_rows += 1;

                if current_rows.len() >= limits.max_rows || current_bytes >= limits.max_bytes {
                    let batch = TypedBatch {
                        batch_seq,
                        columns: columns.clone(),
                        rows: std::mem::take(&mut current_rows),
                        approx_bytes: current_bytes as u64,
                        is_last: false,
                    };
                    batch_seq += 1;
                    current_bytes = 0;
                    match sink.send_batch(batch).await? {
                        BatchFlow::Continue => {}
                        BatchFlow::StopTruncated => {
                            truncated = true;
                            break;
                        }
                        BatchFlow::StopCancelled => {
                            cancelled = true;
                            break;
                        }
                    }
                }
            }

            if !cancelled {
                let final_batch = TypedBatch {
                    batch_seq,
                    columns,
                    rows: current_rows,
                    approx_bytes: current_bytes as u64,
                    is_last: true,
                };
                if matches!(
                    sink.send_batch(final_batch).await?,
                    BatchFlow::StopCancelled
                ) {
                    cancelled = true;
                }
            }
            self.clear_active_query_id();
            Ok(StreamFinishSummary {
                total_rows,
                truncated,
                cancelled,
                protocol_dirty: false,
            })
        })
    }

    fn fetch_cell_full_value<'a>(
        &'a mut self,
        _row_id: &'a RowIdentity,
        _column_name: &'a str,
        _max_bytes: usize,
    ) -> BoxFuture<'a, Result<TypedValue, EngineError>> {
        Box::pin(async {
            Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                "ClickHouse 表无强制唯一主键，暂不支持按主键回查单个大字段单元格。",
                "请在 SQL 编辑器中按业务过滤条件直接查询该列。",
            ))
        })
    }

    fn begin_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>> {
        Box::pin(async { Err(olap_write_blocked_error("行编辑事务")) })
    }

    fn lock_and_read_row_for_update<'a>(
        &'a mut self,
        _target: &'a ObjectIdentity,
        _row_identity: &'a RowIdentity,
        _columns_to_read: &'a [String],
    ) -> BoxFuture<'a, Result<Option<Vec<NamedTypedValue>>, EngineError>> {
        Box::pin(async { Err(olap_write_blocked_error("行锁定复核")) })
    }

    fn read_row_by_pk_readonly<'a>(
        &'a mut self,
        _target: &'a ObjectIdentity,
        _row_identity: &'a RowIdentity,
        _columns_to_read: &'a [String],
    ) -> BoxFuture<'a, Result<Option<Vec<NamedTypedValue>>, EngineError>> {
        Box::pin(async { Err(olap_write_blocked_error("主键核验")) })
    }

    fn execute_row_update<'a>(
        &'a mut self,
        _target: &'a ObjectIdentity,
        _row_identity: &'a RowIdentity,
        _changed_cells: &'a [NamedTypedValue],
    ) -> BoxFuture<'a, Result<u64, EngineError>> {
        Box::pin(async { Err(olap_write_blocked_error("行更新")) })
    }

    fn execute_row_delete<'a>(
        &'a mut self,
        _target: &'a ObjectIdentity,
        _row_identity: &'a RowIdentity,
    ) -> BoxFuture<'a, Result<u64, EngineError>> {
        Box::pin(async { Err(olap_write_blocked_error("行删除")) })
    }

    fn execute_row_insert<'a>(
        &'a mut self,
        _target: &'a ObjectIdentity,
        _cells: &'a [NamedTypedValue],
    ) -> BoxFuture<'a, Result<u64, EngineError>> {
        Box::pin(async { Err(olap_write_blocked_error("单行插入")) })
    }

    fn commit_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>> {
        Box::pin(async { Err(olap_write_blocked_error("行编辑提交")) })
    }

    fn rollback_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>> {
        Box::pin(async { Ok(()) })
    }

    fn probe_reusable<'a>(&'a mut self) -> BoxFuture<'a, bool> {
        Box::pin(async move { self.query_compact("SELECT 1", None, 4096).await.is_ok() })
    }

    fn close(self: Box<Self>) -> BoxFuture<'static, Result<(), EngineError>> {
        Box::pin(async { Ok(()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use tableray_domain::{CapabilityLevel, SupportTier};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    struct VecSink(Vec<TypedBatch>);
    impl BatchSink for VecSink {
        fn send_batch<'a>(
            &'a mut self,
            batch: TypedBatch,
        ) -> BoxFuture<'a, Result<BatchFlow, EngineError>> {
            self.0.push(batch);
            Box::pin(async { Ok(BatchFlow::Continue) })
        }
    }

    #[test]
    fn clickhouse_registration_is_internally_consistent() {
        assert_eq!(
            crate::registration().validate_consistency().expect("valid"),
            EngineKind::ClickHouse
        );
    }

    #[tokio::test]
    async fn clickhouse_uses_header_auth_readonly_guard_and_streams_batches() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let captured_requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let captured_clone = Arc::clone(&captured_requests);

        let srv = tokio::spawn(async move {
            // Serve 3 sequential HTTP requests: handshake version(), streaming query, KILL QUERY
            for req_idx in 0..3 {
                let (mut sock, _) = listener.accept().await.expect("accept");
                let mut collected = Vec::new();
                let mut tmp = [0u8; 4096];
                loop {
                    let n = sock.read(&mut tmp).await.expect("read");
                    if n == 0 {
                        break;
                    }
                    collected.extend_from_slice(&tmp[..n]);
                    let s = String::from_utf8_lossy(&collected);
                    if let Some((head, body)) = s.split_once("\r\n\r\n") {
                        let cl: usize = head
                            .lines()
                            .find_map(|l| {
                                l.split_once(':').and_then(|(k, v)| {
                                    k.eq_ignore_ascii_case("content-length")
                                        .then(|| v.trim().parse::<usize>().ok())
                                        .flatten()
                                })
                            })
                            .unwrap_or(0);
                        if body.len() >= cl {
                            break;
                        }
                    }
                }
                let req_str = String::from_utf8_lossy(&collected).into_owned();
                captured_clone.lock().unwrap().push(req_str);
                let resp: String = match req_idx {
                    0 => "HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n24.8.4.13\n".to_owned(),
                    1 => {
                        let chunks = [
                            "[\"id\",\"event_name\"]\n",
                            "[\"UInt64\",\"String\"]\n",
                            "[\"1\",\"signup\"]\n",
                            "[\"2\",\"purchase\"]\n",
                        ];
                        let mut out =
                            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_owned();
                        for c in chunks {
                            out.push_str(&format!("{:x}\r\n{c}\r\n", c.len()));
                        }
                        out.push_str("0\r\n\r\n");
                        out
                    }
                    _ => "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n".to_owned(),
                };
                sock.write_all(resp.as_bytes()).await.expect("write");
            }
        });

        let req = SessionConnectRequest {
            connection_id: ConnectionId("conn_ch".to_owned()),
            config_revision: 1,
            engine_kind: EngineKind::ClickHouse,
            endpoint: ConnectionEndpoint::CloudHttp {
                endpoint_url: format!("http://127.0.0.1:{port}"),
                username: Some("analyst".to_owned()),
                tls_policy: TlsPolicy::Disabled,
                credential_ref: None,
                extra_params: BTreeMap::new(),
            },
            credential: EphemeralCredential::new("super_secret_token".to_owned()),
            database: Some("analytics".to_owned()),
            schema: None,
            ssh_credential: None,
            safety_profile: SafetyProfile::ReadOnlyGuard,
            purpose: SessionPurpose::Query,
            timezone_policy: None,
        };

        let mut sess = ClickHouseSession::connect(req, SessionGeneration(1))
            .await
            .expect("connect");
        let caps = sess.inspect_capabilities().await.expect("caps");
        assert_eq!(caps.support_tier, SupportTier::Tier2CompatibleDegraded);
        assert_eq!(caps.row_edit, CapabilityLevel::ReadOnly);
        assert_eq!(caps.single_table_ddl, CapabilityLevel::PlanOnly);

        let mut sink = VecSink(Vec::new());
        let summary = sess
            .execute_streaming(
                "SELECT id, event_name FROM events",
                BatchLimits {
                    max_rows: 1,
                    max_bytes: 1024 * 1024,
                    max_total_rows: Some(10),
                    preview_threshold_bytes: 4096,
                },
                &mut sink,
            )
            .await
            .expect("stream");
        assert_eq!(summary.total_rows, 2);
        assert!(sink.0.len() >= 2);
        assert_eq!(sink.0[0].rows[0].values[0], TypedValue::UInt64(1));

        // Simulate active query_id cancellation dispatching KILL QUERY ... SYNC
        *sess.active_query_id.lock().unwrap() = Some("tr-ch-test-cancel".to_owned());
        let cancel_res = sess
            .cancel_handle()
            .cancel_in_flight()
            .await
            .expect("cancel");
        assert_eq!(cancel_res, CancelDispatchOutcome::Dispatched);

        srv.await.expect("srv");
        let reqs = captured_requests.lock().unwrap();
        // Credentials MUST be in X-ClickHouse-User / X-ClickHouse-Key headers and NEVER in URL query string!
        assert!(reqs[0].contains("X-ClickHouse-User: analyst"));
        assert!(reqs[0].contains("X-ClickHouse-Key: super_secret_token"));
        assert!(reqs[0].contains("readonly=1"));
        assert!(
            !reqs[0]
                .lines()
                .next()
                .unwrap()
                .contains("super_secret_token")
        );
        assert!(reqs[2].contains("KILL QUERY WHERE query_id = 'tr-ch-test-cancel' SYNC"));
    }
}
