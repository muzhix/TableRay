use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rusqlite::{Connection, InterruptHandle, OpenFlags, params_from_iter};
use tableray_domain::{
    BatchFlow, BatchLimits, BatchSink, BoxFuture, BrowsePageResult, BrowseSpec,
    CancelDispatchOutcome, CapabilityMatrix, CompareEndpointDisplay, CompareEndpointIdentity,
    ConnectionEndpoint, ConnectionId, DatabaseDriver, DatabaseEntry, DatabaseSchemaSnapshot,
    DriverCancelHandle, DriverDescriptor, DriverSession, EngineError, EngineKind, ErrorCategory,
    ExecutionPhase, FilterOperator, ImportConflictStrategy, KnownEffect,
    MultiResultExecutionReport, NamedTypedValue, ObjectIdentity, ObjectSummary, ObjectType,
    PaginationStability, ResultSetSummary, RowIdentity, SafetyProfile, SchemaNamespaceEntry,
    SessionConnectRequest, SessionGeneration, SessionPurpose, SnapshotScopeKind, SqlStatementSpan,
    StreamFinishSummary, TableEditCapability, TableKeyInfo, TableSchemaSnapshot, TransactionState,
    TypedBatch, TypedRow, TypedValue, parse_server_version, quote_pg_ident,
    validate_sql_identifier,
};
use tokio::sync::{mpsc, oneshot};

use crate::decode::{columns_from_stmt, decode_row, map_sqlite_error, typed_value_to_sql};
use crate::schema::{
    capture_database_schema_snapshot, capture_table_schema_snapshot, effective_db,
    inspect_table_edit_capability, inspect_table_keys, qualify_sqlite_table, sqlite_master_table,
};

/// Native SQLite 3 driver implementing `tableray_domain::DatabaseDriver` (`ME2-03`).
#[derive(Debug, Default)]
pub struct SqliteDriver;

impl DatabaseDriver for SqliteDriver {
    fn descriptor(&self) -> DriverDescriptor {
        crate::descriptor()
    }

    fn connect<'a>(
        &'a self,
        req: SessionConnectRequest,
        session_gen: SessionGeneration,
    ) -> BoxFuture<'a, Result<Box<dyn DriverSession>, EngineError>> {
        Box::pin(async move {
            let session = SqliteSession::connect(req, session_gen).await?;
            Ok(Box::new(session) as Box<dyn DriverSession>)
        })
    }
}

/// Generation-bound cancellation handle backed directly by `sqlite3_interrupt`.
struct SqliteCancelHandle {
    session_gen: SessionGeneration,
    backend_id: String,
    interrupt_handle: Arc<InterruptHandle>,
    closed: Arc<AtomicBool>,
}

impl DriverCancelHandle for SqliteCancelHandle {
    fn session_gen(&self) -> SessionGeneration {
        self.session_gen
    }

    fn backend_id(&self) -> String {
        self.backend_id.clone()
    }

    fn cancel_in_flight<'a>(&'a self) -> BoxFuture<'a, Result<CancelDispatchOutcome, EngineError>> {
        let closed = Arc::clone(&self.closed);
        let handle = Arc::clone(&self.interrupt_handle);
        Box::pin(async move {
            if closed.load(Ordering::SeqCst) {
                return Ok(CancelDispatchOutcome::AlreadyFinished);
            }
            handle.interrupt();
            Ok(CancelDispatchOutcome::Dispatched)
        })
    }
}

enum SqliteCommand {
    ListDatabases {
        reply: oneshot::Sender<Result<Vec<DatabaseEntry>, EngineError>>,
    },
    ListObjects {
        connection_id: ConnectionId,
        config_revision: u64,
        account_context: String,
        database: String,
        reply: oneshot::Sender<Result<Vec<ObjectSummary>, EngineError>>,
    },
    DescribeTableKeys {
        target: ObjectIdentity,
        reply: oneshot::Sender<Result<TableKeyInfo, EngineError>>,
    },
    DescribeTableEditCapability {
        target: ObjectIdentity,
        read_only_enforced: bool,
        reply: oneshot::Sender<Result<TableEditCapability, EngineError>>,
    },
    TableExists {
        target: ObjectIdentity,
        reply: oneshot::Sender<Result<bool, EngineError>>,
    },
    CaptureTableSchemaSnapshot {
        target: ObjectIdentity,
        server_version: String,
        reply: oneshot::Sender<Result<TableSchemaSnapshot, EngineError>>,
    },
    CaptureDatabaseSchemaSnapshot {
        endpoint: CompareEndpointIdentity,
        display: CompareEndpointDisplay,
        scope: SnapshotScopeKind,
        server_version: String,
        reply: oneshot::Sender<Result<DatabaseSchemaSnapshot, EngineError>>,
    },
    ExecuteDdlStep {
        sql: String,
        reply: oneshot::Sender<Result<(), EngineError>>,
    },
    BrowseTable {
        spec: BrowseSpec,
        key_info: TableKeyInfo,
        preview_threshold: usize,
        reply: oneshot::Sender<Result<BrowsePageResult, EngineError>>,
    },
    ExecuteStatementsMulti {
        statements: Vec<SqlStatementSpan>,
        row_cap: Option<u64>,
        preview_threshold: usize,
        reply: oneshot::Sender<Result<(MultiResultExecutionReport, TransactionState), EngineError>>,
    },
    CommitTx {
        reply: oneshot::Sender<Result<TransactionState, EngineError>>,
    },
    RollbackTx {
        reply: oneshot::Sender<Result<TransactionState, EngineError>>,
    },
    ExecuteStreaming {
        sql: String,
        limits: BatchLimits,
        batch_tx: mpsc::Sender<TypedBatch>,
        reply: oneshot::Sender<Result<StreamFinishSummary, EngineError>>,
    },
    FetchCellFullValue {
        row_id: RowIdentity,
        column_name: String,
        max_bytes: usize,
        reply: oneshot::Sender<Result<TypedValue, EngineError>>,
    },
    BeginApplyTx {
        reply: oneshot::Sender<Result<(), EngineError>>,
    },
    ReadRowByPk {
        target: ObjectIdentity,
        row_identity: RowIdentity,
        columns_to_read: Vec<String>,
        reply: oneshot::Sender<Result<Option<Vec<NamedTypedValue>>, EngineError>>,
    },
    ExecuteRowUpdate {
        target: ObjectIdentity,
        row_identity: RowIdentity,
        changed_cells: Vec<NamedTypedValue>,
        reply: oneshot::Sender<Result<u64, EngineError>>,
    },
    ExecuteRowDelete {
        target: ObjectIdentity,
        row_identity: RowIdentity,
        reply: oneshot::Sender<Result<u64, EngineError>>,
    },
    ExecuteRowInsert {
        target: ObjectIdentity,
        cells: Vec<NamedTypedValue>,
        reply: oneshot::Sender<Result<u64, EngineError>>,
    },
    ExecuteBatchInsert {
        target: ObjectIdentity,
        column_names: Vec<String>,
        rows: Vec<Vec<TypedValue>>,
        conflict_strategy: ImportConflictStrategy,
        reply: oneshot::Sender<Result<u64, EngineError>>,
    },
    CommitApplyTx {
        reply: oneshot::Sender<Result<(), EngineError>>,
    },
    RollbackApplyTx {
        reply: oneshot::Sender<Result<(), EngineError>>,
    },
    ProbeReusable {
        reply: oneshot::Sender<bool>,
    },
    Close {
        reply: oneshot::Sender<Result<(), EngineError>>,
    },
}

/// Dedicated-thread SQLite 3 session (never blocks Tokio async workers).
pub struct SqliteSession {
    session_gen: SessionGeneration,
    purpose: SessionPurpose,
    backend_id: String,
    account_context: String,
    server_version: String,
    current_database: String,
    read_only_enforced: bool,
    tx_state: Arc<Mutex<TransactionState>>,
    capability_matrix: CapabilityMatrix,
    cancel_handle: Arc<SqliteCancelHandle>,
    closed: Arc<AtomicBool>,
    cmd_tx: mpsc::Sender<SqliteCommand>,
    worker_join: Option<std::thread::JoinHandle<()>>,
}

impl SqliteSession {
    pub async fn connect(
        req: SessionConnectRequest,
        session_gen: SessionGeneration,
    ) -> Result<Self, EngineError> {
        let ConnectionEndpoint::LocalFile {
            file_path,
            open_read_only,
            create_if_missing,
            enable_foreign_keys,
            busy_timeout_ms,
        } = req.endpoint.clone()
        else {
            return Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                "SQLite 驱动仅支持本地文件（LocalFile）连接端点。",
                "请检查连接配置端点类型是否为本地数据库文件。",
            ));
        };

        let trimmed_path = file_path.trim().to_owned();
        if trimmed_path.is_empty() {
            return Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                "SQLite 数据库文件路径不能为空。",
                "请选择现有 SQLite 文件或通过新建文件指定绝对路径。",
            ));
        }

        let is_memory = trimmed_path == ":memory:";
        let effective_read_only =
            open_read_only || req.safety_profile == SafetyProfile::ReadOnlyGuard;
        let effective_create = create_if_missing && !effective_read_only;

        if !is_memory && !Path::new(&trimmed_path).exists() && !effective_create {
            return Err(EngineError::new(
                ErrorCategory::Network,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                format!("SQLite 数据库文件不存在：{trimmed_path}"),
                if effective_read_only {
                    "当前处于只读模式或只读护栏，禁止隐式创建空数据库文件；请选择已存在的 SQLite 文件。"
                } else {
                    "请检查文件路径是否正确，或在连接设置中启用「文件不存在时自动创建」。"
                },
            ));
        }

        let account_context = req.endpoint.account_context();
        let safety_profile = req.safety_profile;
        let purpose = req.purpose;
        let current_database = req
            .database
            .filter(|d| !d.trim().is_empty())
            .unwrap_or_else(|| "main".to_owned());

        let (ready_tx, ready_rx) =
            oneshot::channel::<Result<(String, Arc<InterruptHandle>, String), EngineError>>();
        let (cmd_tx, mut cmd_rx) = mpsc::channel::<SqliteCommand>(16);

        let thread_name = format!("tableray-sqlite-{}", session_gen.0);
        let worker_join = std::thread::Builder::new()
            .name(thread_name)
            .spawn(move || {
                let open_result = open_sqlite_connection(
                    &trimmed_path,
                    is_memory,
                    effective_read_only,
                    effective_create,
                    enable_foreign_keys,
                    busy_timeout_ms,
                );
                let conn = match open_result {
                    Ok(c) => c,
                    Err(err) => {
                        let _ = ready_tx.send(Err(err));
                        return;
                    }
                };
                let interrupt = Arc::new(conn.get_interrupt_handle());
                let server_version: String = conn
                    .query_row("SELECT sqlite_version()", [], |r| r.get(0))
                    .unwrap_or_else(|_| rusqlite::version().to_owned());
                let journal_mode: String = conn
                    .query_row("PRAGMA journal_mode", [], |r| r.get(0))
                    .unwrap_or_else(|_| "unknown".to_owned());

                if ready_tx
                    .send(Ok((server_version, interrupt, journal_mode)))
                    .is_err()
                {
                    return;
                }

                while let Some(cmd) = cmd_rx.blocking_recv() {
                    if !handle_worker_command(&conn, cmd) {
                        break;
                    }
                }
            })
            .map_err(|err| {
                EngineError::new(
                    ErrorCategory::Internal,
                    ExecutionPhase::Connect,
                    KnownEffect::None,
                    false,
                    format!("无法启动 SQLite 专用执行线程：{err}"),
                    "请重试连接。",
                )
            })?;

        let (server_version, interrupt_handle, journal_mode) = ready_rx.await.map_err(|_| {
            EngineError::new(
                ErrorCategory::Internal,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                "SQLite 执行线程在握手完成前意外退出。",
                "请检查文件权限与磁盘状态后重试。",
            )
        })??;

        let backend_id = format!("sqlite:{}:{journal_mode}", session_gen.0);
        let closed = Arc::new(AtomicBool::new(false));
        let cancel_handle = Arc::new(SqliteCancelHandle {
            session_gen,
            backend_id: backend_id.clone(),
            interrupt_handle,
            closed: Arc::clone(&closed),
        });

        let parsed = parse_server_version(EngineKind::Sqlite, &server_version);
        let capability_matrix = CapabilityMatrix::derive_from_probe(
            EngineKind::Sqlite,
            server_version.clone(),
            parsed,
            account_context.clone(),
            safety_profile,
            effective_read_only,
            Vec::new(),
        );

        Ok(Self {
            session_gen,
            purpose,
            backend_id,
            account_context,
            server_version,
            current_database,
            read_only_enforced: effective_read_only,
            tx_state: Arc::new(Mutex::new(TransactionState::AutoCommit)),
            capability_matrix,
            cancel_handle,
            closed,
            cmd_tx,
            worker_join: Some(worker_join),
        })
    }

    async fn dispatch<T>(
        &self,
        build: impl FnOnce(oneshot::Sender<Result<T, EngineError>>) -> SqliteCommand,
    ) -> Result<T, EngineError> {
        let (tx, rx) = oneshot::channel();
        self.cmd_tx.send(build(tx)).await.map_err(|_| {
            EngineError::new(
                ErrorCategory::Network,
                ExecutionPhase::Execute,
                KnownEffect::Unknown,
                false,
                "SQLite 会话执行线程已关闭。",
                "请重新打开连接会话。",
            )
        })?;
        rx.await.map_err(|_| {
            EngineError::new(
                ErrorCategory::Internal,
                ExecutionPhase::Execute,
                KnownEffect::Unknown,
                false,
                "SQLite 执行线程未返回结果。",
                "请重新打开连接会话。",
            )
        })?
    }
}

impl Drop for SqliteSession {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
    }
}

fn open_sqlite_connection(
    file_path: &str,
    is_memory: bool,
    read_only: bool,
    create_if_missing: bool,
    enable_foreign_keys: bool,
    busy_timeout_ms: u32,
) -> Result<Connection, EngineError> {
    let conn = if is_memory {
        Connection::open_in_memory()
    } else {
        let mut flags = OpenFlags::SQLITE_OPEN_NO_MUTEX;
        if read_only {
            flags |= OpenFlags::SQLITE_OPEN_READ_ONLY;
        } else {
            flags |= OpenFlags::SQLITE_OPEN_READ_WRITE;
            if create_if_missing {
                flags |= OpenFlags::SQLITE_OPEN_CREATE;
            }
        }
        Connection::open_with_flags(file_path, flags)
    }
    .map_err(|e| map_sqlite_error(e, ExecutionPhase::Connect, KnownEffect::None))?;

    let timeout = Duration::from_millis(u64::from(busy_timeout_ms.max(100)));
    conn.busy_timeout(timeout)
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Connect, KnownEffect::None))?;

    // Dual read-only defense: both SQLITE_OPEN_READ_ONLY and PRAGMA query_only = ON.
    if read_only {
        conn.execute_batch("PRAGMA query_only = ON;")
            .map_err(|e| map_sqlite_error(e, ExecutionPhase::Connect, KnownEffect::None))?;
    }

    let fk_sql = if enable_foreign_keys {
        "PRAGMA foreign_keys = ON;"
    } else {
        "PRAGMA foreign_keys = OFF;"
    };
    conn.execute_batch(fk_sql)
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Connect, KnownEffect::None))?;

    // Validate the file is actually a readable SQLite database (triggers NotADatabase early).
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
        r.get::<_, i64>(0)
    })
    .map_err(|e| map_sqlite_error(e, ExecutionPhase::Connect, KnownEffect::None))?;

    Ok(conn)
}

fn handle_worker_command(conn: &Connection, cmd: SqliteCommand) -> bool {
    match cmd {
        SqliteCommand::ListDatabases { reply } => {
            let _ = reply.send(exec_list_databases(conn));
        }
        SqliteCommand::ListObjects {
            connection_id,
            config_revision,
            account_context,
            database,
            reply,
        } => {
            let _ = reply.send(exec_list_objects(
                conn,
                &connection_id,
                config_revision,
                &account_context,
                &database,
            ));
        }
        SqliteCommand::DescribeTableKeys { target, reply } => {
            let _ = reply.send(inspect_table_keys(conn, &target));
        }
        SqliteCommand::DescribeTableEditCapability {
            target,
            read_only_enforced,
            reply,
        } => {
            let _ = reply.send(inspect_table_edit_capability(
                conn,
                &target,
                read_only_enforced,
            ));
        }
        SqliteCommand::TableExists { target, reply } => {
            let _ = reply.send(exec_table_exists(conn, &target));
        }
        SqliteCommand::CaptureTableSchemaSnapshot {
            target,
            server_version,
            reply,
        } => {
            let _ = reply.send(capture_table_schema_snapshot(
                conn,
                &target,
                &server_version,
            ));
        }
        SqliteCommand::CaptureDatabaseSchemaSnapshot {
            endpoint,
            display,
            scope,
            server_version,
            reply,
        } => {
            let _ = reply.send(capture_database_schema_snapshot(
                conn,
                &endpoint,
                &display,
                &scope,
                &server_version,
            ));
        }
        SqliteCommand::ExecuteDdlStep { sql, reply } => {
            let res = conn
                .execute_batch(&sql)
                .map_err(|e| map_sqlite_error(e, ExecutionPhase::Execute, KnownEffect::None));
            let _ = reply.send(res);
        }
        SqliteCommand::BrowseTable {
            spec,
            key_info,
            preview_threshold,
            reply,
        } => {
            let _ = reply.send(exec_browse_table(conn, &spec, &key_info, preview_threshold));
        }
        SqliteCommand::ExecuteStatementsMulti {
            statements,
            row_cap,
            preview_threshold,
            reply,
        } => {
            let _ = reply.send(exec_statements_multi(
                conn,
                &statements,
                row_cap,
                preview_threshold,
            ));
        }
        SqliteCommand::CommitTx { reply } => {
            let res = conn
                .execute_batch("COMMIT;")
                .map(|()| tx_state_from_conn(conn))
                .map_err(|e| map_sqlite_error(e, ExecutionPhase::Commit, KnownEffect::Unknown));
            let _ = reply.send(res);
        }
        SqliteCommand::RollbackTx { reply } => {
            let res = conn
                .execute_batch("ROLLBACK;")
                .map(|()| tx_state_from_conn(conn))
                .map_err(|e| map_sqlite_error(e, ExecutionPhase::Execute, KnownEffect::None));
            let _ = reply.send(res);
        }
        SqliteCommand::ExecuteStreaming {
            sql,
            limits,
            batch_tx,
            reply,
        } => {
            let _ = reply.send(exec_streaming(conn, &sql, limits, batch_tx));
        }
        SqliteCommand::FetchCellFullValue {
            row_id,
            column_name,
            max_bytes,
            reply,
        } => {
            let _ = reply.send(exec_fetch_cell_full_value(
                conn,
                &row_id,
                &column_name,
                max_bytes,
            ));
        }
        SqliteCommand::BeginApplyTx { reply } => {
            // `BEGIN IMMEDIATE` acquires SQLite RESERVED write lock immediately for ADR-0001 serialization.
            let res = conn
                .execute_batch("BEGIN IMMEDIATE;")
                .map_err(|e| map_sqlite_error(e, ExecutionPhase::Prepare, KnownEffect::None));
            let _ = reply.send(res);
        }
        SqliteCommand::ReadRowByPk {
            target,
            row_identity,
            columns_to_read,
            reply,
        } => {
            let _ = reply.send(exec_read_row_by_pk(
                conn,
                &target,
                &row_identity,
                &columns_to_read,
            ));
        }
        SqliteCommand::ExecuteRowUpdate {
            target,
            row_identity,
            changed_cells,
            reply,
        } => {
            let _ = reply.send(exec_row_update(
                conn,
                &target,
                &row_identity,
                &changed_cells,
            ));
        }
        SqliteCommand::ExecuteRowDelete {
            target,
            row_identity,
            reply,
        } => {
            let _ = reply.send(exec_row_delete(conn, &target, &row_identity));
        }
        SqliteCommand::ExecuteRowInsert {
            target,
            cells,
            reply,
        } => {
            let _ = reply.send(exec_row_insert(conn, &target, &cells));
        }
        SqliteCommand::ExecuteBatchInsert {
            target,
            column_names,
            rows,
            conflict_strategy,
            reply,
        } => {
            let _ = reply.send(exec_batch_insert(
                conn,
                &target,
                &column_names,
                &rows,
                conflict_strategy,
            ));
        }
        SqliteCommand::CommitApplyTx { reply } => {
            let res = conn
                .execute_batch("COMMIT;")
                .map_err(|e| map_sqlite_error(e, ExecutionPhase::Commit, KnownEffect::Unknown));
            let _ = reply.send(res);
        }
        SqliteCommand::RollbackApplyTx { reply } => {
            let res = if conn.is_autocommit() {
                Ok(())
            } else {
                conn.execute_batch("ROLLBACK;")
                    .map_err(|e| map_sqlite_error(e, ExecutionPhase::Execute, KnownEffect::None))
            };
            let _ = reply.send(res);
        }
        SqliteCommand::ProbeReusable { reply } => {
            let ok = conn
                .query_row("SELECT 1", [], |r| r.get::<_, i64>(0))
                .is_ok();
            let _ = reply.send(ok);
        }
        SqliteCommand::Close { reply } => {
            let _ = reply.send(Ok(()));
            return false;
        }
    }
    true
}

fn tx_state_from_conn(conn: &Connection) -> TransactionState {
    if conn.is_autocommit() {
        TransactionState::AutoCommit
    } else {
        TransactionState::InTransaction
    }
}

fn exec_list_databases(conn: &Connection) -> Result<Vec<DatabaseEntry>, EngineError> {
    let mut stmt = conn
        .prepare("PRAGMA database_list")
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Prepare, KnownEffect::None))?;
    let rows = stmt
        .query_map([], |row| {
            let name: String = row.get(1)?;
            Ok(DatabaseEntry {
                is_system: name.eq_ignore_ascii_case("temp"),
                name,
                accessible: true,
            })
        })
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Execute, KnownEffect::None))?;
    Ok(rows.filter_map(Result::ok).collect())
}

fn exec_list_objects(
    conn: &Connection,
    connection_id: &ConnectionId,
    config_revision: u64,
    account_context: &str,
    database: &str,
) -> Result<Vec<ObjectSummary>, EngineError> {
    let db = effective_db(database);
    let master = sqlite_master_table(db);
    let mut stmt = conn
        .prepare(&format!(
            "SELECT name, type FROM {master} \
             WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' \
             ORDER BY type ASC, name ASC"
        ))
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Prepare, KnownEffect::None))?;
    let rows = stmt
        .query_map([], |row| {
            let name: String = row.get(0)?;
            let kind: String = row.get(1)?;
            let object_type = if kind.eq_ignore_ascii_case("view") {
                ObjectType::View
            } else {
                ObjectType::Table
            };
            Ok(ObjectSummary {
                identity: ObjectIdentity {
                    connection_id: connection_id.clone(),
                    config_revision,
                    account_context: account_context.to_owned(),
                    database: db.to_owned(),
                    schema: None,
                    object_type,
                    object_name: name,
                },
                estimated_rows: None,
                comment: None,
                is_accessible: true,
            })
        })
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Execute, KnownEffect::None))?;
    Ok(rows.filter_map(Result::ok).collect())
}

fn exec_table_exists(conn: &Connection, target: &ObjectIdentity) -> Result<bool, EngineError> {
    let db = effective_db(&target.database);
    let master = sqlite_master_table(db);
    let count: i64 = conn
        .query_row(
            &format!("SELECT count(*) FROM {master} WHERE type IN ('table', 'view') AND name = ?1"),
            [target.object_name.as_str()],
            |r| r.get(0),
        )
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Execute, KnownEffect::None))?;
    Ok(count > 0)
}

fn exec_browse_table(
    conn: &Connection,
    spec: &BrowseSpec,
    key_info: &TableKeyInfo,
    preview_threshold: usize,
) -> Result<BrowsePageResult, EngineError> {
    let qualified = qualify_sqlite_table(&spec.target)?;
    let mut params: Vec<rusqlite::types::Value> = Vec::new();
    let mut where_parts: Vec<String> = Vec::new();

    for filter in &spec.filters {
        validate_sql_identifier(&filter.column_name, "column")?;
        let col = quote_pg_ident(&filter.column_name);
        match filter.operator {
            FilterOperator::IsNull => where_parts.push(format!("{col} IS NULL")),
            FilterOperator::IsNotNull => where_parts.push(format!("{col} IS NOT NULL")),
            op => {
                let val = filter.value.as_ref().ok_or_else(|| {
                    EngineError::new(
                        ErrorCategory::Protocol,
                        ExecutionPhase::Prepare,
                        KnownEffect::None,
                        false,
                        format!("过滤列 `{}` 缺少比较值。", filter.column_name),
                        "请提供有效的过滤值。",
                    )
                })?;
                let sql_op = match op {
                    FilterOperator::Eq => "=",
                    FilterOperator::NotEq => "<>",
                    FilterOperator::Lt => "<",
                    FilterOperator::Lte => "<=",
                    FilterOperator::Gt => ">",
                    FilterOperator::Gte => ">=",
                    FilterOperator::Like | FilterOperator::ILike => "LIKE",
                    FilterOperator::IsNull | FilterOperator::IsNotNull => unreachable!(),
                };
                params.push(typed_value_to_sql(val)?);
                where_parts.push(format!("{col} {sql_op} ?"));
            }
        }
    }

    let mut order_parts: Vec<String> = Vec::new();
    for sort in &spec.sorts {
        validate_sql_identifier(&sort.column_name, "column")?;
        let dir = if sort.ascending { "ASC" } else { "DESC" };
        order_parts.push(format!("{} {dir}", quote_pg_ident(&sort.column_name)));
    }
    for pk_col in &key_info.primary_key_columns {
        if !spec.sorts.iter().any(|s| &s.column_name == pk_col) {
            order_parts.push(format!("{} ASC", quote_pg_ident(pk_col)));
        }
    }

    let mut sql = format!("SELECT * FROM {qualified}");
    if !where_parts.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&where_parts.join(" AND "));
    }
    if !order_parts.is_empty() {
        sql.push_str(" ORDER BY ");
        sql.push_str(&order_parts.join(", "));
    }

    let page_size = i64::from(spec.page_size.clamp(1, 5_000));
    let offset = i64::try_from(spec.page_offset).unwrap_or(0);
    sql.push_str(" LIMIT ? OFFSET ?");
    params.push(rusqlite::types::Value::Integer(page_size + 1));
    params.push(rusqlite::types::Value::Integer(offset));

    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Prepare, KnownEffect::None))?;
    let columns = if key_info.columns.is_empty() {
        columns_from_stmt(&stmt)
    } else {
        key_info.columns.clone()
    };
    let col_count = stmt.column_count();
    let mut rows_cursor = stmt
        .query(params_from_iter(params))
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Execute, KnownEffect::None))?;

    let mut rows = Vec::new();
    while let Some(row) = rows_cursor
        .next()
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Stream, KnownEffect::None))?
    {
        rows.push(decode_row(row, col_count, preview_threshold)?);
    }

    let has_next = rows.len() as i64 > page_size;
    if has_next {
        rows.truncate(usize::try_from(page_size).unwrap_or(100));
    }
    let stability = if key_info.primary_key_columns.is_empty() {
        PaginationStability::UnstableNoPrimaryKey {
            notice: "当前 SQLite 表缺少显式主键，翻页采用 OFFSET，若并发写入可能出现行偏移。"
                .to_owned(),
        }
    } else {
        PaginationStability::StablePrimaryKey {
            pk_columns: key_info.primary_key_columns.clone(),
        }
    };

    Ok(BrowsePageResult {
        columns,
        rows,
        pk_columns: key_info.primary_key_columns.clone(),
        stability,
        has_next,
        has_prev: spec.page_offset > 0,
        page_offset: spec.page_offset,
        session_tz: "UTC".to_owned(),
    })
}

fn exec_statements_multi(
    conn: &Connection,
    statements: &[SqlStatementSpan],
    row_cap: Option<u64>,
    preview_threshold: usize,
) -> Result<(MultiResultExecutionReport, TransactionState), EngineError> {
    let started = Instant::now();
    let mut result_sets = Vec::new();
    let mut result_set_index: u32 = 0;

    for (stmt_idx, span) in statements.iter().enumerate() {
        let trimmed = span.text.trim();
        if trimmed.is_empty() {
            continue;
        }
        let prep = conn.prepare(trimmed);
        let mut stmt = match prep {
            Ok(s) => s,
            Err(err) => {
                let mapped = map_sqlite_error(err, ExecutionPhase::Prepare, KnownEffect::None);
                let tx_state = tx_state_from_conn(conn);
                return Ok((
                    MultiResultExecutionReport {
                        result_sets,
                        failed_statement_index: Some(u32::try_from(stmt_idx).unwrap_or(u32::MAX)),
                        failed_line: Some(span.start.line),
                        failed_column: Some(span.start.column),
                        error: Some(mapped),
                        transaction_state: tx_state,
                        current_database: Some("main".to_owned()),
                        current_search_path: None,
                        duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(0),
                        disconnected_unknown: false,
                        created_verification_id: None,
                    },
                    tx_state,
                ));
            }
        };

        let col_count = stmt.column_count();
        if col_count > 0 {
            let columns = columns_from_stmt(&stmt);
            let mut rows_out = Vec::new();
            let mut truncated = false;
            let query_res = stmt.query([]);
            let mut cursor = match query_res {
                Ok(c) => c,
                Err(err) => {
                    let mapped = map_sqlite_error(err, ExecutionPhase::Execute, KnownEffect::None);
                    let tx_state = tx_state_from_conn(conn);
                    return Ok((
                        MultiResultExecutionReport {
                            result_sets,
                            failed_statement_index: Some(
                                u32::try_from(stmt_idx).unwrap_or(u32::MAX),
                            ),
                            failed_line: Some(span.start.line),
                            failed_column: Some(span.start.column),
                            error: Some(mapped),
                            transaction_state: tx_state,
                            current_database: Some("main".to_owned()),
                            current_search_path: None,
                            duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(0),
                            disconnected_unknown: false,
                            created_verification_id: None,
                        },
                        tx_state,
                    ));
                }
            };
            loop {
                match cursor.next() {
                    Ok(Some(row)) => {
                        if let Some(cap) = row_cap
                            && rows_out.len() as u64 >= cap
                        {
                            truncated = true;
                            break;
                        }
                        rows_out.push(decode_row(row, col_count, preview_threshold)?);
                    }
                    Ok(None) => break,
                    Err(err) => {
                        let mapped =
                            map_sqlite_error(err, ExecutionPhase::Stream, KnownEffect::None);
                        let tx_state = tx_state_from_conn(conn);
                        return Ok((
                            MultiResultExecutionReport {
                                result_sets,
                                failed_statement_index: Some(
                                    u32::try_from(stmt_idx).unwrap_or(u32::MAX),
                                ),
                                failed_line: Some(span.start.line),
                                failed_column: Some(span.start.column),
                                error: Some(mapped),
                                transaction_state: tx_state,
                                current_database: Some("main".to_owned()),
                                current_search_path: None,
                                duration_ms: u64::try_from(started.elapsed().as_millis())
                                    .unwrap_or(0),
                                disconnected_unknown: false,
                                created_verification_id: None,
                            },
                            tx_state,
                        ));
                    }
                }
            }
            result_sets.push(ResultSetSummary {
                result_set_index,
                statement_index: u32::try_from(stmt_idx).unwrap_or(u32::MAX),
                statement_start_line: span.start.line,
                statement_start_col: span.start.column,
                columns,
                rows: rows_out,
                rows_affected: None,
                truncated,
                warnings: Vec::new(),
            });
            result_set_index += 1;
        } else {
            match stmt.execute([]) {
                Ok(affected) => {
                    result_sets.push(ResultSetSummary {
                        result_set_index,
                        statement_index: u32::try_from(stmt_idx).unwrap_or(u32::MAX),
                        statement_start_line: span.start.line,
                        statement_start_col: span.start.column,
                        columns: Vec::new(),
                        rows: Vec::new(),
                        rows_affected: Some(affected as u64),
                        truncated: false,
                        warnings: Vec::new(),
                    });
                    result_set_index += 1;
                }
                Err(err) => {
                    let mapped = map_sqlite_error(err, ExecutionPhase::Execute, KnownEffect::None);
                    let tx_state = tx_state_from_conn(conn);
                    return Ok((
                        MultiResultExecutionReport {
                            result_sets,
                            failed_statement_index: Some(
                                u32::try_from(stmt_idx).unwrap_or(u32::MAX),
                            ),
                            failed_line: Some(span.start.line),
                            failed_column: Some(span.start.column),
                            error: Some(mapped),
                            transaction_state: tx_state,
                            current_database: Some("main".to_owned()),
                            current_search_path: None,
                            duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(0),
                            disconnected_unknown: false,
                            created_verification_id: None,
                        },
                        tx_state,
                    ));
                }
            }
        }
    }

    let tx_state = tx_state_from_conn(conn);
    Ok((
        MultiResultExecutionReport {
            result_sets,
            failed_statement_index: None,
            failed_line: None,
            failed_column: None,
            error: None,
            transaction_state: tx_state,
            current_database: Some("main".to_owned()),
            current_search_path: None,
            duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(0),
            disconnected_unknown: false,
            created_verification_id: None,
        },
        tx_state,
    ))
}

fn exec_streaming(
    conn: &Connection,
    sql: &str,
    limits: BatchLimits,
    batch_tx: mpsc::Sender<TypedBatch>,
) -> Result<StreamFinishSummary, EngineError> {
    let mut stmt = conn
        .prepare(sql)
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Prepare, KnownEffect::None))?;
    let columns = columns_from_stmt(&stmt);
    let col_count = stmt.column_count();
    let mut cursor = stmt
        .query([])
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Execute, KnownEffect::None))?;

    let mut total_rows: u64 = 0;
    let mut batch_seq: u64 = 0;
    let mut current_rows: Vec<TypedRow> = Vec::with_capacity(limits.max_rows.min(512));
    let mut current_bytes: usize = 0;
    let mut truncated = false;
    let mut cancelled = false;

    loop {
        match cursor.next() {
            Ok(Some(row)) => {
                if let Some(cap) = limits.max_total_rows
                    && total_rows >= cap
                {
                    truncated = true;
                    break;
                }
                let decoded = decode_row(row, col_count, limits.preview_threshold_bytes)?;
                let row_bytes = decoded.approx_byte_len();
                current_rows.push(decoded);
                current_bytes = current_bytes.saturating_add(row_bytes);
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
                    if batch_tx.blocking_send(batch).is_err() {
                        cancelled = true;
                        break;
                    }
                }
            }
            Ok(None) => break,
            Err(err) => {
                let mapped = map_sqlite_error(err, ExecutionPhase::Stream, KnownEffect::None);
                if mapped.category == ErrorCategory::Cancelled {
                    cancelled = true;
                    break;
                }
                return Err(mapped);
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
        if batch_tx.blocking_send(final_batch).is_err() {
            cancelled = true;
        }
    }

    Ok(StreamFinishSummary {
        total_rows,
        truncated,
        cancelled,
        protocol_dirty: false,
    })
}

fn exec_fetch_cell_full_value(
    conn: &Connection,
    row_id: &RowIdentity,
    column_name: &str,
    max_bytes: usize,
) -> Result<TypedValue, EngineError> {
    validate_sql_identifier(column_name, "column")?;
    let qualified = qualify_sqlite_table(&row_id.target)?;
    let (where_clause, params) = build_pk_where(&row_id.pk_values)?;
    let sql = format!(
        "SELECT {} FROM {qualified} WHERE {where_clause} LIMIT 1",
        quote_pg_ident(column_name)
    );
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Prepare, KnownEffect::None))?;
    let mut rows = stmt
        .query(params_from_iter(params))
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Execute, KnownEffect::None))?;
    let Some(row) = rows
        .next()
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Stream, KnownEffect::None))?
    else {
        return Err(EngineError::new(
            ErrorCategory::Conflict,
            ExecutionPhase::Readback,
            KnownEffect::None,
            false,
            "目标行已不存在，无法加载完整单元格内容。",
            "请刷新表数据网格。",
        ));
    };
    let val_ref = row
        .get_ref(0)
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Stream, KnownEffect::None))?;
    let decoded = crate::decode::decode_value_ref(val_ref, max_bytes);
    Ok(decoded)
}

fn exec_read_row_by_pk(
    conn: &Connection,
    target: &ObjectIdentity,
    row_identity: &RowIdentity,
    columns_to_read: &[String],
) -> Result<Option<Vec<NamedTypedValue>>, EngineError> {
    let qualified = qualify_sqlite_table(target)?;
    if columns_to_read.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let mut select_cols = Vec::with_capacity(columns_to_read.len());
    for col in columns_to_read {
        validate_sql_identifier(col, "column")?;
        select_cols.push(quote_pg_ident(col));
    }
    let (where_clause, params) = build_pk_where(&row_identity.pk_values)?;
    let sql = format!(
        "SELECT {} FROM {qualified} WHERE {where_clause} LIMIT 1",
        select_cols.join(", ")
    );
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Prepare, KnownEffect::None))?;
    let mut rows = stmt
        .query(params_from_iter(params))
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Readback, KnownEffect::None))?;
    let Some(row) = rows
        .next()
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Readback, KnownEffect::None))?
    else {
        return Ok(None);
    };
    let decoded = decode_row(row, columns_to_read.len(), usize::MAX)?;
    let named = columns_to_read
        .iter()
        .cloned()
        .zip(decoded.values)
        .map(|(column_name, value)| NamedTypedValue { column_name, value })
        .collect();
    Ok(Some(named))
}

fn exec_row_update(
    conn: &Connection,
    target: &ObjectIdentity,
    row_identity: &RowIdentity,
    changed_cells: &[NamedTypedValue],
) -> Result<u64, EngineError> {
    if changed_cells.is_empty() {
        return Ok(0);
    }
    let qualified = qualify_sqlite_table(target)?;
    let mut set_parts = Vec::with_capacity(changed_cells.len());
    let mut params = Vec::with_capacity(changed_cells.len() + row_identity.pk_values.len());
    for cell in changed_cells {
        validate_sql_identifier(&cell.column_name, "column")?;
        set_parts.push(format!("{} = ?", quote_pg_ident(&cell.column_name)));
        params.push(typed_value_to_sql(&cell.value)?);
    }
    let (where_clause, pk_params) = build_pk_where(&row_identity.pk_values)?;
    params.extend(pk_params);
    let sql = format!(
        "UPDATE {qualified} SET {} WHERE {where_clause}",
        set_parts.join(", ")
    );
    let affected = conn
        .execute(&sql, params_from_iter(params))
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Execute, KnownEffect::None))?;
    Ok(affected as u64)
}

fn exec_row_delete(
    conn: &Connection,
    target: &ObjectIdentity,
    row_identity: &RowIdentity,
) -> Result<u64, EngineError> {
    let qualified = qualify_sqlite_table(target)?;
    let (where_clause, pk_params) = build_pk_where(&row_identity.pk_values)?;
    let sql = format!("DELETE FROM {qualified} WHERE {where_clause}");
    let affected = conn
        .execute(&sql, params_from_iter(pk_params))
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Execute, KnownEffect::None))?;
    Ok(affected as u64)
}

fn exec_row_insert(
    conn: &Connection,
    target: &ObjectIdentity,
    cells: &[NamedTypedValue],
) -> Result<u64, EngineError> {
    let qualified = qualify_sqlite_table(target)?;
    let non_default: Vec<&NamedTypedValue> = cells
        .iter()
        .filter(|c| !matches!(c.value, TypedValue::DbDefault))
        .collect();
    if non_default.is_empty() {
        let sql = format!("INSERT INTO {qualified} DEFAULT VALUES");
        let affected = conn
            .execute(&sql, [])
            .map_err(|e| map_sqlite_error(e, ExecutionPhase::Execute, KnownEffect::None))?;
        return Ok(affected as u64);
    }
    let mut cols = Vec::with_capacity(non_default.len());
    let mut placeholders = Vec::with_capacity(non_default.len());
    let mut params = Vec::with_capacity(non_default.len());
    for cell in non_default {
        validate_sql_identifier(&cell.column_name, "column")?;
        cols.push(quote_pg_ident(&cell.column_name));
        placeholders.push("?");
        params.push(typed_value_to_sql(&cell.value)?);
    }
    let sql = format!(
        "INSERT INTO {qualified} ({}) VALUES ({})",
        cols.join(", "),
        placeholders.join(", ")
    );
    let affected = conn
        .execute(&sql, params_from_iter(params))
        .map_err(|e| map_sqlite_error(e, ExecutionPhase::Execute, KnownEffect::None))?;
    Ok(affected as u64)
}

fn exec_batch_insert(
    conn: &Connection,
    target: &ObjectIdentity,
    column_names: &[String],
    rows: &[Vec<TypedValue>],
    conflict_strategy: ImportConflictStrategy,
) -> Result<u64, EngineError> {
    if rows.is_empty() {
        return Ok(0);
    }
    let qualified = qualify_sqlite_table(target)?;
    let mut cols = Vec::with_capacity(column_names.len());
    let mut placeholders = Vec::with_capacity(column_names.len());
    for col in column_names {
        validate_sql_identifier(col, "column")?;
        cols.push(quote_pg_ident(col));
        placeholders.push("?");
    }
    let verb = match conflict_strategy {
        ImportConflictStrategy::InsertIgnore => "INSERT OR IGNORE INTO",
        ImportConflictStrategy::InsertOnly => "INSERT INTO",
    };
    let sql = format!(
        "{verb} {qualified} ({}) VALUES ({})",
        cols.join(", "),
        placeholders.join(", ")
    );

    let began_local_tx = conn.is_autocommit();
    if began_local_tx {
        conn.execute_batch("BEGIN IMMEDIATE;")
            .map_err(|e| map_sqlite_error(e, ExecutionPhase::Prepare, KnownEffect::None))?;
    }

    let mut total_inserted: u64 = 0;
    let exec_result = (|| -> Result<u64, EngineError> {
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| map_sqlite_error(e, ExecutionPhase::Prepare, KnownEffect::None))?;
        for row in rows {
            let mut params = Vec::with_capacity(row.len());
            for val in row {
                params.push(typed_value_to_sql(val)?);
            }
            let n = stmt
                .execute(params_from_iter(params))
                .map_err(|e| map_sqlite_error(e, ExecutionPhase::Execute, KnownEffect::None))?;
            total_inserted += n as u64;
        }
        Ok(total_inserted)
    })();

    match exec_result {
        Ok(n) => {
            if began_local_tx {
                conn.execute_batch("COMMIT;").map_err(|e| {
                    map_sqlite_error(e, ExecutionPhase::Commit, KnownEffect::Unknown)
                })?;
            }
            Ok(n)
        }
        Err(err) => {
            if began_local_tx {
                let _ = conn.execute_batch("ROLLBACK;");
            }
            Err(err)
        }
    }
}

fn build_pk_where(
    pk_values: &[NamedTypedValue],
) -> Result<(String, Vec<rusqlite::types::Value>), EngineError> {
    if pk_values.is_empty() {
        return Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "缺少主键定位值，无法安全执行单行定位。",
            "请确认目标表存在显式主键。",
        ));
    }
    let mut parts = Vec::with_capacity(pk_values.len());
    let mut params = Vec::with_capacity(pk_values.len());
    for pk in pk_values {
        validate_sql_identifier(&pk.column_name, "column")?;
        parts.push(format!("{} = ?", quote_pg_ident(&pk.column_name)));
        params.push(typed_value_to_sql(&pk.value)?);
    }
    Ok((parts.join(" AND "), params))
}

impl DriverSession for SqliteSession {
    fn engine_kind(&self) -> EngineKind {
        EngineKind::Sqlite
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
        self.tx_state
            .lock()
            .map(|g| *g)
            .unwrap_or(TransactionState::AutoCommit)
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
            self.dispatch(|reply| SqliteCommand::ListDatabases { reply })
                .await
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
            self.dispatch(|reply| SqliteCommand::ListObjects {
                connection_id,
                config_revision,
                account_context,
                database,
                reply,
            })
            .await
        })
    }

    fn describe_table_keys<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
    ) -> BoxFuture<'a, Result<TableKeyInfo, EngineError>> {
        let target = target.clone();
        Box::pin(async move {
            self.dispatch(|reply| SqliteCommand::DescribeTableKeys { target, reply })
                .await
        })
    }

    fn describe_table_edit_capability<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
    ) -> BoxFuture<'a, Result<TableEditCapability, EngineError>> {
        let target = target.clone();
        let read_only_enforced = self.read_only_enforced;
        Box::pin(async move {
            self.dispatch(|reply| SqliteCommand::DescribeTableEditCapability {
                target,
                read_only_enforced,
                reply,
            })
            .await
        })
    }

    fn table_exists<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
    ) -> BoxFuture<'a, Result<bool, EngineError>> {
        let target = target.clone();
        Box::pin(async move {
            self.dispatch(|reply| SqliteCommand::TableExists { target, reply })
                .await
        })
    }

    fn capture_table_schema_snapshot<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
    ) -> BoxFuture<'a, Result<TableSchemaSnapshot, EngineError>> {
        let target = target.clone();
        let server_version = self.server_version.clone();
        Box::pin(async move {
            self.dispatch(|reply| SqliteCommand::CaptureTableSchemaSnapshot {
                target,
                server_version,
                reply,
            })
            .await
        })
    }

    fn capture_database_schema_snapshot<'a>(
        &'a mut self,
        endpoint: &'a CompareEndpointIdentity,
        display: &'a CompareEndpointDisplay,
        scope: &'a SnapshotScopeKind,
    ) -> BoxFuture<'a, Result<DatabaseSchemaSnapshot, EngineError>> {
        let endpoint = endpoint.clone();
        let display = display.clone();
        let scope = scope.clone();
        let server_version = self.server_version.clone();
        Box::pin(async move {
            self.dispatch(|reply| SqliteCommand::CaptureDatabaseSchemaSnapshot {
                endpoint,
                display,
                scope,
                server_version,
                reply,
            })
            .await
        })
    }

    fn execute_ddl_step<'a>(&'a mut self, sql: &'a str) -> BoxFuture<'a, Result<(), EngineError>> {
        let sql = sql.to_owned();
        Box::pin(async move {
            self.dispatch(|reply| SqliteCommand::ExecuteDdlStep { sql, reply })
                .await
        })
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
            self.dispatch(|reply| SqliteCommand::BrowseTable {
                spec,
                key_info,
                preview_threshold,
                reply,
            })
            .await
        })
    }

    fn execute_statements_multi<'a>(
        &'a mut self,
        statements: &'a [SqlStatementSpan],
        row_cap: Option<u64>,
        preview_threshold: usize,
    ) -> BoxFuture<'a, Result<MultiResultExecutionReport, EngineError>> {
        let statements = statements.to_vec();
        let tx_state_ref = Arc::clone(&self.tx_state);
        Box::pin(async move {
            let (report, tx_state) = self
                .dispatch(|reply| SqliteCommand::ExecuteStatementsMulti {
                    statements,
                    row_cap,
                    preview_threshold,
                    reply,
                })
                .await?;
            if let Ok(mut guard) = tx_state_ref.lock() {
                *guard = tx_state;
            }
            Ok(report)
        })
    }

    fn commit_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<TransactionState, EngineError>> {
        let tx_state_ref = Arc::clone(&self.tx_state);
        Box::pin(async move {
            let tx_state = self
                .dispatch(|reply| SqliteCommand::CommitTx { reply })
                .await?;
            if let Ok(mut guard) = tx_state_ref.lock() {
                *guard = tx_state;
            }
            Ok(tx_state)
        })
    }

    fn rollback_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<TransactionState, EngineError>> {
        let tx_state_ref = Arc::clone(&self.tx_state);
        Box::pin(async move {
            let tx_state = self
                .dispatch(|reply| SqliteCommand::RollbackTx { reply })
                .await?;
            if let Ok(mut guard) = tx_state_ref.lock() {
                *guard = tx_state;
            }
            Ok(tx_state)
        })
    }

    fn execute_streaming<'a>(
        &'a mut self,
        sql: &'a str,
        limits: BatchLimits,
        sink: &'a mut dyn BatchSink,
    ) -> BoxFuture<'a, Result<StreamFinishSummary, EngineError>> {
        let sql = sql.to_owned();
        let interrupt = Arc::clone(&self.cancel_handle.interrupt_handle);
        Box::pin(async move {
            let (batch_tx, mut batch_rx) = mpsc::channel::<TypedBatch>(2);
            let (reply_tx, reply_rx) = oneshot::channel();
            self.cmd_tx
                .send(SqliteCommand::ExecuteStreaming {
                    sql,
                    limits,
                    batch_tx,
                    reply: reply_tx,
                })
                .await
                .map_err(|_| {
                    EngineError::new(
                        ErrorCategory::Network,
                        ExecutionPhase::Execute,
                        KnownEffect::None,
                        false,
                        "SQLite 会话线程已关闭。",
                        "请重新连接。",
                    )
                })?;

            let mut stopped_truncated = false;
            let mut stopped_cancelled = false;
            while let Some(batch) = batch_rx.recv().await {
                match sink.send_batch(batch).await? {
                    BatchFlow::Continue => {}
                    BatchFlow::StopTruncated => {
                        stopped_truncated = true;
                        interrupt.interrupt();
                        break;
                    }
                    BatchFlow::StopCancelled => {
                        stopped_cancelled = true;
                        interrupt.interrupt();
                        break;
                    }
                }
            }
            drop(batch_rx);

            let mut summary = reply_rx.await.map_err(|_| {
                EngineError::new(
                    ErrorCategory::Internal,
                    ExecutionPhase::Stream,
                    KnownEffect::None,
                    false,
                    "SQLite 流式执行线程未返回结束摘要。",
                    "请重新执行查询。",
                )
            })??;
            if stopped_truncated {
                summary.truncated = true;
                summary.cancelled = false;
            } else if stopped_cancelled {
                summary.cancelled = true;
            }
            Ok(summary)
        })
    }

    fn fetch_cell_full_value<'a>(
        &'a mut self,
        row_id: &'a RowIdentity,
        column_name: &'a str,
        max_bytes: usize,
    ) -> BoxFuture<'a, Result<TypedValue, EngineError>> {
        let row_id = row_id.clone();
        let column_name = column_name.to_owned();
        Box::pin(async move {
            self.dispatch(|reply| SqliteCommand::FetchCellFullValue {
                row_id,
                column_name,
                max_bytes,
                reply,
            })
            .await
        })
    }

    fn begin_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>> {
        Box::pin(async move {
            self.dispatch(|reply| SqliteCommand::BeginApplyTx { reply })
                .await
        })
    }

    fn lock_and_read_row_for_update<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
        row_identity: &'a RowIdentity,
        columns_to_read: &'a [String],
    ) -> BoxFuture<'a, Result<Option<Vec<NamedTypedValue>>, EngineError>> {
        let target = target.clone();
        let row_identity = row_identity.clone();
        let columns_to_read = columns_to_read.to_vec();
        Box::pin(async move {
            self.dispatch(|reply| SqliteCommand::ReadRowByPk {
                target,
                row_identity,
                columns_to_read,
                reply,
            })
            .await
        })
    }

    fn read_row_by_pk_readonly<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
        row_identity: &'a RowIdentity,
        columns_to_read: &'a [String],
    ) -> BoxFuture<'a, Result<Option<Vec<NamedTypedValue>>, EngineError>> {
        let target = target.clone();
        let row_identity = row_identity.clone();
        let columns_to_read = columns_to_read.to_vec();
        Box::pin(async move {
            self.dispatch(|reply| SqliteCommand::ReadRowByPk {
                target,
                row_identity,
                columns_to_read,
                reply,
            })
            .await
        })
    }

    fn execute_row_update<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
        row_identity: &'a RowIdentity,
        changed_cells: &'a [NamedTypedValue],
    ) -> BoxFuture<'a, Result<u64, EngineError>> {
        let target = target.clone();
        let row_identity = row_identity.clone();
        let changed_cells = changed_cells.to_vec();
        Box::pin(async move {
            self.dispatch(|reply| SqliteCommand::ExecuteRowUpdate {
                target,
                row_identity,
                changed_cells,
                reply,
            })
            .await
        })
    }

    fn execute_row_delete<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
        row_identity: &'a RowIdentity,
    ) -> BoxFuture<'a, Result<u64, EngineError>> {
        let target = target.clone();
        let row_identity = row_identity.clone();
        Box::pin(async move {
            self.dispatch(|reply| SqliteCommand::ExecuteRowDelete {
                target,
                row_identity,
                reply,
            })
            .await
        })
    }

    fn execute_row_insert<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
        cells: &'a [NamedTypedValue],
    ) -> BoxFuture<'a, Result<u64, EngineError>> {
        let target = target.clone();
        let cells = cells.to_vec();
        Box::pin(async move {
            self.dispatch(|reply| SqliteCommand::ExecuteRowInsert {
                target,
                cells,
                reply,
            })
            .await
        })
    }

    fn execute_batch_insert<'a>(
        &'a mut self,
        target: &'a ObjectIdentity,
        column_names: &'a [String],
        rows: &'a [Vec<TypedValue>],
        conflict_strategy: ImportConflictStrategy,
    ) -> BoxFuture<'a, Result<u64, EngineError>> {
        let target = target.clone();
        let column_names = column_names.to_vec();
        let rows = rows.to_vec();
        Box::pin(async move {
            self.dispatch(|reply| SqliteCommand::ExecuteBatchInsert {
                target,
                column_names,
                rows,
                conflict_strategy,
                reply,
            })
            .await
        })
    }

    fn commit_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>> {
        Box::pin(async move {
            self.dispatch(|reply| SqliteCommand::CommitApplyTx { reply })
                .await
        })
    }

    fn rollback_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>> {
        Box::pin(async move {
            self.dispatch(|reply| SqliteCommand::RollbackApplyTx { reply })
                .await
        })
    }

    fn probe_reusable<'a>(&'a mut self) -> BoxFuture<'a, bool> {
        Box::pin(async move {
            let (tx, rx) = oneshot::channel();
            if self
                .cmd_tx
                .send(SqliteCommand::ProbeReusable { reply: tx })
                .await
                .is_err()
            {
                return false;
            }
            rx.await.unwrap_or(false)
        })
    }

    fn close(mut self: Box<Self>) -> BoxFuture<'static, Result<(), EngineError>> {
        Box::pin(async move {
            self.closed.store(true, Ordering::SeqCst);
            let (tx, rx) = oneshot::channel();
            let _ = self.cmd_tx.send(SqliteCommand::Close { reply: tx }).await;
            let _ = rx.await;
            if let Some(join) = self.worker_join.take() {
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = join.join();
                })
                .await;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tableray_domain::{
        CapabilityLevel, ColumnEditMode, CreateTableDraft, DialectDdlPlanner,
        DialectSqlDumpEmitter, DraftAddColumn, DraftAlterColumn, DraftCreateColumn,
        EphemeralCredential, ExecScope, FilterCondition, SchemaRiskLevel, SqlExportOptions,
        SupportTier, TableSchemaDraft, split_sql_statements,
    };

    fn local_req(
        path: &Path,
        safety_profile: SafetyProfile,
        open_read_only: bool,
        create_if_missing: bool,
    ) -> SessionConnectRequest {
        SessionConnectRequest {
            connection_id: ConnectionId("conn_sqlite_test".to_owned()),
            config_revision: 1,
            engine_kind: EngineKind::Sqlite,
            endpoint: ConnectionEndpoint::LocalFile {
                file_path: path.to_string_lossy().into_owned(),
                open_read_only,
                create_if_missing,
                enable_foreign_keys: true,
                busy_timeout_ms: 5_000,
            },
            credential: EphemeralCredential::new(String::new()),
            database: Some("main".to_owned()),
            schema: None,
            ssh_credential: None,
            safety_profile,
            purpose: SessionPurpose::Query,
            timezone_policy: None,
        }
    }

    fn table_id(name: &str) -> ObjectIdentity {
        ObjectIdentity {
            connection_id: ConnectionId("conn_sqlite_test".to_owned()),
            config_revision: 1,
            account_context: "local_file:test".to_owned(),
            database: "main".to_owned(),
            schema: None,
            object_type: ObjectType::Table,
            object_name: name.to_owned(),
        }
    }

    #[tokio::test]
    async fn read_only_guard_forbids_implicit_file_creation_and_blocks_writes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("missing.sqlite");

        // Must fail without creating file under ReadOnlyGuard even if create_if_missing=true.
        let err = SqliteSession::connect(
            local_req(&missing, SafetyProfile::ReadOnlyGuard, false, true),
            SessionGeneration(1),
        )
        .await
        .err()
        .expect("missing file should be rejected");
        assert_eq!(err.category, ErrorCategory::Network);
        assert!(!missing.exists(), "must not implicitly create file");

        // Seed a real file first.
        let db_path = dir.path().join("app.sqlite");
        let conn = Connection::open(&db_path).expect("seed");
        conn.execute_batch(
            "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
             INSERT INTO items VALUES (1, 'alpha');",
        )
        .expect("seed schema");
        drop(conn);

        let mut ro_sess = SqliteSession::connect(
            local_req(&db_path, SafetyProfile::ReadOnlyGuard, false, false),
            SessionGeneration(2),
        )
        .await
        .expect("open ro");
        let cap = ro_sess.inspect_capabilities().await.expect("caps");
        assert_eq!(cap.support_tier, SupportTier::Tier1Verified);
        assert!(cap.server_read_only_enforced);
        assert_eq!(cap.row_edit, CapabilityLevel::ReadOnly);

        let spans = split_sql_statements(
            EngineKind::Sqlite,
            "INSERT INTO items VALUES (2, 'blocked');",
            ExecScope::AllStatements,
        )
        .expect("split");
        let report = ro_sess
            .execute_statements_multi(&spans, None, 4096)
            .await
            .expect("multi");
        let write_err = report.error.expect("write should fail on RO connection");
        assert_eq!(write_err.category, ErrorCategory::Permission);
        Box::new(ro_sess).close().await.expect("close");
    }

    #[tokio::test]
    async fn end_to_end_browse_generated_cols_apply_and_schema_snapshot() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = dir.path().join("e2e.sqlite");
        let conn = Connection::open(&db_path).expect("seed");
        conn.execute_batch(
            "CREATE TABLE orders (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                sku TEXT NOT NULL,
                price REAL NOT NULL,
                qty INTEGER NOT NULL DEFAULT 1,
                total REAL GENERATED ALWAYS AS (price * qty) STORED,
                payload BLOB
            );
            CREATE INDEX idx_orders_sku ON orders (sku);
            CREATE TABLE no_pk_logs (msg TEXT);
            INSERT INTO orders (id, sku, price, qty, payload) VALUES (1, 'A-100', 12.5, 2, X'deadbeef');
            INSERT INTO orders (id, sku, price, qty, payload) VALUES (2, 'B-200', 9.25, 3, NULL);",
        )
        .expect("seed");
        drop(conn);

        let mut sess = SqliteSession::connect(
            local_req(&db_path, SafetyProfile::Standard, false, false),
            SessionGeneration(10),
        )
        .await
        .expect("connect");

        let dbs = sess.list_databases().await.expect("dbs");
        assert!(dbs.iter().any(|d| d.name == "main"));

        let objs = sess
            .list_objects(
                &ConnectionId("conn_sqlite_test".to_owned()),
                1,
                "main",
                None,
            )
            .await
            .expect("objs");
        assert_eq!(objs.len(), 2);

        // Generated column must be ReadOnly; BLOB must be NullOnlyWhenNullable.
        let orders_id = table_id("orders");
        let edit_cap = sess
            .describe_table_edit_capability(&orders_id)
            .await
            .expect("edit cap");
        assert!(edit_cap.editable);
        let total_col = edit_cap
            .columns
            .iter()
            .find(|c| c.meta.name == "total")
            .expect("total col");
        assert!(total_col.is_generated);
        assert!(matches!(
            total_col.edit_mode,
            ColumnEditMode::ReadOnly { .. }
        ));
        let payload_col = edit_cap
            .columns
            .iter()
            .find(|c| c.meta.name == "payload")
            .expect("payload col");
        assert!(matches!(
            payload_col.edit_mode,
            ColumnEditMode::NullOnlyWhenNullable { .. }
        ));

        // Table without explicit PK must be non-editable.
        let no_pk_cap = sess
            .describe_table_edit_capability(&table_id("no_pk_logs"))
            .await
            .expect("no pk cap");
        assert!(!no_pk_cap.editable);

        // Parameterized browse with filter
        let key_info = sess.describe_table_keys(&orders_id).await.expect("keys");
        let page = sess
            .browse_table(
                &BrowseSpec {
                    target: orders_id.clone(),
                    filters: vec![FilterCondition {
                        column_name: "sku".to_owned(),
                        operator: FilterOperator::Eq,
                        value: Some(TypedValue::Text("A-100".to_owned())),
                    }],
                    sorts: Vec::new(),
                    page_size: 10,
                    page_offset: 0,
                    cursor_pk_values: None,
                },
                &key_info,
                4096,
            )
            .await
            .expect("browse");
        assert_eq!(page.rows.len(), 1);
        assert_eq!(page.rows[0].values[0], TypedValue::Int64(1));
        assert_eq!(
            page.rows[0].values[4],
            TypedValue::Decimal {
                raw: "25".to_owned(),
                scale: 0
            }
        );
        assert_eq!(
            page.rows[0].values[5],
            TypedValue::Blob {
                bytes: vec![0xde, 0xad, 0xbe, 0xef],
                total_len: 4
            }
        );

        // ADR-0001 BEGIN IMMEDIATE row update + readback + commit
        let row_id = RowIdentity {
            target: orders_id.clone(),
            pk_values: vec![NamedTypedValue {
                column_name: "id".to_owned(),
                value: TypedValue::Int64(1),
            }],
        };
        sess.begin_apply_tx().await.expect("begin immediate");
        let locked = sess
            .lock_and_read_row_for_update(
                &orders_id,
                &row_id,
                &["sku".to_owned(), "qty".to_owned()],
            )
            .await
            .expect("lock read")
            .expect("row exists");
        assert_eq!(locked[1].value, TypedValue::Int64(2));
        let updated = sess
            .execute_row_update(
                &orders_id,
                &row_id,
                &[NamedTypedValue {
                    column_name: "qty".to_owned(),
                    value: TypedValue::Int64(5),
                }],
            )
            .await
            .expect("update");
        assert_eq!(updated, 1);
        sess.commit_apply_tx().await.expect("commit");

        let after = sess
            .read_row_by_pk_readonly(&orders_id, &row_id, &["qty".to_owned()])
            .await
            .expect("readback")
            .expect("row");
        assert_eq!(after[0].value, TypedValue::Int64(5));

        // Batch insert with SkipDuplicate
        let inserted = sess
            .execute_batch_insert(
                &orders_id,
                &[
                    "id".to_owned(),
                    "sku".to_owned(),
                    "price".to_owned(),
                    "qty".to_owned(),
                ],
                &[
                    vec![
                        TypedValue::Int64(1),
                        TypedValue::Text("DUP".to_owned()),
                        TypedValue::Decimal {
                            raw: "1.0".to_owned(),
                            scale: 1,
                        },
                        TypedValue::Int64(1),
                    ],
                    vec![
                        TypedValue::Int64(3),
                        TypedValue::Text("C-300".to_owned()),
                        TypedValue::Decimal {
                            raw: "5.5".to_owned(),
                            scale: 1,
                        },
                        TypedValue::Int64(2),
                    ],
                ],
                ImportConflictStrategy::InsertIgnore,
            )
            .await
            .expect("batch insert");
        assert_eq!(inserted, 1);

        // Schema snapshot + SQL dump + DDL planner
        let snap = sess
            .capture_table_schema_snapshot(&orders_id)
            .await
            .expect("snapshot");
        assert_eq!(snap.columns.len(), 6);
        assert!(snap.indexes.iter().any(|i| i.name == "idx_orders_sku"));
        let (ddl_sql, _) = crate::SqliteSqlDumpEmitter
            .emit_table_ddl(
                &snap,
                &SqlExportOptions::quick_dump(
                    EngineKind::Sqlite,
                    tableray_domain::SqlDumpContent::StructureAndData,
                ),
            )
            .expect("dump ddl");
        assert!(ddl_sql.contains("CREATE TABLE orders"));

        Box::new(sess).close().await.expect("close");
    }

    #[tokio::test]
    async fn interrupt_handle_cancels_long_running_recursive_query() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = dir.path().join("cancel.sqlite");
        let mut sess = SqliteSession::connect(
            local_req(&db_path, SafetyProfile::Standard, false, true),
            SessionGeneration(20),
        )
        .await
        .expect("connect");

        let cancel_handle = sess.cancel_handle();
        let canceller = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(40)).await;
            cancel_handle.cancel_in_flight().await.expect("cancel")
        });

        let spans = split_sql_statements(
            EngineKind::Sqlite,
            "WITH RECURSIVE cnt(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM cnt WHERE x < 50000000) SELECT count(*) FROM cnt;",
            ExecScope::AllStatements,
        )
        .expect("split");
        let report = sess
            .execute_statements_multi(&spans, None, 4096)
            .await
            .expect("multi");
        let outcome = canceller.await.expect("join");
        assert_eq!(outcome, CancelDispatchOutcome::Dispatched);
        let err = report.error.expect("query should be interrupted");
        assert_eq!(err.category, ErrorCategory::Cancelled);

        assert!(sess.probe_reusable().await);
        Box::new(sess).close().await.expect("close");
    }

    #[test]
    fn sqlite_ddl_planner_compiles_safe_and_high_risk_rebuild_steps() {
        let planner = crate::SqliteDdlPlanner;
        let create = planner
            .compile_create_table_steps(
                &CreateTableDraft {
                    target: table_id("users"),
                    engine_kind: EngineKind::Sqlite,
                    comment: None,
                    engine: None,
                    charset: None,
                    collation: None,
                    columns: vec![
                        DraftCreateColumn {
                            name: "id".to_owned(),
                            data_type: "INTEGER".to_owned(),
                            nullable: false,
                            is_primary_key: true,
                            auto_increment_or_identity: true,
                            default_value: tableray_domain::ColumnDefaultKind::None,
                            comment: None,
                        },
                        DraftCreateColumn {
                            name: "email".to_owned(),
                            data_type: "TEXT".to_owned(),
                            nullable: false,
                            is_primary_key: false,
                            auto_increment_or_identity: false,
                            default_value: tableray_domain::ColumnDefaultKind::None,
                            comment: None,
                        },
                    ],
                },
                None,
                None,
            )
            .expect("create");
        assert!(create.steps[0].sql.contains("PRIMARY KEY AUTOINCREMENT"));

        let alter = planner
            .compile_alter_table_steps(
                None,
                &TableSchemaDraft {
                    target: table_id("users"),
                    engine_kind: EngineKind::Sqlite,
                    base_snapshot_revision: 1,
                    base_schema_digest: "abc".to_owned(),
                    alter_table: None,
                    add_columns: vec![DraftAddColumn {
                        name: "nickname".to_owned(),
                        data_type: "TEXT".to_owned(),
                        nullable: true,
                        default_value: tableray_domain::ColumnDefaultKind::None,
                        auto_increment_or_identity: false,
                        charset: None,
                        collation: None,
                        comment: None,
                        position: tableray_domain::ColumnPosition::End,
                    }],
                    alter_columns: vec![DraftAlterColumn {
                        original_name: "email".to_owned(),
                        new_name: "email".to_owned(),
                        data_type: "VARCHAR(255)".to_owned(),
                        nullable: false,
                        default_value: tableray_domain::ColumnDefaultKind::None,
                        charset: None,
                        collation: None,
                        comment: None,
                        data_type_changed: true,
                        nullable_changed: false,
                        default_changed: false,
                        comment_changed: false,
                        charset_or_collation_changed: false,
                        preserve_auto_increment: false,
                        preserve_on_update: None,
                        is_generated_column: false,
                    }],
                    drop_columns: Vec::new(),
                    add_indexes: Vec::new(),
                    drop_indexes: Vec::new(),
                },
                None,
                None,
            )
            .expect("alter");
        assert_eq!(alter.steps.len(), 2);
        assert_eq!(alter.steps[0].risk_level, SchemaRiskLevel::Low);
        assert_eq!(alter.steps[1].risk_level, SchemaRiskLevel::High);
        assert!(alter.steps[1].sql.contains("12 步"));
    }
}
