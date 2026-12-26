use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Canonical error classification mapped across MySQL 8.4, PostgreSQL 17, and engine runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ErrorCategory {
    Network,
    Auth,
    Permission,
    Syntax,
    Constraint,
    Conflict,
    Cancelled,
    Protocol,
    UnknownCommit,
    Internal,
}

/// Lifecycle phase in which the error occurred.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExecutionPhase {
    Connect,
    Prepare,
    Execute,
    Stream,
    Commit,
    Readback,
    Cancel,
}

/// Known remote mutation effect to prevent unsafe automatic retries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KnownEffect {
    None,
    Partial,
    Committed,
    Unknown,
}

/// Structured sanitized error returned across engine and FFI boundaries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
#[error("[{category:?}/{phase:?}] {ui_detail}")]
pub struct EngineError {
    pub category: ErrorCategory,
    pub server_code: Option<u32>,
    pub sqlstate: Option<String>,
    pub phase: ExecutionPhase,
    pub known_effect: KnownEffect,
    pub safe_to_retry: bool,
    pub next_action: String,
    pub ui_detail: String,
    pub diagnostic_detail: String,
}

impl EngineError {
    #[must_use]
    pub fn new(
        category: ErrorCategory,
        phase: ExecutionPhase,
        known_effect: KnownEffect,
        safe_to_retry: bool,
        ui_detail: impl Into<String>,
        next_action: impl Into<String>,
    ) -> Self {
        let ui = ui_detail.into();
        Self {
            category,
            server_code: None,
            sqlstate: None,
            phase,
            known_effect,
            safe_to_retry,
            next_action: next_action.into(),
            diagnostic_detail: ui.clone(),
            ui_detail: ui,
        }
    }

    #[must_use]
    pub fn with_server_meta(
        mut self,
        server_code: Option<u32>,
        sqlstate: Option<String>,
        diagnostic_detail: impl Into<String>,
    ) -> Self {
        self.server_code = server_code;
        self.sqlstate = sqlstate;
        self.diagnostic_detail = diagnostic_detail.into();
        self
    }
}
