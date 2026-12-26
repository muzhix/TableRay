//! Shared TLS (`rustls`) and OpenSSH tunnel transport layer for TableRay drivers.
//!
//! Boundary: `CLOSED` crate. May only depend on `tableray-domain`.

pub(crate) mod tls;

use tableray_domain::{EngineError, ErrorCategory, ExecutionPhase, KnownEffect, TlsPolicy};

pub use tls::{
    TlsClientPlan, build_tls_client_plan, ensure_crypto_provider, parse_pem_certificates,
};

/// Validates explicit TLS policy invariants before establishing a transport channel.
pub fn validate_tls_policy_for_host(policy: &TlsPolicy, host: &str) -> Result<(), EngineError> {
    if host.trim().is_empty() {
        return Err(EngineError::new(
            ErrorCategory::Network,
            ExecutionPhase::Connect,
            KnownEffect::None,
            false,
            "Target host must not be empty.",
            "Specify a valid hostname or IP address.",
        ));
    }
    match policy {
        TlsPolicy::VerifyFull { .. }
        | TlsPolicy::VerifyCa { .. }
        | TlsPolicy::RequiredNoVerify
        | TlsPolicy::Disabled => Ok(()),
    }
}
