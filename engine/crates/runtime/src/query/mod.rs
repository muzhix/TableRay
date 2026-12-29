pub(crate) mod script;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tableray_domain::{
    BatchFlow, BatchSink, BoxFuture, DriverCancelHandle, EngineError, ErrorCategory,
    ExecutionPhase, KnownEffect, RunEvent, RunState, SessionGeneration, TypedBatch,
};
use tokio::sync::{Notify, mpsc};

/// Public handle returned when a live `QueryRun` is dispatched on a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunHandle {
    pub run_id: u64,
    pub session_id: u64,
    pub session_gen: SessionGeneration,
}

#[derive(Debug)]
struct RunEventLog {
    events: Vec<RunEvent>,
    next_seq: u64,
    is_terminal: bool,
    terminal_error: Option<EngineError>,
}

impl RunEventLog {
    fn new(session_gen: SessionGeneration, run_id: u64) -> Self {
        Self {
            events: vec![RunEvent {
                session_gen,
                run_id,
                seq: 1,
                state: RunState::Queued,
                rows_read: 0,
                message: None,
            }],
            next_seq: 2,
            is_terminal: false,
            terminal_error: None,
        }
    }

    fn push_event(
        &mut self,
        session_gen: SessionGeneration,
        run_id: u64,
        state: RunState,
        rows_read: u64,
        message: Option<String>,
    ) -> bool {
        if self.is_terminal {
            return false;
        }
        // Coalesce consecutive Streaming progress events while keeping sequence monotonic.
        if state == RunState::Streaming
            && let Some(last) = self.events.last_mut()
            && last.state == RunState::Streaming
        {
            last.seq = self.next_seq;
            self.next_seq += 1;
            last.rows_read = rows_read;
            last.message = message;
            return true;
        }

        let seq = self.next_seq;
        self.next_seq += 1;
        let terminal = matches!(
            state,
            RunState::Completed
                | RunState::Truncated
                | RunState::Failed
                | RunState::Cancelled
                | RunState::UnknownAfterDisconnect
        );
        self.events.push(RunEvent {
            session_gen,
            run_id,
            seq,
            state,
            rows_read,
            message,
        });
        if terminal {
            self.is_terminal = true;
        }
        true
    }
}

/// Shared state for a single live `QueryRun`.
pub struct LiveRunState {
    pub run_id: u64,
    pub session_id: u64,
    pub session_gen: SessionGeneration,
    event_log: Mutex<RunEventLog>,
    notify: Notify,
    cancel_requested: AtomicBool,
    closed: AtomicBool,
    cancel_handle: Mutex<Option<Arc<dyn DriverCancelHandle>>>,
    batch_rx: tokio::sync::Mutex<mpsc::Receiver<TypedBatch>>,
}

impl LiveRunState {
    #[must_use]
    pub fn new(
        run_id: u64,
        session_id: u64,
        session_gen: SessionGeneration,
        max_inflight_batches: usize,
    ) -> (Arc<Self>, mpsc::Sender<TypedBatch>) {
        let cap = max_inflight_batches.max(1);
        let (tx, rx) = mpsc::channel(cap);
        let state = Arc::new(Self {
            run_id,
            session_id,
            session_gen,
            event_log: Mutex::new(RunEventLog::new(session_gen, run_id)),
            notify: Notify::new(),
            cancel_requested: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            cancel_handle: Mutex::new(None),
            batch_rx: tokio::sync::Mutex::new(rx),
        });
        (state, tx)
    }

    pub fn set_cancel_handle(&self, handle: Option<Arc<dyn DriverCancelHandle>>) {
        let mut guard = self.cancel_handle.lock().expect("cancel handle lock");
        *guard = handle;
    }

    #[must_use]
    pub fn cancel_handle(&self) -> Option<Arc<dyn DriverCancelHandle>> {
        let guard = self.cancel_handle.lock().expect("cancel handle lock");
        guard.clone()
    }

    pub fn emit(&self, state: RunState, rows_read: u64, message: Option<String>) -> bool {
        let changed = {
            let mut guard = self.event_log.lock().expect("event log lock");
            guard.push_event(self.session_gen, self.run_id, state, rows_read, message)
        };
        if changed {
            self.notify.notify_waiters();
        }
        changed
    }

    pub fn emit_failed(&self, rows_read: u64, err: EngineError) {
        let changed = {
            let mut guard = self.event_log.lock().expect("event log lock");
            let ui_msg = err.ui_detail.clone();
            guard.terminal_error = Some(err);
            guard.push_event(
                self.session_gen,
                self.run_id,
                RunState::Failed,
                rows_read,
                Some(ui_msg),
            )
        };
        if changed {
            self.notify.notify_waiters();
        }
    }

    #[must_use]
    pub fn terminal_error(&self) -> Option<EngineError> {
        let guard = self.event_log.lock().expect("event log lock");
        guard.terminal_error.clone()
    }

    /// Marks cancellation requested and emits `CancelRequested` if not already terminal.
    /// Returns `true` if cancellation was newly accepted; `false` if already terminal.
    pub fn mark_cancel_requested(&self) -> bool {
        self.cancel_requested.store(true, Ordering::SeqCst);
        let accepted = {
            let mut guard = self.event_log.lock().expect("event log lock");
            if guard.is_terminal {
                false
            } else {
                let rows = guard.events.last().map_or(0, |e| e.rows_read);
                guard.push_event(
                    self.session_gen,
                    self.run_id,
                    RunState::CancelRequested,
                    rows,
                    Some("正在请求停止…".to_owned()),
                );
                true
            }
        };
        if accepted {
            self.notify.notify_waiters();
        }
        accepted
    }

    #[must_use]
    pub fn is_cancel_requested(&self) -> bool {
        self.cancel_requested.load(Ordering::SeqCst)
    }

    #[must_use]
    pub fn is_terminal(&self) -> bool {
        let guard = self.event_log.lock().expect("event log lock");
        guard.is_terminal
    }

    #[must_use]
    pub fn current_state(&self) -> RunState {
        let guard = self.event_log.lock().expect("event log lock");
        guard.events.last().map_or(RunState::Queued, |e| e.state)
    }

    pub fn mark_closed(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.cancel_requested.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    /// True blocking pull-based long-poll (`ADR-0003`):
    /// returns immediately if events with `seq > last_seq` exist or if already terminal;
    /// otherwise waits on `Notify` up to `long_poll_timeout`.
    pub async fn next_events(&self, last_seq: u64, long_poll_timeout: Duration) -> Vec<RunEvent> {
        loop {
            let notified = self.notify.notified();
            {
                let guard = self.event_log.lock().expect("event log lock");
                let pending: Vec<RunEvent> = guard
                    .events
                    .iter()
                    .filter(|ev| ev.seq > last_seq)
                    .cloned()
                    .collect();
                if !pending.is_empty() || guard.is_terminal || self.closed.load(Ordering::SeqCst) {
                    return pending;
                }
            }

            if tokio::time::timeout(long_poll_timeout, notified)
                .await
                .is_err()
            {
                // Heartbeat timeout returns empty vec so Swift Task cancellation can be observed cleanly.
                return Vec::new();
            }
        }
    }

    /// Pulls the next bounded `TypedBatch` from the backpressure channel.
    pub async fn read_next_batch(&self) -> Option<TypedBatch> {
        let mut rx = self.batch_rx.lock().await;
        rx.recv().await
    }
}

/// Bounded `tokio::sync::mpsc` adapter implementing `tableray_domain::BatchSink`.
pub struct BoundedChannelSink {
    tx: mpsc::Sender<TypedBatch>,
    run: Arc<LiveRunState>,
    rows_forwarded: u64,
}

impl BoundedChannelSink {
    #[must_use]
    pub fn new(tx: mpsc::Sender<TypedBatch>, run: Arc<LiveRunState>) -> Self {
        Self {
            tx,
            run,
            rows_forwarded: 0,
        }
    }

    #[must_use]
    pub const fn rows_forwarded(&self) -> u64 {
        self.rows_forwarded
    }
}

impl BatchSink for BoundedChannelSink {
    fn send_batch<'a>(
        &'a mut self,
        batch: TypedBatch,
    ) -> BoxFuture<'a, Result<BatchFlow, EngineError>> {
        Box::pin(async move {
            if self.run.is_cancel_requested() {
                return Ok(BatchFlow::StopCancelled);
            }
            let row_count = batch.rows.len() as u64;
            if self.tx.send(batch).await.is_err() {
                return Ok(BatchFlow::StopCancelled);
            }
            self.rows_forwarded = self.rows_forwarded.saturating_add(row_count);
            self.run
                .emit(RunState::Streaming, self.rows_forwarded, None);
            if self.run.is_cancel_requested() {
                Ok(BatchFlow::StopCancelled)
            } else {
                Ok(BatchFlow::Continue)
            }
        })
    }
}

/// Registry of live `QueryRun` handles keyed by monotonic `run_id`.
#[derive(Default)]
pub struct RunRegistry {
    next_run_id: AtomicU64,
    runs: Mutex<HashMap<u64, Arc<LiveRunState>>>,
}

impl RunRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self {
            // Start live run IDs at 1_000_000 so synthetic M0 streams (1..) and live runs never collide.
            next_run_id: AtomicU64::new(1_000_000),
            runs: Mutex::new(HashMap::new()),
        }
    }

    pub fn create_run(
        &self,
        session_id: u64,
        session_gen: SessionGeneration,
        max_inflight_batches: usize,
    ) -> (Arc<LiveRunState>, mpsc::Sender<TypedBatch>) {
        let run_id = self.next_run_id.fetch_add(1, Ordering::Relaxed);
        let (state, tx) = LiveRunState::new(run_id, session_id, session_gen, max_inflight_batches);
        let mut guard = self.runs.lock().expect("run registry lock");
        guard.insert(run_id, Arc::clone(&state));
        (state, tx)
    }

    #[must_use]
    pub fn get(&self, run_id: u64) -> Option<Arc<LiveRunState>> {
        let guard = self.runs.lock().expect("run registry lock");
        guard.get(&run_id).cloned()
    }

    pub fn close_run(&self, run_id: u64) -> bool {
        let removed = {
            let mut guard = self.runs.lock().expect("run registry lock");
            guard.remove(&run_id)
        };
        if let Some(run) = removed {
            run.mark_closed();
            true
        } else {
            false
        }
    }

    pub fn require_run(&self, run_id: u64) -> Result<Arc<LiveRunState>, EngineError> {
        self.get(run_id).ok_or_else(|| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Stream,
                KnownEffect::None,
                false,
                format!("Unknown or closed run_id {run_id}."),
                "Start a new query before polling events or reading batches.",
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn pull_events_coalesce_streaming_and_allow_idempotent_terminal_refetch() {
        let reg = RunRegistry::new();
        let (run, _tx) = reg.create_run(1, SessionGeneration(3), 2);
        run.emit(RunState::Running, 0, None);
        run.emit(RunState::Streaming, 100, None);
        run.emit(RunState::Streaming, 512, None);
        run.emit(RunState::Completed, 512, None);

        // Late events after terminal state must be ignored.
        assert!(!run.emit(RunState::Cancelled, 512, None));
        assert!(!run.mark_cancel_requested());

        let events = run.next_events(0, Duration::from_millis(50)).await;
        assert_eq!(events.len(), 4); // Queued, Running, coalesced Streaming(512), Completed
        assert_eq!(events[2].state, RunState::Streaming);
        assert_eq!(events[2].rows_read, 512);
        assert_eq!(events[3].state, RunState::Completed);

        let last_seq = events.last().expect("terminal event").seq;
        // Idempotent re-fetch beyond terminal seq returns empty immediately.
        let again = run.next_events(last_seq, Duration::from_millis(50)).await;
        assert!(again.is_empty());
    }
}
