use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tableray_domain::{
    BatchLimits, BrowsePageResult, BrowseSpec, CancelDispatchOutcome, CapabilityMatrix,
    ConnectionId, DEFAULT_PREVIEW_THRESHOLD_BYTES, DatabaseDriver, DatabaseEntry, Dialect,
    DriverSession, EngineError, ErrorCategory, ExecutionPhase, KnownEffect,
    MultiResultExecutionReport, ObjectIdentity, ObjectSummary, RowIdentity, RunState,
    SchemaNamespaceEntry, SessionConnectRequest, SessionGeneration, SessionPurpose,
    SqlStatementSpan, TableKeyInfo, TransactionState, TypedBatch, TypedValue, VerificationScope,
    VerificationSourceKind,
};
use tokio::sync::{mpsc, oneshot};

use crate::query::{BoundedChannelSink, LiveRunState, RunHandle, RunRegistry};
use crate::storage::LocalStore;

/// Handle returned when a physical database session is opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionHandle {
    pub session_id: u64,
    pub session_gen: SessionGeneration,
    pub dialect: Dialect,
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
    pub dialect: Dialect,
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
    dialect: Dialect,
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
    drivers: HashMap<Dialect, Arc<dyn DatabaseDriver>>,
    store: Arc<LocalStore>,
    next_session_id: AtomicU64,
    sessions: Mutex<HashMap<u64, Arc<SessionSlot>>>,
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
            map.insert(drv.descriptor().dialect, drv);
        }
        Self {
            drivers: map,
            store,
            next_session_id: AtomicU64::new(1),
            sessions: Mutex::new(HashMap::new()),
            runs,
            max_inflight_batches: max_inflight_batches.max(1),
        }
    }

    #[must_use]
    pub fn drivers_map(&self) -> &HashMap<Dialect, Arc<dyn DatabaseDriver>> {
        &self.drivers
    }

    pub async fn open_session(
        &self,
        req: SessionConnectRequest,
    ) -> Result<SessionHandle, EngineError> {
        let driver = self.drivers.get(&req.dialect).cloned().ok_or_else(|| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                format!("No registered driver for dialect {:?}", req.dialect),
                "Verify the engine was initialized with MySQL 8.4 and PostgreSQL 17 drivers.",
            )
        })?;

        let initial_gen = SessionGeneration(1);
        let connect_template = req.clone();
        let physical = driver.connect(req, initial_gen).await?;

        let session_id = self.next_session_id.fetch_add(1, Ordering::Relaxed);
        let handle = SessionHandle {
            session_id,
            session_gen: physical.session_gen(),
            dialect: physical.dialect(),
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
            dialect: handle.dialect,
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
            dialect = ?handle.dialect,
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
        reply_rx.await.map_err(|_| dropped_reply_err())?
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
            dialect = ?slot.dialect,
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
    connect_template: SessionConnectRequest,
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
                if physical.is_none() {
                    let next_gen = SessionGeneration(current_gen.load(Ordering::SeqCst));
                    match driver.connect(connect_template.clone(), next_gen).await {
                        Ok(s) => physical = Some(s),
                        Err(err) => {
                            let _ = reply.send(Err(err));
                            continue;
                        }
                    }
                }
                let sess = physical.as_mut().expect("physical session initialized");
                let res = sess
                    .fetch_cell_full_value(&row_id, &column_name, max_bytes)
                    .await;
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
                let res = match ensure_connected(
                    &driver,
                    &connect_template,
                    &mut physical,
                    &current_gen,
                    disconnected_tx_lost,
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
                let res = match ensure_connected(
                    &driver,
                    &connect_template,
                    &mut physical,
                    &current_gen,
                    disconnected_tx_lost,
                )
                .await
                {
                    Ok(sess) => sess.describe_table_keys(&target).await,
                    Err(err) => Err(err),
                };
                let _ = reply.send(res);
            }
            SessionCommand::BrowseTable { spec, reply } => {
                let res = match ensure_connected(
                    &driver,
                    &connect_template,
                    &mut physical,
                    &current_gen,
                    disconnected_tx_lost,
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
                            let _ = store.record_query_history(
                                connect_template.safety_profile,
                                connect_template.connection_id.clone(),
                                active_db,
                                combined_sql,
                                status_str.to_owned(),
                                report.duration_ms,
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
                        dialect: sess.dialect(),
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
                        dialect: connect_template.dialect,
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
