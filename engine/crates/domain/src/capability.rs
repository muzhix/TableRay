use serde::{Deserialize, Serialize};

use crate::{CapabilityLevel, Dialect, SafetyProfile};

/// Five-state capability matrix probed from a live database session and capped by `SafetyProfile`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityMatrix {
    pub dialect: Dialect,
    pub server_version: String,
    pub baseline_verified: bool,
    pub account_context: String,
    pub safety_profile: SafetyProfile,
    pub server_read_only_enforced: bool,
    pub browse_data: CapabilityLevel,
    pub execute_query: CapabilityLevel,
    pub row_edit: CapabilityLevel,
    pub single_table_ddl: CapabilityLevel,
    pub cross_env_compare: CapabilityLevel,
    pub export_data: CapabilityLevel,
    pub import_data: CapabilityLevel,
}

impl CapabilityMatrix {
    /// Applies client-side `SafetyProfile::ReadOnlyGuard` cap without mutating read-only capabilities.
    #[must_use]
    pub fn with_safety_profile_cap(mut self, profile: SafetyProfile) -> Self {
        self.safety_profile = profile;
        if profile == SafetyProfile::ReadOnlyGuard {
            let reason =
                "安全护栏处于只读护栏（ReadOnlyGuard）档位，已禁用全部图形写、DDL 与导入入口。"
                    .to_owned();
            self.row_edit = CapabilityLevel::ReadOnly;
            self.single_table_ddl = CapabilityLevel::PlanOnly;
            self.cross_env_compare = CapabilityLevel::PlanOnly;
            self.import_data = CapabilityLevel::Unavailable { reason };
        }
        self
    }
}

/// Five-category connection test failure attribution per blueprint §4.2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConnectionTestFailureKind {
    Network,
    TlsVerification,
    SshHostKey,
    Auth,
    Permission,
}

/// Structured outcome returned by `test_connection`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionTestResult {
    pub ok: bool,
    pub failure_kind: Option<ConnectionTestFailureKind>,
    pub server_version: Option<String>,
    pub baseline_verified: bool,
    pub tls_active: bool,
    pub session_tz: Option<String>,
    pub account_context: Option<String>,
    pub summary: String,
    pub next_action: String,
}
