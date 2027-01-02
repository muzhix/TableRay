use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OpenFlags};
use serde_json::{Value as JsonValue, json};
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
    compute_table_schema_digest, parse_server_version, quote_pg_ident, quote_sql_string,
    validate_sql_identifier,
};
use tableray_transport::http::{ParsedHttpEndpoint, http_post, parse_http_endpoint};

/// LibSQL / Turso driver supporting both `LocalFile` and `CloudHttp` (Hrana v2) endpoints (`ME2-05`).
#[derive(Debug, Default)]
pub struct LibSqlDriver;

impl DatabaseDriver for LibSqlDriver {
    fn descriptor(&self) -> DriverDescriptor {
        crate::descriptor()
    }

    fn connect<'a>(
        &'a self,
        req: SessionConnectRequest,
        session_gen: SessionGeneration,
    ) -> BoxFuture<'a, Result<Box<dyn DriverSession>, EngineError>> {
        Box::pin(async move {
            let sess = LibSqlSession::connect(req, session_gen).await?;
            Ok(Box::new(sess) as Box<dyn DriverSession>)
        })
    }
}

enum LibSqlBackend {
    LocalFile {
        conn: Arc<Mutex<Connection>>,
    },
    HranaHttp {
        endpoint: ParsedHttpEndpoint,
        token: EphemeralCredential,
        tls_policy: TlsPolicy,
    },
}

struct NoOpCancelHandle {
    session_gen: SessionGeneration,
    backend_id: String,
}

impl DriverCancelHandle for NoOpCancelHandle {
    fn session_gen(&self) -> SessionGeneration {
        self.session_gen
    }

    fn backend_id(&self) -> String {
        self.backend_id.clone()
    }

    fn cancel_in_flight<'a>(&'a self) -> BoxFuture<'a, Result<CancelDispatchOutcome, EngineError>> {
        Box::pin(async { Ok(CancelDispatchOutcome::Dispatched) })
    }
}

/// Dual-mode LibSQL session (local SQLite-compatible file OR remote Hrana v2 HTTP pipeline).
pub struct LibSqlSession {
    session_gen: SessionGeneration,
    purpose: SessionPurpose,
    backend_id: String,
    account_context: String,
    server_version: String,
    capability_matrix: CapabilityMatrix,
    backend: LibSqlBackend,
    cancel_handle: Arc<NoOpCancelHandle>,
}

impl LibSqlSession {
    pub async fn connect(
        req: SessionConnectRequest,
        session_gen: SessionGeneration,
    ) -> Result<Self, EngineError> {
        let account_context = req.endpoint.account_context();
        let safety_profile = req.safety_profile;
        let purpose = req.purpose;

        match req.endpoint {
            ConnectionEndpoint::LocalFile {
                file_path,
                open_read_only,
                create_if_missing,
                enable_foreign_keys,
                busy_timeout_ms,
            } => {
                let effective_ro = open_read_only || safety_profile == SafetyProfile::ReadOnlyGuard;
                let effective_create = create_if_missing && !effective_ro;
                let trimmed = file_path.trim().to_owned();
                if trimmed != ":memory:" && !Path::new(&trimmed).exists() && !effective_create {
                    return Err(EngineError::new(
                        ErrorCategory::Network,
                        ExecutionPhase::Connect,
                        KnownEffect::None,
                        false,
                        format!("LibSQL 本地数据库文件不存在：{trimmed}"),
                        "请检查文件路径或在连接配置中允许创建新文件。",
                    ));
                }
                let conn =
                    tokio::task::spawn_blocking(move || -> Result<Connection, EngineError> {
                        let c = if trimmed == ":memory:" {
                            Connection::open_in_memory()
                        } else {
                            let mut flags = OpenFlags::SQLITE_OPEN_NO_MUTEX;
                            if effective_ro {
                                flags |= OpenFlags::SQLITE_OPEN_READ_ONLY;
                            } else {
                                flags |= OpenFlags::SQLITE_OPEN_READ_WRITE;
                                if effective_create {
                                    flags |= OpenFlags::SQLITE_OPEN_CREATE;
                                }
                            }
                            Connection::open_with_flags(&trimmed, flags)
                        }
                        .map_err(|e| {
                            EngineError::new(
                                ErrorCategory::Network,
                                ExecutionPhase::Connect,
                                KnownEffect::None,
                                false,
                                format!("无法打开 LibSQL 本地文件：{e}"),
                                "请检查文件权限与格式。",
                            )
                        })?;
                        let _ = c.busy_timeout(Duration::from_millis(u64::from(
                            busy_timeout_ms.max(100),
                        )));
                        if effective_ro {
                            let _ = c.execute_batch("PRAGMA query_only = ON;");
                        }
                        let fk = if enable_foreign_keys { "ON" } else { "OFF" };
                        let _ = c.execute_batch(&format!("PRAGMA foreign_keys = {fk};"));
                        Ok(c)
                    })
                    .await
                    .map_err(|e| {
                        EngineError::new(
                            ErrorCategory::Internal,
                            ExecutionPhase::Connect,
                            KnownEffect::None,
                            false,
                            format!("打开 LibSQL 本地文件线程异常：{e}"),
                            "请重试连接。",
                        )
                    })??;

                let version = format!("libSQL-local/{}", rusqlite::version());
                let parsed = parse_server_version(EngineKind::LibSql, rusqlite::version());
                let matrix = CapabilityMatrix::derive_from_probe(
                    EngineKind::LibSql,
                    version.clone(),
                    parsed,
                    account_context.clone(),
                    safety_profile,
                    effective_ro,
                    Vec::new(),
                );
                let backend_id = format!("libsql:local:{}", session_gen.0);
                Ok(Self {
                    session_gen,
                    purpose,
                    backend_id: backend_id.clone(),
                    account_context,
                    server_version: version,
                    capability_matrix: matrix,
                    backend: LibSqlBackend::LocalFile {
                        conn: Arc::new(Mutex::new(conn)),
                    },
                    cancel_handle: Arc::new(NoOpCancelHandle {
                        session_gen,
                        backend_id,
                    }),
                })
            }
            ConnectionEndpoint::CloudHttp {
                endpoint_url,
                tls_policy,
                ..
            } => {
                let endpoint = parse_http_endpoint(&endpoint_url, 443, 8080)?;
                let (_, rows) = hrana_execute(
                    &endpoint,
                    &req.credential,
                    &tls_policy,
                    "SELECT sqlite_version()",
                    4096,
                )
                .await?;
                let raw_ver = rows
                    .first()
                    .and_then(|r| r.values.first())
                    .and_then(|v| match v {
                        TypedValue::Text(s) => Some(s.clone()),
                        _ => None,
                    })
                    .unwrap_or_else(|| "3.45.0".to_owned());
                let parsed = parse_server_version(EngineKind::LibSql, &raw_ver);
                let matrix = CapabilityMatrix::derive_from_probe(
                    EngineKind::LibSql,
                    format!("libSQL-hrana/{raw_ver}"),
                    parsed,
                    account_context.clone(),
                    safety_profile,
                    safety_profile == SafetyProfile::ReadOnlyGuard,
                    Vec::new(),
                );
                let backend_id = format!("libsql:hrana:{}:{}", endpoint.host, session_gen.0);
                Ok(Self {
                    session_gen,
                    purpose,
                    backend_id: backend_id.clone(),
                    account_context,
                    server_version: format!("libSQL-hrana/{raw_ver}"),
                    capability_matrix: matrix,
                    backend: LibSqlBackend::HranaHttp {
                        endpoint,
                        token: req.credential,
                        tls_policy,
                    },
                    cancel_handle: Arc::new(NoOpCancelHandle {
                        session_gen,
                        backend_id,
                    }),
                })
            }
            ConnectionEndpoint::Tcp { .. } => Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                "LibSQL 驱动支持本地文件（LocalFile）或 Turso / Hrana（CloudHttp）端点，不支持原生 TCP。",
                "请在连接配置中选择本地文件或远端 Hrana URL。",
            )),
        }
    }

    async fn exec_query(
        &self,
        sql: &str,
        preview_threshold: usize,
    ) -> Result<(Vec<ColumnMeta>, Vec<TypedRow>), EngineError> {
        match &self.backend {
            LibSqlBackend::HranaHttp {
                endpoint,
                token,
                tls_policy,
            } => hrana_execute(endpoint, token, tls_policy, sql, preview_threshold).await,
            LibSqlBackend::LocalFile { conn } => {
                let conn = Arc::clone(conn);
                let sql = sql.to_owned();
                tokio::task::spawn_blocking(move || {
                    let guard = conn.lock().map_err(|_| {
                        EngineError::new(
                            ErrorCategory::Internal,
                            ExecutionPhase::Execute,
                            KnownEffect::None,
                            false,
                            "LibSQL 本地会话锁异常。",
                            "请重新连接。",
                        )
                    })?;
                    let mut stmt = guard.prepare(&sql).map_err(|e| {
                        EngineError::new(
                            ErrorCategory::Syntax,
                            ExecutionPhase::Prepare,
                            KnownEffect::None,
                            false,
                            format!("LibSQL SQL 准备失败：{e}"),
                            "请检查 SQL 语法。",
                        )
                    })?;
                    let col_count = stmt.column_count();
                    if col_count == 0 {
                        stmt.execute([]).map_err(|e| {
                            EngineError::new(
                                ErrorCategory::Syntax,
                                ExecutionPhase::Execute,
                                KnownEffect::None,
                                false,
                                format!("LibSQL 执行失败：{e}"),
                                "请检查 SQL 语句。",
                            )
                        })?;
                        return Ok((Vec::new(), Vec::new()));
                    }
                    let cols: Vec<ColumnMeta> = (0..col_count)
                        .map(|i| ColumnMeta {
                            ordinal: u32::try_from(i).unwrap_or(u32::MAX),
                            name: stmt.column_name(i).unwrap_or("col").to_owned(),
                            dialect_type: "ANY".to_owned(),
                            nullable: true,
                        })
                        .collect();
                    let mut cursor = stmt.query([]).map_err(|e| {
                        EngineError::new(
                            ErrorCategory::Syntax,
                            ExecutionPhase::Execute,
                            KnownEffect::None,
                            false,
                            format!("LibSQL 查询失败：{e}"),
                            "请检查 SQL 语句。",
                        )
                    })?;
                    let mut rows = Vec::new();
                    while let Some(row) = cursor.next().map_err(|e| {
                        EngineError::new(
                            ErrorCategory::Protocol,
                            ExecutionPhase::Stream,
                            KnownEffect::None,
                            false,
                            format!("LibSQL 读取行失败：{e}"),
                            "请重试查询。",
                        )
                    })? {
                        let mut vals = Vec::with_capacity(col_count);
                        for i in 0..col_count {
                            let vr = row.get_ref(i).unwrap_or(rusqlite::types::ValueRef::Null);
                            vals.push(decode_rusqlite_ref(vr, preview_threshold));
                        }
                        rows.push(TypedRow { values: vals });
                    }
                    Ok((cols, rows))
                })
                .await
                .map_err(|e| {
                    EngineError::new(
                        ErrorCategory::Internal,
                        ExecutionPhase::Execute,
                        KnownEffect::None,
                        false,
                        format!("LibSQL 执行线程异常：{e}"),
                        "请重试查询。",
                    )
                })?
            }
        }
    }
}

fn decode_rusqlite_ref(val: rusqlite::types::ValueRef<'_>, preview_threshold: usize) -> TypedValue {
    match val {
        rusqlite::types::ValueRef::Null => TypedValue::Null,
        rusqlite::types::ValueRef::Integer(i) => TypedValue::Int64(i),
        rusqlite::types::ValueRef::Real(f) => {
            let raw = f.to_string();
            let scale = raw
                .split_once('.')
                .map_or(0, |(_, frac)| u8::try_from(frac.len()).unwrap_or(u8::MAX));
            TypedValue::Decimal { raw, scale }
        }
        rusqlite::types::ValueRef::Text(b) => match std::str::from_utf8(b) {
            Ok(s) => TypedValue::from_text_with_threshold(s.to_owned(), preview_threshold),
            Err(_) => TypedValue::Unknown {
                raw_bytes: b.to_vec(),
                dialect_type: "TEXT(non-utf8)".to_owned(),
            },
        },
        rusqlite::types::ValueRef::Blob(b) => TypedValue::Blob {
            bytes: b.to_vec(),
            total_len: b.len() as u64,
        },
    }
}

/// Executes a single SQL statement over Turso / `sqld` Hrana v2 HTTP `POST /v2/pipeline`.
async fn hrana_execute(
    endpoint: &ParsedHttpEndpoint,
    token: &EphemeralCredential,
    tls_policy: &TlsPolicy,
    sql: &str,
    preview_threshold: usize,
) -> Result<(Vec<ColumnMeta>, Vec<TypedRow>), EngineError> {
    let payload = json!({
        "requests": [
            { "type": "execute", "stmt": { "sql": sql } },
            { "type": "close" }
        ]
    });
    let body = serde_json::to_vec(&payload).map_err(|e| {
        EngineError::new(
            ErrorCategory::Internal,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!("序列化 Hrana v2 请求失败：{e}"),
            "请重试。",
        )
    })?;
    let auth_header = if token.expose_secret().is_empty() {
        None
    } else {
        Some(format!("Bearer {}", token.expose_secret()))
    };
    let mut headers: Vec<(&str, &str)> = vec![("Content-Type", "application/json")];
    if let Some(ref h) = auth_header {
        headers.push(("Authorization", h.as_str()));
    }
    let resp = http_post(
        endpoint,
        "/v2/pipeline",
        &headers,
        &body,
        tls_policy,
        Duration::from_secs(15),
    )
    .await?;

    if resp.status_code == 401 || resp.status_code == 403 {
        return Err(EngineError::new(
            ErrorCategory::Auth,
            ExecutionPhase::Execute,
            KnownEffect::None,
            false,
            format!("LibSQL Hrana 认证失败（HTTP {}）。", resp.status_code),
            "请检查 Turso / sqld Auth Token 是否有效或已过期。",
        ));
    }
    if !(200..300).contains(&resp.status_code) {
        return Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Execute,
            KnownEffect::None,
            false,
            format!(
                "LibSQL Hrana HTTP {} 错误：{}",
                resp.status_code,
                resp.body_text().trim()
            ),
            "请检查远端端点 URL 与 SQL 语法。",
        ));
    }

    let parsed: JsonValue = serde_json::from_slice(&resp.body).map_err(|e| {
        EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Stream,
            KnownEffect::None,
            false,
            format!("解析 Hrana v2 JSON 响应失败：{e}"),
            "请确认服务端支持 Hrana v2 HTTP pipeline。",
        )
    })?;

    let first = parsed
        .get("results")
        .and_then(JsonValue::as_array)
        .and_then(|arr| arr.first())
        .ok_or_else(|| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Stream,
                KnownEffect::None,
                false,
                "Hrana v2 响应缺少 results 数组。",
                "请检查服务端版本。",
            )
        })?;

    if first.get("type").and_then(JsonValue::as_str) == Some("error") {
        let msg = first
            .pointer("/error/message")
            .and_then(JsonValue::as_str)
            .unwrap_or("Hrana execution error");
        return Err(EngineError::new(
            ErrorCategory::Syntax,
            ExecutionPhase::Execute,
            KnownEffect::None,
            false,
            format!("LibSQL 执行失败：{msg}"),
            "请检查 SQL 语法或数据库权限。",
        ));
    }

    let result_obj = first.pointer("/response/result").ok_or_else(|| {
        EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Stream,
            KnownEffect::None,
            false,
            "Hrana v2 响应缺少 response.result 对象。",
            "请检查服务端版本。",
        )
    })?;

    let cols: Vec<ColumnMeta> = result_obj
        .get("cols")
        .and_then(JsonValue::as_array)
        .map(|arr| {
            arr.iter()
                .enumerate()
                .map(|(i, c)| ColumnMeta {
                    ordinal: u32::try_from(i).unwrap_or(u32::MAX),
                    name: c
                        .get("name")
                        .and_then(JsonValue::as_str)
                        .unwrap_or("col")
                        .to_owned(),
                    dialect_type: c
                        .get("decltype")
                        .and_then(JsonValue::as_str)
                        .unwrap_or("ANY")
                        .to_owned(),
                    nullable: true,
                })
                .collect()
        })
        .unwrap_or_default();

    let mut rows = Vec::new();
    if let Some(row_arr) = result_obj.get("rows").and_then(JsonValue::as_array) {
        for r in row_arr {
            if let Some(cells) = r.as_array() {
                let values = cells
                    .iter()
                    .map(|cell| decode_hrana_cell(cell, preview_threshold))
                    .collect();
                rows.push(TypedRow { values });
            }
        }
    }
    Ok((cols, rows))
}

fn decode_hrana_cell(cell: &JsonValue, preview_threshold: usize) -> TypedValue {
    let kind = cell
        .get("type")
        .and_then(JsonValue::as_str)
        .unwrap_or("null");
    match kind {
        "null" => TypedValue::Null,
        "integer" => cell
            .get("value")
            .and_then(JsonValue::as_str)
            .and_then(|s| s.parse::<i64>().ok())
            .map(TypedValue::Int64)
            .unwrap_or(TypedValue::Null),
        "float" => {
            let raw = cell
                .get("value")
                .map(ToString::to_string)
                .unwrap_or_else(|| "0".to_owned());
            let scale = raw
                .split_once('.')
                .map_or(0, |(_, frac)| u8::try_from(frac.len()).unwrap_or(u8::MAX));
            TypedValue::Decimal { raw, scale }
        }
        "text" => {
            let s = cell
                .get("value")
                .and_then(JsonValue::as_str)
                .unwrap_or("")
                .to_owned();
            TypedValue::from_text_with_threshold(s, preview_threshold)
        }
        "blob" => {
            let b64 = cell.get("base64").and_then(JsonValue::as_str).unwrap_or("");
            let bytes = b64.as_bytes().to_vec();
            TypedValue::Unknown {
                raw_bytes: bytes,
                dialect_type: "BLOB(base64)".to_owned(),
            }
        }
        _ => TypedValue::Null,
    }
}

fn remote_write_blocked(action: &str) -> EngineError {
    EngineError::new(
        ErrorCategory::Permission,
        ExecutionPhase::Prepare,
        KnownEffect::None,
        false,
        format!("LibSQL / Turso 阶段二兼容模式禁用了图形{action}（请在 SQL 编辑器执行受控语句）。"),
        "请使用 SQL 编辑器执行显式事务语句。",
    )
}

impl DriverSession for LibSqlSession {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::LibSql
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
        Some("main".to_owned())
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
        let m = self.capability_matrix.clone();
        Box::pin(async move { Ok(m) })
    }

    fn list_databases<'a>(&'a mut self) -> BoxFuture<'a, Result<Vec<DatabaseEntry>, EngineError>> {
        Box::pin(async {
            Ok(vec![DatabaseEntry {
                name: "main".to_owned(),
                is_system: false,
                accessible: true,
            }])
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
        let database = if database.trim().is_empty() {
            "main".to_owned()
        } else {
            database.to_owned()
        };
        Box::pin(async move {
            let (_, rows) = self
                .exec_query(
                    "SELECT name, type FROM sqlite_master WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' ORDER BY type ASC, name ASC",
                    4096,
                )
                .await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                let Some(TypedValue::Text(name)) = row.values.first() else {
                    continue;
                };
                let kind = match row.values.get(1) {
                    Some(TypedValue::Text(k)) if k.eq_ignore_ascii_case("view") => ObjectType::View,
                    _ => ObjectType::Table,
                };
                out.push(ObjectSummary {
                    identity: ObjectIdentity {
                        connection_id: connection_id.clone(),
                        config_revision,
                        account_context: account_context.clone(),
                        database: database.clone(),
                        schema: None,
                        object_type: kind,
                        object_name: name.clone(),
                    },
                    estimated_rows: None,
                    comment: None,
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
            validate_sql_identifier(&target.object_name, "table")?;
            let sql = format!("PRAGMA table_info({})", quote_pg_ident(&target.object_name));
            let (_, rows) = self.exec_query(&sql, 4096).await?;
            let mut pks = Vec::new();
            let mut cols = Vec::new();
            for (idx, row) in rows.into_iter().enumerate() {
                let name = match row.values.get(1) {
                    Some(TypedValue::Text(s)) => s.clone(),
                    _ => continue,
                };
                let dtype = match row.values.get(2) {
                    Some(TypedValue::Text(s)) => s.clone(),
                    _ => "ANY".to_owned(),
                };
                let not_null = matches!(row.values.get(3), Some(TypedValue::Int64(n)) if *n != 0);
                let pk_ord = match row.values.get(5) {
                    Some(TypedValue::Int64(n)) if *n > 0 => *n,
                    _ => 0,
                };
                if pk_ord > 0 {
                    pks.push((pk_ord, name.clone()));
                }
                cols.push(ColumnMeta {
                    ordinal: u32::try_from(idx).unwrap_or(u32::MAX),
                    name,
                    dialect_type: dtype,
                    nullable: !not_null && pk_ord == 0,
                });
            }
            pks.sort_by_key(|(o, _)| *o);
            Ok(TableKeyInfo {
                primary_key_columns: pks.into_iter().map(|(_, n)| n).collect(),
                columns: cols,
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
            let keys = self.describe_table_keys(&target).await?;
            let reason =
                "LibSQL / Turso 阶段二处于只读行浏览兼容模式（Tier 2），请在 SQL 编辑器执行受控写入。"
                    .to_owned();
            let columns: Vec<ColumnEditInfo> = keys
                .columns
                .iter()
                .map(|c| ColumnEditInfo {
                    meta: c.clone(),
                    is_primary_key: keys.primary_key_columns.contains(&c.name),
                    is_generated: false,
                    is_auto_increment_or_identity: false,
                    has_default: false,
                    edit_mode: ColumnEditMode::ReadOnly {
                        reason: reason.clone(),
                    },
                })
                .collect();
            let digest = compute_table_schema_digest(&target, &keys.primary_key_columns, &columns);
            Ok(TableEditCapability {
                target,
                schema_digest: digest,
                editable: false,
                read_only_reason: Some(reason),
                primary_key_columns: keys.primary_key_columns,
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
                "SELECT count(*) FROM sqlite_master WHERE type IN ('table', 'view') AND name = {}",
                quote_sql_string(&target.object_name)
            );
            let (_, rows) = self.exec_query(&sql, 4096).await?;
            Ok(rows
                .first()
                .and_then(|r| r.values.first())
                .is_some_and(|v| matches!(v, TypedValue::Int64(n) if *n > 0)))
        })
    }

    fn capture_table_schema_snapshot<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
    ) -> BoxFuture<'a, Result<TableSchemaSnapshot, EngineError>> {
        let target = target.clone();
        let server_version = self.server_version.clone();
        Box::pin(async move {
            let keys = self.describe_table_keys(&target).await?;
            let ddl_sql = format!(
                "SELECT sql FROM sqlite_master WHERE name = {} AND type IN ('table', 'view') LIMIT 1",
                quote_sql_string(&target.object_name)
            );
            let (_, ddl_rows) = self.exec_query(&ddl_sql, 65_536).await?;
            let raw_ddl = ddl_rows
                .first()
                .and_then(|r| r.values.first())
                .and_then(|v| match v {
                    TypedValue::Text(s) => Some(s.clone()),
                    _ => None,
                })
                .unwrap_or_default();

            let columns: Vec<ColumnSchemaSpec> = keys
                .columns
                .iter()
                .map(|c| ColumnSchemaSpec {
                    ordinal: c.ordinal,
                    name: c.name.clone(),
                    data_type: c.dialect_type.clone(),
                    nullable: c.nullable,
                    default_value: ColumnDefaultKind::None,
                    is_primary_key: keys.primary_key_columns.contains(&c.name),
                    comment: None,
                    dialect_meta: DialectColumnMeta::Generic {
                        extra: None,
                        generation_expression: None,
                        generation_kind: None,
                    },
                })
                .collect();
            let table_meta = DialectTableMeta::Generic {
                storage_engine: Some("libSQL".to_owned()),
                summary: None,
            };
            let schema_digest =
                compute_schema_snapshot_digest(&target, &columns, &[], &[], &[], None, &table_meta);
            Ok(TableSchemaSnapshot {
                identity: target,
                engine_kind: EngineKind::LibSql,
                server_version,
                snapshot_revision: 1,
                schema_digest,
                captured_at: "1970-01-01T00:00:00Z".to_owned(),
                comment: None,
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
        Box::pin(async { Err(remote_write_blocked("单表 DDL 直执")) })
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
            validate_sql_identifier(&spec.target.object_name, "table")?;
            let tbl = quote_pg_ident(&spec.target.object_name);
            let mut where_parts = Vec::new();
            for f in &spec.filters {
                validate_sql_identifier(&f.column_name, "column")?;
                let col = quote_pg_ident(&f.column_name);
                match f.operator {
                    FilterOperator::IsNull => where_parts.push(format!("{col} IS NULL")),
                    FilterOperator::IsNotNull => where_parts.push(format!("{col} IS NOT NULL")),
                    op => {
                        let val_sql = match f.value.as_ref() {
                            Some(TypedValue::Int64(v)) => v.to_string(),
                            Some(TypedValue::Text(s)) => quote_sql_string(s),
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
                            FilterOperator::Like | FilterOperator::ILike => "LIKE",
                            FilterOperator::IsNull | FilterOperator::IsNotNull => unreachable!(),
                        };
                        where_parts.push(format!("{col} {op_str} {val_sql}"));
                    }
                }
            }
            let mut sql = format!("SELECT * FROM {tbl}");
            if !where_parts.is_empty() {
                sql.push_str(" WHERE ");
                sql.push_str(&where_parts.join(" AND "));
            }
            let page_size = u64::from(spec.page_size.clamp(1, 5_000));
            sql.push_str(&format!(
                " LIMIT {} OFFSET {}",
                page_size + 1,
                spec.page_offset
            ));
            let (cols, mut rows) = self.exec_query(&sql, preview_threshold).await?;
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
                pk_columns: key_info.primary_key_columns.clone(),
                stability: if key_info.primary_key_columns.is_empty() {
                    PaginationStability::UnstableNoPrimaryKey {
                        notice: "当前 LibSQL 表无显式主键，采用 OFFSET 翻页。".to_owned(),
                    }
                } else {
                    PaginationStability::StablePrimaryKey {
                        pk_columns: key_info.primary_key_columns,
                    }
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
                match self.exec_query(&span.text, preview_threshold).await {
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
                            current_database: Some("main".to_owned()),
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
                current_database: Some("main".to_owned()),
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
            let (columns, mut rows) = self
                .exec_query(&sql, limits.preview_threshold_bytes)
                .await?;
            let mut truncated = false;
            if let Some(cap) = limits.max_total_rows
                && rows.len() as u64 > cap
            {
                rows.truncate(usize::try_from(cap).unwrap_or(10_000));
                truncated = true;
            }
            let total_rows = rows.len() as u64;
            let approx_bytes: u64 = rows.iter().map(|r| r.approx_byte_len() as u64).sum();
            let flow = sink
                .send_batch(TypedBatch {
                    batch_seq: 0,
                    columns,
                    rows,
                    approx_bytes,
                    is_last: true,
                })
                .await?;
            Ok(StreamFinishSummary {
                total_rows,
                truncated: truncated || matches!(flow, BatchFlow::StopTruncated),
                cancelled: matches!(flow, BatchFlow::StopCancelled),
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
        Box::pin(async { Err(remote_write_blocked("单格按主键回查")) })
    }

    fn begin_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>> {
        Box::pin(async { Err(remote_write_blocked("行编辑事务")) })
    }

    fn lock_and_read_row_for_update<'a>(
        &'a mut self,
        _target: &'a ObjectIdentity,
        _row_identity: &'a RowIdentity,
        _columns_to_read: &'a [String],
    ) -> BoxFuture<'a, Result<Option<Vec<NamedTypedValue>>, EngineError>> {
        Box::pin(async { Err(remote_write_blocked("行锁定复核")) })
    }

    fn read_row_by_pk_readonly<'a>(
        &'a mut self,
        _target: &'a ObjectIdentity,
        _row_identity: &'a RowIdentity,
        _columns_to_read: &'a [String],
    ) -> BoxFuture<'a, Result<Option<Vec<NamedTypedValue>>, EngineError>> {
        Box::pin(async { Err(remote_write_blocked("主键只读核验")) })
    }

    fn execute_row_update<'a>(
        &'a mut self,
        _target: &'a ObjectIdentity,
        _row_identity: &'a RowIdentity,
        _changed_cells: &'a [NamedTypedValue],
    ) -> BoxFuture<'a, Result<u64, EngineError>> {
        Box::pin(async { Err(remote_write_blocked("行更新")) })
    }

    fn execute_row_delete<'a>(
        &'a mut self,
        _target: &'a ObjectIdentity,
        _row_identity: &'a RowIdentity,
    ) -> BoxFuture<'a, Result<u64, EngineError>> {
        Box::pin(async { Err(remote_write_blocked("行删除")) })
    }

    fn execute_row_insert<'a>(
        &'a mut self,
        _target: &'a ObjectIdentity,
        _cells: &'a [NamedTypedValue],
    ) -> BoxFuture<'a, Result<u64, EngineError>> {
        Box::pin(async { Err(remote_write_blocked("单行插入")) })
    }

    fn commit_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>> {
        Box::pin(async { Err(remote_write_blocked("行编辑提交")) })
    }

    fn rollback_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>> {
        Box::pin(async { Ok(()) })
    }

    fn probe_reusable<'a>(&'a mut self) -> BoxFuture<'a, bool> {
        Box::pin(async move { self.exec_query("SELECT 1", 4096).await.is_ok() })
    }

    fn close(self: Box<Self>) -> BoxFuture<'static, Result<(), EngineError>> {
        Box::pin(async { Ok(()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use tableray_domain::{CapabilityLevel, ExecScope, SupportTier, split_sql_statements};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn libsql_registration_is_internally_consistent() {
        assert_eq!(
            crate::registration().validate_consistency().expect("valid"),
            EngineKind::LibSql
        );
    }

    #[tokio::test]
    async fn libsql_local_file_mode_executes_queries_and_lists_objects() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db = dir.path().join("local.libsql");
        let req = SessionConnectRequest {
            connection_id: ConnectionId("conn_libsql_local".to_owned()),
            config_revision: 1,
            engine_kind: EngineKind::LibSql,
            endpoint: ConnectionEndpoint::LocalFile {
                file_path: db.to_string_lossy().into_owned(),
                open_read_only: false,
                create_if_missing: true,
                enable_foreign_keys: true,
                busy_timeout_ms: 5_000,
            },
            credential: EphemeralCredential::new(String::new()),
            database: Some("main".to_owned()),
            schema: None,
            ssh_credential: None,
            safety_profile: SafetyProfile::Standard,
            purpose: SessionPurpose::Query,
            timezone_policy: None,
        };
        let mut sess = LibSqlSession::connect(req, SessionGeneration(1))
            .await
            .expect("connect");
        let spans = split_sql_statements(
            EngineKind::LibSql,
            "CREATE TABLE docs (id INTEGER PRIMARY KEY, body TEXT); INSERT INTO docs VALUES (1, 'turso'); SELECT id, body FROM docs;",
            ExecScope::AllStatements,
        )
        .expect("split");
        let report = sess
            .execute_statements_multi(&spans, Some(100), 4096)
            .await
            .expect("exec");
        assert!(report.error.is_none());
        assert_eq!(
            report.result_sets[2].rows[0].values[1],
            TypedValue::Text("turso".to_owned())
        );
        let objs = sess
            .list_objects(
                &ConnectionId("conn_libsql_local".to_owned()),
                1,
                "main",
                None,
            )
            .await
            .expect("objs");
        assert_eq!(objs.len(), 1);
    }

    #[tokio::test]
    async fn libsql_hrana_http_mode_sends_bearer_token_and_enforces_readonly_row_edit() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let captured = Arc::new(Mutex::new(Vec::<String>::new()));
        let captured_clone = Arc::clone(&captured);

        let srv = tokio::spawn(async move {
            for idx in 0..2 {
                let (mut sock, _) = listener.accept().await.expect("accept");
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.expect("read");
                captured_clone
                    .lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&buf[..n]).into_owned());
                let body = if idx == 0 {
                    r#"{"results":[{"type":"ok","response":{"type":"execute","result":{"cols":[{"name":"sqlite_version()","decltype":"TEXT"}],"rows":[[{"type":"text","value":"3.45.1"}]]}}},{"type":"ok","response":{"type":"close"}}]}"#
                } else {
                    r#"{"results":[{"type":"ok","response":{"type":"execute","result":{"cols":[{"name":"id","decltype":"INTEGER"},{"name":"title","decltype":"TEXT"}],"rows":[[{"type":"integer","value":"7"},{"type":"text","value":"edge"}]]}}},{"type":"ok","response":{"type":"close"}}]}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).await.expect("write");
            }
        });

        let req = SessionConnectRequest {
            connection_id: ConnectionId("conn_turso".to_owned()),
            config_revision: 1,
            engine_kind: EngineKind::LibSql,
            endpoint: ConnectionEndpoint::CloudHttp {
                endpoint_url: format!("http://127.0.0.1:{port}"),
                username: None,
                tls_policy: TlsPolicy::Disabled,
                credential_ref: None,
                extra_params: BTreeMap::new(),
            },
            credential: EphemeralCredential::new("eyJ_turso_jwt_token".to_owned()),
            database: None,
            schema: None,
            ssh_credential: None,
            safety_profile: SafetyProfile::Standard,
            purpose: SessionPurpose::Query,
            timezone_policy: None,
        };
        let mut sess = LibSqlSession::connect(req, SessionGeneration(2))
            .await
            .expect("connect hrana");
        let caps = sess.inspect_capabilities().await.expect("caps");
        assert_eq!(caps.support_tier, SupportTier::Tier2CompatibleDegraded);
        assert_eq!(caps.row_edit, CapabilityLevel::ReadOnly);
        assert_eq!(caps.single_table_ddl, CapabilityLevel::PlanOnly);

        let spans = split_sql_statements(
            EngineKind::LibSql,
            "SELECT id, title FROM notes;",
            ExecScope::AllStatements,
        )
        .expect("split");
        let report = sess
            .execute_statements_multi(&spans, None, 4096)
            .await
            .expect("exec");
        assert_eq!(
            report.result_sets[0].rows[0].values[0],
            TypedValue::Int64(7)
        );
        assert_eq!(
            report.result_sets[0].rows[0].values[1],
            TypedValue::Text("edge".to_owned())
        );

        srv.await.expect("srv");
        let reqs = captured.lock().unwrap();
        assert!(reqs[0].contains("POST /v2/pipeline HTTP/1.1"));
        assert!(reqs[0].contains("Authorization: Bearer eyJ_turso_jwt_token"));
    }
}
