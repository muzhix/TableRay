use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

/// Globally unique identifier for a `ConnectionProfile` (ULID with `conn_` prefix).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ConnectionId(pub String);

impl ConnectionId {
    #[must_use]
    pub fn generate() -> Self {
        Self(format!("conn_{}", ulid::Ulid::new()))
    }
}

/// Monotonically increasing generation counter per physical session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SessionGeneration(pub u64);

impl SessionGeneration {
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

/// First-class 1.0 supported SQL dialects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Dialect {
    MySql84,
    Postgres17,
}

impl Dialect {
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::MySql84 => "MySQL 8.4",
            Self::Postgres17 => "PostgreSQL 17",
        }
    }
}

/// Database object kind bound in `ObjectIdentity`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ObjectType {
    Table,
    View,
    Index,
    Routine,
    Schema,
}

/// End-to-end unique object identity across views, drafts, comparisons, and plans.
///
/// MySQL keeps `schema: None`; PostgreSQL binds an explicit schema namespace (e.g. `Some("public")`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ObjectIdentity {
    pub connection_id: ConnectionId,
    pub config_revision: u64,
    pub account_context: String,
    pub database: String,
    pub schema: Option<String>,
    pub object_type: ObjectType,
    pub object_name: String,
}

/// Orthogonal client-side safety guardrail tier (independent of `EnvironmentTag`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SafetyProfile {
    Standard,
    Protected,
    ReadOnlyGuard,
}

/// Five-state capability matrix entry per blueprint §4.1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CapabilityLevel {
    Unavailable { reason: String },
    ReadOnly,
    PlanOnly,
    Executable,
    Verifiable,
}

/// Explicit 4-tier TLS policy (silent downgrade is strictly forbidden).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TlsPolicy {
    /// Verify CA certificate chain and server hostname (default for remote connections).
    VerifyFull { custom_ca_pem: Option<String> },
    /// Verify CA certificate chain without hostname matching.
    VerifyCa { custom_ca_pem: Option<String> },
    /// Require TLS encryption without verifying server identity.
    RequiredNoVerify,
    /// Disable TLS (only default-allowed for localhost; explicit warning for remote).
    Disabled,
}

/// Short-lived secret passed into a single connection handshake and zeroized immediately on drop.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct EphemeralCredential {
    secret: String,
}

impl EphemeralCredential {
    #[must_use]
    pub fn new(secret: impl Into<String>) -> Self {
        Self {
            secret: secret.into(),
        }
    }

    #[must_use]
    pub fn expose_secret(&self) -> &str {
        &self.secret
    }
}

impl std::fmt::Debug for EphemeralCredential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EphemeralCredential([REDACTED])")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn object_identity_distinguishes_pg_schema_and_config_revision() {
        let conn = ConnectionId("conn_01JTEST".to_owned());
        let mysql_orders = ObjectIdentity {
            connection_id: conn.clone(),
            config_revision: 1,
            account_context: "dev@localhost".to_owned(),
            database: "sales".to_owned(),
            schema: None,
            object_type: ObjectType::Table,
            object_name: "orders".to_owned(),
        };
        let pg_public_orders = ObjectIdentity {
            schema: Some("public".to_owned()),
            ..mysql_orders.clone()
        };
        let pg_audit_orders = ObjectIdentity {
            schema: Some("audit".to_owned()),
            ..mysql_orders.clone()
        };
        let rev2_orders = ObjectIdentity {
            config_revision: 2,
            ..pg_public_orders.clone()
        };

        assert_ne!(mysql_orders, pg_public_orders);
        assert_ne!(pg_public_orders, pg_audit_orders);
        assert_ne!(pg_public_orders, rev2_orders);
    }

    #[test]
    fn ephemeral_credential_redacts_debug_output() {
        let cred = EphemeralCredential::new("super-secret-password");
        let debug_str = format!("{cred:?}");
        assert!(!debug_str.contains("super-secret-password"));
        assert!(debug_str.contains("REDACTED"));
        assert_eq!(cred.expose_secret(), "super-secret-password");
    }
}
