use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use tableray_domain::{AttentionSummary, EngineError, ExecutionReceiptRecord, TaskJobRecord};

use crate::storage::LocalStore;

/// In-memory active task cancellation registry paired with durable SQLite `task_jobs` storage.
#[derive(Debug, Default)]
pub struct TaskManager {
    cancel_flags: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

impl TaskManager {
    #[must_use]
    pub fn new() -> Self {
        Self {
            cancel_flags: Mutex::new(HashMap::new()),
        }
    }

    /// Registers a cancellation flag for an active background task (e.g. streaming export).
    #[allow(dead_code)]
    pub fn register_cancellable(&self, task_id: String) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        let mut guard = self.cancel_flags.lock().expect("task_manager lock");
        guard.insert(task_id, Arc::clone(&flag));
        flag
    }

    /// Unregisters a task once it reaches a terminal state.
    #[allow(dead_code)]
    pub fn unregister(&self, task_id: &str) {
        let mut guard = self.cancel_flags.lock().expect("task_manager lock");
        guard.remove(task_id);
    }

    /// Signals cancellation for a running task if still active in memory.
    pub fn request_cancel(&self, task_id: &str) -> bool {
        let guard = self.cancel_flags.lock().expect("task_manager lock");
        if let Some(flag) = guard.get(task_id) {
            flag.store(true, Ordering::SeqCst);
            true
        } else {
            false
        }
    }

    pub fn list_tasks(
        &self,
        store: &LocalStore,
        limit: u32,
    ) -> Result<Vec<TaskJobRecord>, EngineError> {
        store.list_task_jobs(limit)
    }

    pub fn list_receipts(
        &self,
        store: &LocalStore,
        task_id: &str,
    ) -> Result<Vec<ExecutionReceiptRecord>, EngineError> {
        store.list_task_receipts(task_id)
    }

    pub fn attention_summary(&self, store: &LocalStore) -> Result<AttentionSummary, EngineError> {
        store.attention_summary()
    }
}
