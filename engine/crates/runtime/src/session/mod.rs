use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tableray_domain::{
    BatchLimits, CancelDispatchOutcome, DatabaseDriver, Dialect, DriverSession, EngineError,
    ErrorCategory, ExecutionPhase, KnownEffect, RowIdentity, RunState, SessionConnectRequest,
    SessionGeneration, SessionPurpose, TypedBatch, TypedValue,
};
use tokio::sync::{mpsc, oneshot};

use crate::query::{BoundedChannelSink, LiveRunState, RunHandle, RunRegistry};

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
    next_session_id: AtomicU64,
    sessions: Mutex<HashMap<u64, Arc<SessionSlot>>>,
    runs: Arc<RunRegistry>,
    max_inflight_batches: usize,
}

impl SessionRegistry {
    #[must_use]
    pub fn new(
        drivers: Vec<Arc<dyn DatabaseDriver>>,
        runs: Arc<RunRegistry>,
        max_inflight_batches: usize,
    ) -> Self {
        let mut map = HashMap::new();
        for drv in drivers {
            map.insert(drv.descriptor().dialect, drv);
        }
        Self {
            drivers: map,
            next_session_id: AtomicU64::new(1),
            sessions: Mutex::new(HashMap::new()),
            runs,
            max_inflight_batches: max_inflight_batches.max(1),
        }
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
    connect_template: SessionConnectRequest,
    mut physical: Option<Box<dyn DriverSession>>,
    current_gen: Arc<AtomicU64>,
    busy: Arc<AtomicBool>,
    dispatch_frozen: Arc<AtomicBool>,
    active_run: Arc<Mutex<Option<Arc<LiveRunState>>>>,
    mut cmd_rx: mpsc::Receiver<SessionCommand>,
) {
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
                // Drop sink immediately so batch_rx sees EOF.
                drop(sink);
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
