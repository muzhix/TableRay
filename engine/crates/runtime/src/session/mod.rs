use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tableray_domain::{
    BatchLimits, BrowsePageResult, BrowseSpec, CancelDispatchOutcome, CapabilityMatrix,
    ConnectionId, DEFAULT_PREVIEW_THRESHOLD_BYTES, DatabaseDriver, DatabaseEntry, DriverSession,
    EngineError, EngineKind, ErrorCategory, ExecutionPhase, KnownEffect,
    MultiResultExecutionReport, ObjectIdentity, ObjectSummary, RowIdentity, RunState,
    SchemaNamespaceEntry, SessionConnectRequest, SessionGeneration, SessionPurpose,
    SqlStatementSpan, TableEditCapability, TableKeyInfo, TransactionState, TypedBatch, TypedValue,
    VerificationScope, VerificationSourceKind,
};
use tokio::sync::{mpsc, oneshot};

use crate::query::{BoundedChannelSink, LiveRunState, RunHandle, RunRegistry};
use crate::storage::LocalStore;

/// Handle returned when a physical database session is opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionHandle {
    pub session_id: u64,
    pub session_gen: SessionGeneration,
    pub engine_kind: EngineKind,
    pub purpose: SessionPurpose,
    pub session_tz: String,
    pub backend_id: String,
}

/// Receipt returned immediately by `cancel_run`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CancelReceipt {
    pub run_id: u64,
    pub session_gen: SessionGeneration,
    pub state: RunState,
    pub outcome: CancelDispatchOutcome,
}

/// Outcome returned by `close_session`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloseOutcome {
    pub session_id: u64,
    pub closed: bool,
}

/// Live status snapshot of a physical session (`Query` / `Browse` / `Metadata`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionStatusSnapshot {
    pub session_id: u64,
    pub session_gen: SessionGeneration,
    pub engine_kind: EngineKind,
    pub purpose: SessionPurpose,
    pub transaction_state: TransactionState,
    pub current_database: Option<String>,
    pub current_search_path: Option<String>,
    pub session_tz: String,
    pub disconnected_transaction_lost: bool,
}

enum SessionCommand {
    ExecuteQuery {
        sql: String,
        limits: BatchLimits,
        run: Arc<LiveRunState>,
        batch_tx: mpsc::Sender<TypedBatch>,
    },
    FetchCellFullValue {
        row_id: RowIdentity,
        column_name: String,
        max_bytes: usize,
        reply: oneshot::Sender<Result<TypedValue, EngineError>>,
    },
    InspectCapabilities {
        reply: oneshot::Sender<Result<CapabilityMatrix, EngineError>>,
    },
    ListDatabases {
        reply: oneshot::Sender<Result<Vec<DatabaseEntry>, EngineError>>,
    },
    ListSchemas {
        database: String,
        reply: oneshot::Sender<Result<Vec<SchemaNamespaceEntry>, EngineError>>,
    },
    ListObjects {
        connection_id: ConnectionId,
        config_revision: u64,
        database: String,
        schema: Option<String>,
        reply: oneshot::Sender<Result<Vec<ObjectSummary>, EngineError>>,
    },
    DescribeTableKeys {
        target: ObjectIdentity,
        reply: oneshot::Sender<Result<TableKeyInfo, EngineError>>,
    },
    DescribeTableEditCapability {
        target: ObjectIdentity,
        reply: oneshot::Sender<Result<TableEditCapability, EngineError>>,
    },
    CaptureTableSchemaSnapshot {
        target: ObjectIdentity,
        reply: oneshot::Sender<Result<tableray_domain::TableSchemaSnapshot, EngineError>>,
    },
    BrowseTable {
        spec: BrowseSpec,
        reply: oneshot::Sender<Result<BrowsePageResult, EngineError>>,
    },
    ExecuteSqlMulti {
        statements: Vec<SqlStatementSpan>,
        row_cap: Option<u64>,
        reply: oneshot::Sender<Result<MultiResultExecutionReport, EngineError>>,
    },
    CommitTx {
        reply: oneshot::Sender<Result<TransactionState, EngineError>>,
    },
    RollbackTx {
        reply: oneshot::Sender<Result<TransactionState, EngineError>>,
    },
    GetStatus {
        reply: oneshot::Sender<SessionStatusSnapshot>,
    },
    Close {
        reply: oneshot::Sender<Result<(), EngineError>>,
    },
}

struct SessionSlot {
    connection_id: ConnectionId,
    engine_kind: EngineKind,
    purpose: SessionPurpose,
    current_gen: Arc<AtomicU64>,
    busy: Arc<AtomicBool>,
    dispatch_frozen: Arc<AtomicBool>,
    cmd_tx: mpsc::Sender<SessionCommand>,
    active_run: Arc<Mutex<Option<Arc<LiveRunState>>>>,
}

/// Registry owning isolated physical sessions (`Browse` / `Query` / `Metadata` / `Apply` / `Control`),
/// each driven by a strictly serial Tokio `SessionActor`.
pub struct SessionRegistry {
    drivers: HashMap<EngineKind, Arc<dyn DatabaseDriver>>,
    store: Arc<LocalStore>,
    next_session_id: AtomicU64,
    sessions: Mutex<HashMap<u64, Arc<SessionSlot>>>,
    cached_capabilities: Mutex<HashMap<ConnectionId, CapabilityMatrix>>,
    runs: Arc<RunRegistry>,
    max_inflight_batches: usize,
}

impl SessionRegistry {
    #[must_use]
    pub fn new(
        drivers: Vec<Arc<dyn DatabaseDriver>>,
        store: Arc<LocalStore>,
        runs: Arc<RunRegistry>,
        max_inflight_batches: usize,
    ) -> Self {
        let mut map = HashMap::new();
        for drv in drivers {
            map.insert(drv.descriptor().engine_kind, drv);
        }
        Self {
            drivers: map,
            store,
            next_session_id: AtomicU64::new(1),
            sessions: Mutex::new(HashMap::new()),
            cached_capabilities: Mutex::new(HashMap::new()),
            runs,
            max_inflight_batches: max_inflight_batches.max(1),
        }
    }

    #[must_use]
    pub fn drivers_map(&self) -> &HashMap<EngineKind, Arc<dyn DatabaseDriver>> {
        &self.drivers
    }

    #[must_use]
    pub fn cached_capability_for_connection(
        &self,
        connection_id: &ConnectionId,
    ) -> Option<CapabilityMatrix> {
        self.cached_capabilities
            .lock()
            .expect("cached_capabilities lock")
            .get(connection_id)
            .cloned()
    }

    pub fn cache_capability_for_connection(
        &self,
        connection_id: ConnectionId,
        matrix: CapabilityMatrix,
    ) {
        self.cached_capabilities
            .lock()
            .expect("cached_capabilities lock")
            .insert(connection_id, matrix);
    }

    pub async fn open_session(
        &self,
        req: SessionConnectRequest,
    ) -> Result<SessionHandle, EngineError> {
        let driver = self.drivers.get(&req.engine_kind).cloned().ok_or_else(|| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                format!("No registered driver for engine {:?}", req.engine_kind),
                "Verify the engine was initialized with MySQL and PostgreSQL drivers.",
            )
        })?;

        let initial_gen = SessionGeneration(1);
        let connect_template = req.clone();
        let conn_id = req.connection_id.clone();
        let physical = driver.connect(req, initial_gen).await?;

        if let Some(caps) = physical.cached_capability_matrix() {
            self.cache_capability_for_connection(conn_id.clone(), caps);
        }

        let session_id = self.next_session_id.fetch_add(1, Ordering::Relaxed);
        let handle = SessionHandle {
            session_id,
            session_gen: physical.session_gen(),
            engine_kind: physical.engine_kind(),
            purpose: physical.purpose(),
            session_tz: physical.session_tz().to_owned(),
            backend_id: physical.backend_id(),
        };

        let current_gen = Arc::new(AtomicU64::new(initial_gen.0));
        let busy = Arc::new(AtomicBool::new(false));
        let dispatch_frozen = Arc::new(AtomicBool::new(false));
        let active_run = Arc::new(Mutex::new(None));
        let (cmd_tx, cmd_rx) = mpsc::channel(16);

        let slot = Arc::new(SessionSlot {
            connection_id: conn_id,
            engine_kind: handle.engine_kind,
            purpose: handle.purpose,
            current_gen: Arc::clone(&current_gen),
            busy: Arc::clone(&busy),
            dispatch_frozen: Arc::clone(&dispatch_frozen),
            cmd_tx,
            active_run: Arc::clone(&active_run),
        });

        tokio::spawn(run_session_actor(
            session_id,
            driver,
            Arc::clone(&self.store),
            connect_template,
            Some(physical),
            current_gen,
            busy,
            dispatch_frozen,
            active_run,
            cmd_rx,
        ));

        {
            let mut guard = self.sessions.lock().expect("sessions lock");
            guard.insert(session_id, slot);
        }

        tracing::info!(
            phase = "open_session",
            session_id,
            session_gen = handle.session_gen.0,
            engine_kind = handle.engine_kind.as_slug(),
            purpose = ?handle.purpose,
            "Opened isolated physical session"
        );

        Ok(handle)
    }

    pub fn start_query(
        &self,
        session_id: u64,
        sql: String,
        limits: BatchLimits,
    ) -> Result<RunHandle, EngineError> {
        let slot = self.require_slot(session_id)?;

        if slot.dispatch_frozen.load(Ordering::SeqCst) {
            return Err(EngineError::new(
                ErrorCategory::Cancelled,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                true,
                "Session is finishing cancellation cleanup before accepting the next query.",
                "Wait for the cancelled run to reach its terminal state, then retry.",
            ));
        }

        if slot
            .busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                true,
                "Session is already executing a query (sessions execute serially).",
                "Wait for the active query to finish or cancel it before starting another.",
            ));
        }

        let session_gen = SessionGeneration(slot.current_gen.load(Ordering::SeqCst));
        let (run, batch_tx) =
            self.runs
                .create_run(session_id, session_gen, self.max_inflight_batches);
        let run_handle = RunHandle {
            run_id: run.run_id,
            session_id,
            session_gen,
        };

        {
            let mut active = slot.active_run.lock().expect("active run lock");
            *active = Some(Arc::clone(&run));
        }

        if slot
            .cmd_tx
            .try_send(SessionCommand::ExecuteQuery {
                sql,
                limits,
                run,
                batch_tx,
            })
            .is_err()
        {
            slot.busy.store(false, Ordering::SeqCst);
            self.runs.close_run(run_handle.run_id);
            return Err(EngineError::new(
                ErrorCategory::Network,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                "Session actor is closed.",
                "Re-open the session before running queries.",
            ));
        }

        Ok(run_handle)
    }

    /// Race-free cancellation (`blueprint.md §5.3`):
    /// 1. Marks `CancelRequested` & freezes next dispatch on the session;
    /// 2. Checks `session_gen` match to prevent cross-reconnect mis-cancel;
    /// 3. Dispatches dialect-native cancel (`KILL QUERY` / `CancelToken`);
    /// 4. Leaves dispatch frozen until the `SessionActor` finishes draining/rebuilding.
    pub async fn cancel_run(&self, run_id: u64) -> Result<CancelReceipt, EngineError> {
        let run = self.runs.require_run(run_id)?;
        let slot = self.get_slot(run.session_id);

        if !run.mark_cancel_requested() {
            return Ok(CancelReceipt {
                run_id,
                session_gen: run.session_gen,
                state: run.current_state(),
                outcome: CancelDispatchOutcome::AlreadyFinished,
            });
        }

        if let Some(ref slot) = slot {
            slot.dispatch_frozen.store(true, Ordering::SeqCst);
            let live_gen = SessionGeneration(slot.current_gen.load(Ordering::SeqCst));
            if live_gen != run.session_gen {
                return Ok(CancelReceipt {
                    run_id,
                    session_gen: run.session_gen,
                    state: run.current_state(),
                    outcome: CancelDispatchOutcome::BlockedByPolicy {
                        reason: format!(
                            "Stale session_gen (run={} vs live={}); refusing cancel dispatch.",
                            run.session_gen.0, live_gen.0
                        ),
                    },
                });
            }
        }

        // Wait briefly for actor to register cancel_handle if query was just queued.
        let mut handle = run.cancel_handle();
        if handle.is_none() && !run.is_terminal() {
            for _ in 0..20 {
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
                if run.is_terminal() {
                    break;
                }
                handle = run.cancel_handle();
                if handle.is_some() {
                    break;
                }
            }
        }

        if run.is_terminal() {
            return Ok(CancelReceipt {
                run_id,
                session_gen: run.session_gen,
                state: run.current_state(),
                outcome: CancelDispatchOutcome::AlreadyFinished,
            });
        }

        let outcome = if let Some(cancel_handle) = handle {
            if cancel_handle.session_gen() != run.session_gen {
                CancelDispatchOutcome::BlockedByPolicy {
                    reason: "Cancel handle generation mismatch; refusing cancel dispatch."
                        .to_owned(),
                }
            } else {
                cancel_handle.cancel_in_flight().await?
            }
        } else {
            CancelDispatchOutcome::AlreadyFinished
        };

        Ok(CancelReceipt {
            run_id,
            session_gen: run.session_gen,
            state: run.current_state(),
            outcome,
        })
    }

    pub async fn fetch_cell_full_value(
        &self,
        session_id: u64,
        row_id: RowIdentity,
        column_name: String,
        max_bytes: usize,
    ) -> Result<TypedValue, EngineError> {
        let slot = self.require_slot(session_id)?;
        let (reply_tx, reply_rx) = oneshot::channel();
        slot.cmd_tx
            .send(SessionCommand::FetchCellFullValue {
                row_id,
                column_name,
                max_bytes,
                reply: reply_tx,
            })
            .await
            .map_err(|_| {
                EngineError::new(
                    ErrorCategory::Network,
                    ExecutionPhase::Readback,
                    KnownEffect::None,
                    false,
                    "Session closed before full cell value could be fetched.",
                    "Reconnect the session and retry opening the inspector.",
                )
            })?;

        reply_rx.await.map_err(|_| {
            EngineError::new(
                ErrorCategory::Internal,
                ExecutionPhase::Readback,
                KnownEffect::None,
                false,
                "Session actor dropped full-cell-value reply channel.",
                "Retry fetching the cell value.",
            )
        })?
    }

    pub async fn inspect_capabilities(
        &self,
        session_id: u64,
    ) -> Result<CapabilityMatrix, EngineError> {
        let slot = self.require_slot(session_id)?;
        let (reply_tx, reply_rx) = oneshot::channel();
        slot.cmd_tx
            .send(SessionCommand::InspectCapabilities { reply: reply_tx })
            .await
            .map_err(|_| closed_session_err())?;
        let matrix = reply_rx.await.map_err(|_| dropped_reply_err())??;
        self.cache_capability_for_connection(slot.connection_id.clone(), matrix.clone());
        Ok(matrix)
    }

    pub async fn list_databases(&self, session_id: u64) -> Result<Vec<DatabaseEntry>, EngineError> {
        let slot = self.require_slot(session_id)?;
        let (reply_tx, reply_rx) = oneshot::channel();
        slot.cmd_tx
            .send(SessionCommand::ListDatabases { reply: reply_tx })
            .await
            .map_err(|_| closed_session_err())?;
        reply_rx.await.map_err(|_| dropped_reply_err())?
    }

    pub async fn list_schemas(
        &self,
        session_id: u64,
        database: String,
    ) -> Result<Vec<SchemaNamespaceEntry>, EngineError> {
        let slot = self.require_slot(session_id)?;
        let (reply_tx, reply_rx) = oneshot::channel();
        slot.cmd_tx
            .send(SessionCommand::ListSchemas {
                database,
                reply: reply_tx,
            })
            .await
            .map_err(|_| closed_session_err())?;
        reply_rx.await.map_err(|_| dropped_reply_err())?
    }

    pub async fn list_objects(
        &self,
        session_id: u64,
        connection_id: ConnectionId,
        config_revision: u64,
        database: String,
        schema: Option<String>,
    ) -> Result<Vec<ObjectSummary>, EngineError> {
        let slot = self.require_slot(session_id)?;
        let (reply_tx, reply_rx) = oneshot::channel();
        slot.cmd_tx
            .send(SessionCommand::ListObjects {
                connection_id,
                config_revision,
                database,
                schema,
                reply: reply_tx,
            })
            .await
            .map_err(|_| closed_session_err())?;
        reply_rx.await.map_err(|_| dropped_reply_err())?
    }

    pub async fn describe_table_keys(
        &self,
        session_id: u64,
        target: ObjectIdentity,
    ) -> Result<TableKeyInfo, EngineError> {
        let slot = self.require_slot(session_id)?;
        let (reply_tx, reply_rx) = oneshot::channel();
        slot.cmd_tx
            .send(SessionCommand::DescribeTableKeys {
                target,
                reply: reply_tx,
            })
            .await
            .map_err(|_| closed_session_err())?;
        reply_rx.await.map_err(|_| dropped_reply_err())?
    }

    pub async fn describe_table_edit_capability(
        &self,
        session_id: u64,
        target: ObjectIdentity,
    ) -> Result<TableEditCapability, EngineError> {
        let slot = self.require_slot(session_id)?;
        let (reply_tx, reply_rx) = oneshot::channel();
        slot.cmd_tx
            .send(SessionCommand::DescribeTableEditCapability {
                target,
                reply: reply_tx,
            })
            .await
            .map_err(|_| closed_session_err())?;
        reply_rx.await.map_err(|_| dropped_reply_err())?
    }

    pub async fn capture_table_schema_snapshot(
        &self,
        session_id: u64,
        target: ObjectIdentity,
    ) -> Result<tableray_domain::TableSchemaSnapshot, EngineError> {
        let slot = self.require_slot(session_id)?;
        let (reply_tx, reply_rx) = oneshot::channel();
        slot.cmd_tx
            .send(SessionCommand::CaptureTableSchemaSnapshot {
                target,
                reply: reply_tx,
            })
            .await
            .map_err(|_| closed_session_err())?;
        reply_rx.await.map_err(|_| dropped_reply_err())?
    }

    pub async fn browse_table(
        &self,
        session_id: u64,
        spec: BrowseSpec,
    ) -> Result<BrowsePageResult, EngineError> {
        let slot = self.require_slot(session_id)?;
        let (reply_tx, reply_rx) = oneshot::channel();
        slot.cmd_tx
            .send(SessionCommand::BrowseTable {
                spec,
                reply: reply_tx,
            })
            .await
            .map_err(|_| closed_session_err())?;
        reply_rx.await.map_err(|_| dropped_reply_err())?
    }

    pub async fn execute_sql_multi(
        &self,
        session_id: u64,
        statements: Vec<SqlStatementSpan>,
        row_cap: Option<u64>,
    ) -> Result<MultiResultExecutionReport, EngineError> {
        let slot = self.require_slot(session_id)?;
        if slot.dispatch_frozen.load(Ordering::SeqCst) {
            return Err(EngineError::new(
                ErrorCategory::Cancelled,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                true,
                "会话正在完成取消清理，请稍后再运行下一条 SQL。",
                "等待原查询达到终态后重试。",
            ));
        }
        let (reply_tx, reply_rx) = oneshot::channel();
        slot.cmd_tx
            .send(SessionCommand::ExecuteSqlMulti {
                statements,
                row_cap,
                reply: reply_tx,
            })
            .await
            .map_err(|_| closed_session_err())?;
        reply_rx.await.map_err(|_| dropped_reply_err())?
    }

    pub async fn commit_tx(&self, session_id: u64) -> Result<TransactionState, EngineError> {
        let slot = self.require_slot(session_id)?;
        let (reply_tx, reply_rx) = oneshot::channel();
        slot.cmd_tx
            .send(SessionCommand::CommitTx { reply: reply_tx })
            .await
            .map_err(|_| closed_session_err())?;
        reply_rx.await.map_err(|_| dropped_reply_err())?
    }

    pub async fn rollback_tx(&self, session_id: u64) -> Result<TransactionState, EngineError> {
        let slot = self.require_slot(session_id)?;
        let (reply_tx, reply_rx) = oneshot::channel();
        slot.cmd_tx
            .send(SessionCommand::RollbackTx { reply: reply_tx })
            .await
            .map_err(|_| closed_session_err())?;
        reply_rx.await.map_err(|_| dropped_reply_err())?
    }

    pub async fn session_status(
        &self,
        session_id: u64,
    ) -> Result<SessionStatusSnapshot, EngineError> {
        let slot = self.require_slot(session_id)?;
        let (reply_tx, reply_rx) = oneshot::channel();
        slot.cmd_tx
            .send(SessionCommand::GetStatus { reply: reply_tx })
            .await
            .map_err(|_| closed_session_err())?;
        reply_rx.await.map_err(|_| dropped_reply_err())
    }

    pub async fn close_session(&self, session_id: u64) -> Result<CloseOutcome, EngineError> {
        let slot = {
            let mut guard = self.sessions.lock().expect("sessions lock");
            guard.remove(&session_id)
        };
        let Some(slot) = slot else {
            return Ok(CloseOutcome {
                session_id,
                closed: false,
            });
        };

        // Cancel any active run first so the actor unblocks promptly.
        let active_run = {
            let guard = slot.active_run.lock().expect("active run lock");
            guard.clone()
        };
        if let Some(run) = active_run {
            let _ = self.cancel_run(run.run_id).await;
            self.runs.close_run(run.run_id);
        }

        let (reply_tx, reply_rx) = oneshot::channel();
        if slot
            .cmd_tx
            .send(SessionCommand::Close { reply: reply_tx })
            .await
            .is_ok()
        {
            let _ = reply_rx.await;
        }

        tracing::info!(
            phase = "close_session",
            session_id,
            engine_kind = slot.engine_kind.as_slug(),
            purpose = ?slot.purpose,
            "Closed physical session"
        );

        Ok(CloseOutcome {
            session_id,
            closed: true,
        })
    }

    #[must_use]
    pub fn active_session_count(&self) -> usize {
        let guard = self.sessions.lock().expect("sessions lock");
        guard.len()
    }

    fn get_slot(&self, session_id: u64) -> Option<Arc<SessionSlot>> {
        let guard = self.sessions.lock().expect("sessions lock");
        guard.get(&session_id).cloned()
    }

    fn require_slot(&self, session_id: u64) -> Result<Arc<SessionSlot>, EngineError> {
        self.get_slot(session_id).ok_or_else(|| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!("Unknown or closed session_id {session_id}."),
                "Open a session before executing queries.",
            )
        })
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_session_actor(
    session_id: u64,
    driver: Arc<dyn DatabaseDriver>,
    store: Arc<LocalStore>,
    mut connect_template: SessionConnectRequest,
    mut physical: Option<Box<dyn DriverSession>>,
    current_gen: Arc<AtomicU64>,
    busy: Arc<AtomicBool>,
    dispatch_frozen: Arc<AtomicBool>,
    active_run: Arc<Mutex<Option<Arc<LiveRunState>>>>,
    mut cmd_rx: mpsc::Receiver<SessionCommand>,
) {
    let mut disconnected_tx_lost = false;
    while let Some(cmd) = cmd_rx.recv().await {
        match cmd {
            SessionCommand::ExecuteQuery {
                sql,
                limits,
                run,
                batch_tx,
            } => {
                // Ensure physical session exists (rebuild with incremented session_gen if dirty).
                if physical.is_none() {
                    let next_gen = SessionGeneration(current_gen.load(Ordering::SeqCst));
                    match driver.connect(connect_template.clone(), next_gen).await {
                        Ok(s) => physical = Some(s),
                        Err(err) => {
                            clear_run_guards(&active_run, &busy, &dispatch_frozen);
                            run.emit_failed(0, err);
                            continue;
                        }
                    }
                }

                if run.is_cancel_requested() {
                    clear_run_guards(&active_run, &busy, &dispatch_frozen);
                    run.emit(RunState::Cancelled, 0, Some("已停止".to_owned()));
                    continue;
                }

                let sess = physical.as_mut().expect("physical session initialized");
                run.set_cancel_handle(Some(sess.cancel_handle()));
                run.emit(RunState::Running, 0, None);

                let mut sink = BoundedChannelSink::new(batch_tx, Arc::clone(&run));
                let exec_res = sess.execute_streaming(&sql, limits, &mut sink).await;
                let rows_forwarded = sink.rows_forwarded();
                run.set_cancel_handle(None);

                let (terminal_state, terminal_rows, terminal_msg, terminal_err, need_rebuild) =
                    match exec_res {
                        Ok(summary) => {
                            let dirty = summary.protocol_dirty;
                            if summary.cancelled || run.is_cancel_requested() {
                                (
                                    RunState::Cancelled,
                                    summary.total_rows,
                                    Some("已停止".to_owned()),
                                    None,
                                    dirty,
                                )
                            } else if summary.truncated {
                                (
                                    RunState::Truncated,
                                    summary.total_rows,
                                    Some(format!("已读取 {} 行，结果不完整", summary.total_rows)),
                                    None,
                                    dirty,
                                )
                            } else {
                                (RunState::Completed, summary.total_rows, None, None, dirty)
                            }
                        }
                        Err(err) => {
                            if err.category == ErrorCategory::Cancelled || run.is_cancel_requested()
                            {
                                (
                                    RunState::Cancelled,
                                    rows_forwarded,
                                    Some("已停止".to_owned()),
                                    None,
                                    false,
                                )
                            } else {
                                let dirty = err.category == ErrorCategory::Network
                                    || err.category == ErrorCategory::Protocol;
                                (RunState::Failed, rows_forwarded, None, Some(err), dirty)
                            }
                        }
                    };

                // Complete wire cleanliness verification & guard release BEFORE publishing the terminal
                // RunEvent so any caller awakened by the terminal event can immediately start_query
                // with zero race window.
                if need_rebuild || run.is_cancel_requested() {
                    let reusable = if need_rebuild {
                        false
                    } else if let Some(s) = physical.as_mut() {
                        s.probe_reusable().await
                    } else {
                        false
                    };

                    if !reusable {
                        if let Some(old) = physical.take() {
                            let _ = old.close().await;
                        }
                        let new_gen = current_gen.fetch_add(1, Ordering::SeqCst) + 1;
                        tracing::info!(
                            phase = "session_rebuild",
                            session_id,
                            session_gen = new_gen,
                            "Destroyed dirty physical session; incremented session_gen"
                        );
                    }
                }

                clear_run_guards(&active_run, &busy, &dispatch_frozen);
                drop(sink);

                if let Some(err) = terminal_err {
                    run.emit_failed(terminal_rows, err);
                } else {
                    run.emit(terminal_state, terminal_rows, terminal_msg);
                }
            }
            SessionCommand::FetchCellFullValue {
                row_id,
                column_name,
                max_bytes,
                reply,
            } => {
                let res = match ensure_connected_for_database(
                    &driver,
                    &mut connect_template,
                    &mut physical,
                    &current_gen,
                    disconnected_tx_lost,
                    &row_id.target.database,
                )
                .await
                {
                    Ok(sess) => {
                        sess.fetch_cell_full_value(&row_id, &column_name, max_bytes)
                            .await
                    }
                    Err(err) => Err(err),
                };
                let _ = reply.send(res);
            }
            SessionCommand::InspectCapabilities { reply } => {
                let res = match ensure_connected(
                    &driver,
                    &connect_template,
                    &mut physical,
                    &current_gen,
                    disconnected_tx_lost,
                )
                .await
                {
                    Ok(sess) => sess.inspect_capabilities().await,
                    Err(err) => Err(err),
                };
                let _ = reply.send(res);
            }
            SessionCommand::ListDatabases { reply } => {
                let res = match ensure_connected(
                    &driver,
                    &connect_template,
                    &mut physical,
                    &current_gen,
                    disconnected_tx_lost,
                )
                .await
                {
                    Ok(sess) => sess.list_databases().await,
                    Err(err) => Err(err),
                };
                let _ = reply.send(res);
            }
            SessionCommand::ListSchemas { database, reply } => {
                let res = match ensure_connected_for_database(
                    &driver,
                    &mut connect_template,
                    &mut physical,
                    &current_gen,
                    disconnected_tx_lost,
                    &database,
                )
                .await
                {
                    Ok(sess) => sess.list_schemas(&database).await,
                    Err(err) => Err(err),
                };
                let _ = reply.send(res);
            }
            SessionCommand::ListObjects {
                connection_id,
                config_revision,
                database,
                schema,
                reply,
            } => {
                let res = match ensure_connected_for_database(
                    &driver,
                    &mut connect_template,
                    &mut physical,
                    &current_gen,
                    disconnected_tx_lost,
                    &database,
                )
                .await
                {
                    Ok(sess) => {
                        sess.list_objects(
                            &connection_id,
                            config_revision,
                            &database,
                            schema.as_deref(),
                        )
                        .await
                    }
                    Err(err) => Err(err),
                };
                let _ = reply.send(res);
            }
            SessionCommand::DescribeTableKeys { target, reply } => {
                let res = match ensure_connected_for_database(
                    &driver,
                    &mut connect_template,
                    &mut physical,
                    &current_gen,
                    disconnected_tx_lost,
                    &target.database,
                )
                .await
                {
                    Ok(sess) => sess.describe_table_keys(&target).await,
                    Err(err) => Err(err),
                };
                let _ = reply.send(res);
            }
            SessionCommand::DescribeTableEditCapability { target, reply } => {
                let res = match ensure_connected_for_database(
                    &driver,
                    &mut connect_template,
                    &mut physical,
                    &current_gen,
                    disconnected_tx_lost,
                    &target.database,
                )
                .await
                {
                    Ok(sess) => sess.describe_table_edit_capability(&target).await,
                    Err(err) => Err(err),
                };
                let _ = reply.send(res);
            }
            SessionCommand::CaptureTableSchemaSnapshot { target, reply } => {
                let res = match ensure_connected_for_database(
                    &driver,
                    &mut connect_template,
                    &mut physical,
                    &current_gen,
                    disconnected_tx_lost,
                    &target.database,
                )
                .await
                {
                    Ok(sess) => sess.capture_table_schema_snapshot(&target).await,
                    Err(err) => Err(err),
                };
                let _ = reply.send(res);
            }
            SessionCommand::BrowseTable { spec, reply } => {
                let res = match ensure_connected_for_database(
                    &driver,
                    &mut connect_template,
                    &mut physical,
                    &current_gen,
                    disconnected_tx_lost,
                    &spec.target.database,
                )
                .await
                {
                    Ok(sess) => match sess.describe_table_keys(&spec.target).await {
                        Ok(key_info) => {
                            sess.browse_table(&spec, &key_info, DEFAULT_PREVIEW_THRESHOLD_BYTES)
                                .await
                        }
                        Err(err) => Err(err),
                    },
                    Err(err) => Err(err),
                };
                let _ = reply.send(res);
            }
            SessionCommand::ExecuteSqlMulti {
                statements,
                row_cap,
                reply,
            } => {
                let res = match ensure_connected(
                    &driver,
                    &connect_template,
                    &mut physical,
                    &current_gen,
                    disconnected_tx_lost,
                )
                .await
                {
                    Ok(sess) => {
                        let was_in_tx = matches!(
                            sess.transaction_state(),
                            TransactionState::InTransaction
                                | TransactionState::InTransactionAborted
                        );
                        let combined_sql = statements
                            .iter()
                            .map(|s| s.text.as_str())
                            .collect::<Vec<_>>()
                            .join(";\n");
                        let mut report_res = sess
                            .execute_statements_multi(
                                &statements,
                                row_cap,
                                DEFAULT_PREVIEW_THRESHOLD_BYTES,
                            )
                            .await;
                        if let Ok(ref mut report) = report_res {
                            let active_db = report
                                .current_database
                                .clone()
                                .or_else(|| connect_template.database.clone())
                                .unwrap_or_default();
                            if report.disconnected_unknown
                                || (was_in_tx
                                    && report
                                        .error
                                        .as_ref()
                                        .is_some_and(|e| e.category == ErrorCategory::Network))
                            {
                                disconnected_tx_lost = was_in_tx;
                                if let Some(old) = physical.take() {
                                    let _ = old.close().await;
                                }
                                let summary_json = serde_json::json!({
                                    "schema_v": 1,
                                    "session_id": session_id,
                                    "sql_preview": combined_sql.chars().take(160).collect::<String>(),
                                    "note": "手写 SQL 执行或活动事务期间连接断开，结果待核实"
                                })
                                .to_string();
                                if let Ok(item) = store.create_verification_item(
                                    VerificationSourceKind::QueryRun,
                                    format!(
                                        "sess_{session_id}_gen_{}",
                                        current_gen.load(Ordering::SeqCst)
                                    ),
                                    VerificationScope::Database {
                                        connection_id: connect_template.connection_id.clone(),
                                        database: active_db.clone(),
                                    },
                                    summary_json,
                                ) {
                                    report.created_verification_id = Some(item.verification_id);
                                }
                            }

                            let status_str = if report.created_verification_id.is_some() {
                                "unknown_after_disconnect"
                            } else if report.error.is_some() {
                                "failed"
                            } else {
                                "completed"
                            };
                            let total_rows: Option<u64> = if report.result_sets.is_empty() {
                                None
                            } else {
                                Some(
                                    report
                                        .result_sets
                                        .iter()
                                        .map(|rs| rs.rows.len() as u64)
                                        .sum(),
                                )
                            };
                            let error_summary = report
                                .error
                                .as_ref()
                                .map(|e| e.ui_detail.chars().take(240).collect::<String>());
                            let _ = store.record_query_history(
                                connect_template.safety_profile,
                                connect_template.connection_id.clone(),
                                active_db,
                                report.current_search_path.clone(),
                                combined_sql,
                                status_str.to_owned(),
                                report.duration_ms,
                                total_rows,
                                error_summary,
                                report.created_verification_id.clone(),
                            );
                        }
                        report_res
                    }
                    Err(err) => Err(err),
                };
                let _ = reply.send(res);
            }
            SessionCommand::CommitTx { reply } => {
                let res = match physical.as_mut() {
                    Some(sess) => sess.commit_tx().await,
                    None => Err(disconnected_tx_lost_err()),
                };
                let _ = reply.send(res);
            }
            SessionCommand::RollbackTx { reply } => {
                let res = match physical.as_mut() {
                    Some(sess) => sess.rollback_tx().await,
                    None => Err(disconnected_tx_lost_err()),
                };
                let _ = reply.send(res);
            }
            SessionCommand::GetStatus { reply } => {
                let snapshot = if let Some(sess) = physical.as_ref() {
                    SessionStatusSnapshot {
                        session_id,
                        session_gen: sess.session_gen(),
                        engine_kind: sess.engine_kind(),
                        purpose: sess.purpose(),
                        transaction_state: sess.transaction_state(),
                        current_database: sess.current_database(),
                        current_search_path: sess.current_search_path(),
                        session_tz: sess.session_tz().to_owned(),
                        disconnected_transaction_lost: disconnected_tx_lost,
                    }
                } else {
                    SessionStatusSnapshot {
                        session_id,
                        session_gen: SessionGeneration(current_gen.load(Ordering::SeqCst)),
                        engine_kind: connect_template.engine_kind,
                        purpose: connect_template.purpose,
                        transaction_state: TransactionState::Unknown,
                        current_database: connect_template.database.clone(),
                        current_search_path: None,
                        session_tz: String::new(),
                        disconnected_transaction_lost: disconnected_tx_lost,
                    }
                };
                let _ = reply.send(snapshot);
            }
            SessionCommand::Close { reply } => {
                let res = if let Some(s) = physical.take() {
                    s.close().await
                } else {
                    Ok(())
                };
                clear_run_guards(&active_run, &busy, &dispatch_frozen);
                let _ = reply.send(res);
                break;
            }
        }
    }

    if let Some(s) = physical.take() {
        let _ = s.close().await;
    }
}

fn clear_run_guards(
    active_run: &Arc<Mutex<Option<Arc<LiveRunState>>>>,
    busy: &Arc<AtomicBool>,
    dispatch_frozen: &Arc<AtomicBool>,
) {
    {
        let mut active = active_run.lock().expect("active run lock");
        *active = None;
    }
    busy.store(false, Ordering::SeqCst);
    dispatch_frozen.store(false, Ordering::SeqCst);
}

async fn ensure_connected<'a>(
    driver: &Arc<dyn DatabaseDriver>,
    connect_template: &SessionConnectRequest,
    physical: &'a mut Option<Box<dyn DriverSession>>,
    current_gen: &Arc<AtomicU64>,
    disconnected_tx_lost: bool,
) -> Result<&'a mut Box<dyn DriverSession>, EngineError> {
    if disconnected_tx_lost {
        return Err(disconnected_tx_lost_err());
    }
    if physical.is_none() {
        let next_gen = SessionGeneration(current_gen.load(Ordering::SeqCst));
        let sess = driver.connect(connect_template.clone(), next_gen).await?;
        *physical = Some(sess);
    }
    Ok(physical.as_mut().expect("physical session initialized"))
}

/// Ensures the physical session is connected to `target_database`.
///
/// PostgreSQL binds each physical connection to a single database and cannot query
/// `pg_catalog` or user tables across databases without reconnecting. For PostgreSQL
/// sessions in `AutoCommit` state, this transparently switches the physical connection
/// to `target_database` (keeping the existing session intact if connecting fails).
async fn ensure_connected_for_database<'a>(
    driver: &Arc<dyn DatabaseDriver>,
    connect_template: &mut SessionConnectRequest,
    physical: &'a mut Option<Box<dyn DriverSession>>,
    current_gen: &Arc<AtomicU64>,
    disconnected_tx_lost: bool,
    target_database: &str,
) -> Result<&'a mut Box<dyn DriverSession>, EngineError> {
    if disconnected_tx_lost {
        return Err(disconnected_tx_lost_err());
    }
    let trimmed_target = target_database.trim();
    if driver.descriptor().requires_reconnect_on_database_switch && !trimmed_target.is_empty() {
        let needs_switch = match physical.as_ref() {
            Some(sess) => sess.current_database().as_deref() != Some(trimmed_target),
            None => connect_template.database.as_deref() != Some(trimmed_target),
        };
        if needs_switch {
            if let Some(sess) = physical.as_ref()
                && sess.transaction_state() != TransactionState::AutoCommit
            {
                return Err(EngineError::new(
                    ErrorCategory::Protocol,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!(
                        "当前 PostgreSQL 会话存在未结束事务，无法切换到数据库 \"{trimmed_target}\"。"
                    ),
                    "请先提交或回滚当前事务，或在独立会话中打开目标数据库。",
                ));
            }
            let mut next_req = connect_template.clone();
            next_req.database = Some(trimmed_target.to_owned());
            let next_gen = SessionGeneration(current_gen.fetch_add(1, Ordering::SeqCst) + 1);
            let new_sess = driver.connect(next_req, next_gen).await?;
            if let Some(old) = physical.replace(new_sess) {
                let _ = old.close().await;
            }
            connect_template.database = Some(trimmed_target.to_owned());
            return Ok(physical.as_mut().expect("physical session switched"));
        }
    }
    ensure_connected(
        driver,
        connect_template,
        physical,
        current_gen,
        disconnected_tx_lost,
    )
    .await
}

fn closed_session_err() -> EngineError {
    EngineError::new(
        ErrorCategory::Network,
        ExecutionPhase::Prepare,
        KnownEffect::None,
        false,
        "会话已关闭或不可达。",
        "请手动重新打开会话后重试。",
    )
}

fn dropped_reply_err() -> EngineError {
    EngineError::new(
        ErrorCategory::Internal,
        ExecutionPhase::Execute,
        KnownEffect::Unknown,
        false,
        "会话执行通道意外中断。",
        "请核对当前会话状态并手动重连。",
    )
}

fn disconnected_tx_lost_err() -> EngineError {
    EngineError::new(
        ErrorCategory::Network,
        ExecutionPhase::Execute,
        KnownEffect::Unknown,
        false,
        "原连接在活动事务期间已断开（TransactionLost），服务端通常已回滚未提交事务，TableRay 绝不会自动重连掩盖。",
        "请核实数据库状态后点击手动重连。",
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tableray_domain::{
        BatchLimits, BatchSink, BoxFuture, BrowsePageResult, BrowseSpec, CancelDispatchOutcome,
        CapabilityLevel, CapabilityMatrix, ColumnMeta, ConnectionId, DatabaseDriver, DatabaseEntry,
        DriverCancelHandle, DriverDescriptor, DriverSession, EngineError, EngineKind,
        EphemeralCredential, ErrorCategory, ExecutionPhase, KnownEffect,
        MultiResultExecutionReport, ObjectIdentity, ObjectSummary, ObjectType, PaginationStability,
        RowIdentity, SafetyProfile, SchemaNamespaceEntry, ServerFlavor, SessionConnectRequest,
        SessionGeneration, SessionPurpose, SqlStatementSpan, StreamFinishSummary, SupportTier,
        TableKeyInfo, TlsPolicy, TransactionState, TypedRow, TypedValue,
    };

    use super::*;

    struct MockCancelHandle;
    impl DriverCancelHandle for MockCancelHandle {
        fn session_gen(&self) -> SessionGeneration {
            SessionGeneration(1)
        }

        fn backend_id(&self) -> String {
            "mock-pg".to_owned()
        }

        fn cancel_in_flight<'a>(
            &'a self,
        ) -> BoxFuture<'a, Result<CancelDispatchOutcome, EngineError>> {
            Box::pin(async { Ok(CancelDispatchOutcome::Dispatched) })
        }
    }

    struct MockPgDriver;

    impl DatabaseDriver for MockPgDriver {
        fn descriptor(&self) -> DriverDescriptor {
            DriverDescriptor {
                engine_kind: EngineKind::Postgres,
                driver_crate: "mock-pg".to_owned(),
                target_server_baseline: "17.2".to_owned(),
                default_port: 5432,
                uses_schema_namespace: true,
                default_schema_name: Some("public".to_owned()),
                requires_reconnect_on_database_switch: true,
            }
        }

        fn connect<'a>(
            &'a self,
            req: SessionConnectRequest,
            session_gen: SessionGeneration,
        ) -> BoxFuture<'a, Result<Box<dyn DriverSession>, EngineError>> {
            Box::pin(async move {
                let db = req
                    .database
                    .filter(|d| !d.trim().is_empty())
                    .unwrap_or_else(|| "postgres".to_owned());
                if db == "forbidden_db" {
                    return Err(EngineError::new(
                        ErrorCategory::Permission,
                        ExecutionPhase::Connect,
                        KnownEffect::None,
                        false,
                        "permission denied for database forbidden_db",
                        "check database privileges",
                    ));
                }
                Ok(Box::new(MockPgSession {
                    current_database: db,
                    session_gen,
                    purpose: req.purpose,
                }) as Box<dyn DriverSession>)
            })
        }
    }

    struct MockPgSession {
        current_database: String,
        session_gen: SessionGeneration,
        purpose: SessionPurpose,
    }

    impl DriverSession for MockPgSession {
        fn engine_kind(&self) -> EngineKind {
            EngineKind::Postgres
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
            format!("mock-pg:{}", self.current_database)
        }

        fn transaction_state(&self) -> TransactionState {
            TransactionState::AutoCommit
        }

        fn current_database(&self) -> Option<String> {
            Some(self.current_database.clone())
        }

        fn current_search_path(&self) -> Option<String> {
            Some("\"$user\", public".to_owned())
        }

        fn cancel_handle(&self) -> Arc<dyn DriverCancelHandle> {
            Arc::new(MockCancelHandle)
        }

        fn inspect_capabilities<'a>(
            &'a mut self,
        ) -> BoxFuture<'a, Result<CapabilityMatrix, EngineError>> {
            Box::pin(async {
                Ok(CapabilityMatrix {
                    engine_kind: EngineKind::Postgres,
                    server_version: "17.2".to_owned(),
                    parsed_version: None,
                    server_flavor: ServerFlavor::PostgresOfficial,
                    support_tier: SupportTier::Tier1Verified,
                    baseline_verified: true,
                    features: Default::default(),
                    degraded_reasons: Vec::new(),
                    account_context: "mock@127.0.0.1:5432".to_owned(),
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
            Box::pin(async {
                Ok(vec![
                    DatabaseEntry {
                        name: "evidnex".to_owned(),
                        is_system: false,
                        accessible: true,
                    },
                    DatabaseEntry {
                        name: "postgres".to_owned(),
                        is_system: true,
                        accessible: true,
                    },
                ])
            })
        }

        fn list_schemas<'a>(
            &'a mut self,
            _database: &'a str,
        ) -> BoxFuture<'a, Result<Vec<SchemaNamespaceEntry>, EngineError>> {
            let db = self.current_database.clone();
            Box::pin(async move {
                let mut schemas = vec![SchemaNamespaceEntry {
                    name: "public".to_owned(),
                    is_system: false,
                    is_default: true,
                }];
                if db == "evidnex" {
                    schemas.push(SchemaNamespaceEntry {
                        name: "analytics".to_owned(),
                        is_system: false,
                        is_default: false,
                    });
                }
                Ok(schemas)
            })
        }

        fn list_objects<'a>(
            &'a mut self,
            connection_id: &'a ConnectionId,
            config_revision: u64,
            database: &'a str,
            schema: Option<&'a str>,
        ) -> BoxFuture<'a, Result<Vec<ObjectSummary>, EngineError>> {
            let connected_db = self.current_database.clone();
            let conn_id = connection_id.clone();
            let req_db = database.to_owned();
            let schema_name = schema.unwrap_or("public").to_owned();
            Box::pin(async move {
                // Mirrors real PostgreSQL: queries only see objects in `connected_db`.
                if connected_db == "evidnex" && schema_name == "public" {
                    Ok(vec![ObjectSummary {
                        identity: ObjectIdentity {
                            connection_id: conn_id,
                            config_revision,
                            account_context: "mock@127.0.0.1:5432".to_owned(),
                            database: req_db,
                            schema: Some(schema_name),
                            object_type: ObjectType::Table,
                            object_name: "documents".to_owned(),
                        },
                        estimated_rows: Some(42),
                        comment: None,
                        is_accessible: true,
                    }])
                } else {
                    Ok(Vec::new())
                }
            })
        }

        fn describe_table_keys<'a>(
            &'a mut self,
            target: &'a ObjectIdentity,
        ) -> BoxFuture<'a, Result<TableKeyInfo, EngineError>> {
            let connected_db = self.current_database.clone();
            let table_name = target.object_name.clone();
            Box::pin(async move {
                if connected_db != "evidnex" || table_name != "documents" {
                    return Err(EngineError::new(
                        ErrorCategory::Protocol,
                        ExecutionPhase::Prepare,
                        KnownEffect::None,
                        false,
                        format!("relation \"{table_name}\" does not exist in {connected_db}"),
                        "check database",
                    ));
                }
                Ok(TableKeyInfo {
                    primary_key_columns: vec!["id".to_owned()],
                    columns: vec![ColumnMeta {
                        ordinal: 0,
                        name: "id".to_owned(),
                        dialect_type: "bigint".to_owned(),
                        nullable: false,
                    }],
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
                let col = tableray_domain::ColumnEditInfo {
                    meta: ColumnMeta {
                        ordinal: 0,
                        name: "id".to_owned(),
                        dialect_type: "bigint".to_owned(),
                        nullable: false,
                    },
                    is_primary_key: true,
                    is_generated: false,
                    is_auto_increment_or_identity: true,
                    has_default: false,
                    edit_mode: tableray_domain::ColumnEditMode::ReadOnly {
                        reason: "PK".to_owned(),
                    },
                };
                let digest = tableray_domain::compute_table_schema_digest(
                    &target,
                    &["id".to_owned()],
                    std::slice::from_ref(&col),
                );
                Ok(TableEditCapability {
                    target,
                    schema_digest: digest,
                    editable: true,
                    read_only_reason: None,
                    primary_key_columns: vec!["id".to_owned()],
                    columns: vec![col],
                })
            })
        }

        fn table_exists<'a>(
            &'a mut self,
            _target: &'a ObjectIdentity,
        ) -> BoxFuture<'a, Result<bool, EngineError>> {
            Box::pin(async { Ok(false) })
        }

        fn capture_table_schema_snapshot<'a>(
            &'a mut self,
            _target: &'a ObjectIdentity,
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
            spec: &'a BrowseSpec,
            key_info: &'a TableKeyInfo,
            _preview_threshold: usize,
        ) -> BoxFuture<'a, Result<BrowsePageResult, EngineError>> {
            let connected_db = self.current_database.clone();
            let cols = key_info.columns.clone();
            let pk_cols = key_info.primary_key_columns.clone();
            let offset = spec.page_offset;
            Box::pin(async move {
                if connected_db != "evidnex" {
                    return Err(EngineError::new(
                        ErrorCategory::Protocol,
                        ExecutionPhase::Execute,
                        KnownEffect::None,
                        false,
                        format!("wrong database {connected_db}"),
                        "switch database",
                    ));
                }
                Ok(BrowsePageResult {
                    columns: cols,
                    rows: vec![TypedRow {
                        values: vec![TypedValue::Int64(1)],
                    }],
                    pk_columns: pk_cols.clone(),
                    stability: PaginationStability::StablePrimaryKey {
                        pk_columns: pk_cols,
                    },
                    has_next: false,
                    has_prev: false,
                    page_offset: offset,
                    session_tz: "UTC".to_owned(),
                })
            })
        }

        fn execute_statements_multi<'a>(
            &'a mut self,
            _statements: &'a [SqlStatementSpan],
            _row_cap: Option<u64>,
            _preview_threshold: usize,
        ) -> BoxFuture<'a, Result<MultiResultExecutionReport, EngineError>> {
            Box::pin(async {
                Err(EngineError::new(
                    ErrorCategory::Protocol,
                    ExecutionPhase::Execute,
                    KnownEffect::None,
                    false,
                    "unused in test",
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
            _sink: &'a mut (dyn BatchSink + 'a),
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
            row_id: &'a RowIdentity,
            _column_name: &'a str,
            _max_bytes: usize,
        ) -> BoxFuture<'a, Result<TypedValue, EngineError>> {
            let connected_db = self.current_database.clone();
            let target_db = row_id.target.database.clone();
            Box::pin(async move {
                if connected_db != target_db {
                    return Err(EngineError::new(
                        ErrorCategory::Protocol,
                        ExecutionPhase::Execute,
                        KnownEffect::None,
                        false,
                        format!("connected to {connected_db}, expected {target_db}"),
                        "",
                    ));
                }
                Ok(TypedValue::Text("full-payload".to_owned()))
            })
        }

        fn begin_apply_tx<'a>(&'a mut self) -> BoxFuture<'a, Result<(), EngineError>> {
            Box::pin(async { Ok(()) })
        }

        fn lock_and_read_row_for_update<'a>(
            &'a mut self,
            _target: &'a ObjectIdentity,
            _row_identity: &'a RowIdentity,
            _columns_to_read: &'a [String],
        ) -> BoxFuture<'a, Result<Option<Vec<tableray_domain::NamedTypedValue>>, EngineError>>
        {
            Box::pin(async { Ok(None) })
        }

        fn read_row_by_pk_readonly<'a>(
            &'a mut self,
            _target: &'a ObjectIdentity,
            _row_identity: &'a RowIdentity,
            _columns_to_read: &'a [String],
        ) -> BoxFuture<'a, Result<Option<Vec<tableray_domain::NamedTypedValue>>, EngineError>>
        {
            Box::pin(async { Ok(None) })
        }

        fn execute_row_update<'a>(
            &'a mut self,
            _target: &'a ObjectIdentity,
            _row_identity: &'a RowIdentity,
            _changed_cells: &'a [tableray_domain::NamedTypedValue],
        ) -> BoxFuture<'a, Result<u64, EngineError>> {
            Box::pin(async { Ok(1) })
        }

        fn execute_row_delete<'a>(
            &'a mut self,
            _target: &'a ObjectIdentity,
            _row_identity: &'a RowIdentity,
        ) -> BoxFuture<'a, Result<u64, EngineError>> {
            Box::pin(async { Ok(1) })
        }

        fn execute_row_insert<'a>(
            &'a mut self,
            _target: &'a ObjectIdentity,
            _cells: &'a [tableray_domain::NamedTypedValue],
        ) -> BoxFuture<'a, Result<u64, EngineError>> {
            Box::pin(async { Ok(1) })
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

    fn make_pg_connect_req(
        connection_id: ConnectionId,
        purpose: SessionPurpose,
    ) -> SessionConnectRequest {
        SessionConnectRequest {
            connection_id,
            config_revision: 1,
            engine_kind: EngineKind::Postgres,
            host: "127.0.0.1".to_owned(),
            port: 5432,
            username: "evidnex".to_owned(),
            credential: EphemeralCredential::new("secret"),
            database: None,
            schema: None,
            tls_policy: TlsPolicy::Disabled,
            ssh_policy: tableray_domain::SshPolicy::None,
            ssh_credential: None,
            safety_profile: SafetyProfile::Standard,
            timezone_policy: None,
            purpose,
        }
    }

    #[tokio::test]
    async fn postgres_metadata_and_browse_sessions_switch_to_target_database() {
        let dir = std::env::temp_dir().join(format!(
            "tableray-session-pg-switch-{}",
            ConnectionId::generate().0
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let store = Arc::new(LocalStore::open(&dir).expect("temp store"));
        let runs = Arc::new(RunRegistry::new());
        let registry = SessionRegistry::new(vec![Arc::new(MockPgDriver)], store, runs, 2);
        let conn_id = ConnectionId::generate();

        // Open metadata session with default database = None (connects to "postgres")
        let meta = registry
            .open_session(make_pg_connect_req(
                conn_id.clone(),
                SessionPurpose::Metadata,
            ))
            .await
            .expect("open metadata session");

        let schemas = registry
            .list_schemas(meta.session_id, "evidnex".to_owned())
            .await
            .expect("list schemas for evidnex");
        assert!(
            schemas.iter().any(|s| s.name == "analytics"),
            "expected schemas from evidnex, got {schemas:?}"
        );

        let objects = registry
            .list_objects(
                meta.session_id,
                conn_id.clone(),
                1,
                "evidnex".to_owned(),
                Some("public".to_owned()),
            )
            .await
            .expect("list objects for evidnex.public");
        assert_eq!(objects.len(), 1);
        assert_eq!(objects[0].identity.object_name, "documents");

        let status = registry
            .session_status(meta.session_id)
            .await
            .expect("session status");
        assert_eq!(status.current_database.as_deref(), Some("evidnex"));

        // Failed switch to forbidden database must not break the existing session
        let err = registry
            .list_schemas(meta.session_id, "forbidden_db".to_owned())
            .await
            .expect_err("forbidden_db must fail");
        assert_eq!(err.category, ErrorCategory::Permission);
        let objects_after_err = registry
            .list_objects(
                meta.session_id,
                conn_id.clone(),
                1,
                "evidnex".to_owned(),
                Some("public".to_owned()),
            )
            .await
            .expect("existing evidnex session must remain usable");
        assert_eq!(objects_after_err.len(), 1);

        // Browse session opened with database = None must also switch to "evidnex"
        let browse = registry
            .open_session(make_pg_connect_req(conn_id.clone(), SessionPurpose::Browse))
            .await
            .expect("open browse session");
        let target = objects[0].identity.clone();
        let page = registry
            .browse_table(
                browse.session_id,
                BrowseSpec {
                    target: target.clone(),
                    filters: Vec::new(),
                    sorts: Vec::new(),
                    page_size: 50,
                    page_offset: 0,
                    cursor_pk_values: None,
                },
            )
            .await
            .expect("browse evidnex.public.documents");
        assert_eq!(page.rows.len(), 1);

        let full = registry
            .fetch_cell_full_value(
                browse.session_id,
                RowIdentity {
                    target,
                    pk_values: Vec::new(),
                },
                "id".to_owned(),
                1024,
            )
            .await
            .expect("fetch_cell_full_value on evidnex");
        assert_eq!(full, TypedValue::Text("full-payload".to_owned()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
