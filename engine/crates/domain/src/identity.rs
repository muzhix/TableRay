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

/// Stable database engine family identifier (never embeds concrete version numbers; `ADR-0014`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EngineKind {
    #[serde(
        rename = "mysql",
        alias = "MySql",
        alias = "my_sql",
        alias = "MySql84",
        alias = "mysql84"
    )]
    MySql,
    #[serde(
        rename = "postgres",
        alias = "Postgres",
        alias = "Postgres17",
        alias = "postgres17",
        alias = "postgresql"
    )]
    Postgres,
}

impl EngineKind {
    /// Canonical persistence and transport slug (`"mysql"`, `"postgres"`).
    #[must_use]
    pub const fn as_slug(self) -> &'static str {
        match self {
            Self::MySql => "mysql",
            Self::Postgres => "postgres",
        }
    }

    /// Parses both canonical slugs (`"mysql"`, `"postgres"`) and legacy V001–V005 slugs (`"mysql84"`, `"postgres17"`).
    #[must_use]
    pub fn from_slug_compat(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "mysql" | "mysql84" | "my_sql" => Some(Self::MySql),
            "postgres" | "postgres17" | "postgresql" => Some(Self::Postgres),
            _ => None,
        }
    }

    /// Version-free display name for connection forms and generic UI copy.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::MySql => "MySQL",
            Self::Postgres => "PostgreSQL",
        }
    }
}

/// Server distribution flavor dynamically probed at handshake (`ADR-0014`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ServerFlavor {
    #[serde(rename = "mysql_official")]
    MySqlOfficial,
    #[serde(rename = "mariadb")]
    MariaDb,
    #[serde(rename = "tidb")]
    TiDb,
    #[serde(rename = "singlestore")]
    SingleStore,
    #[serde(rename = "postgres_official")]
    PostgresOfficial,
    #[serde(rename = "cockroachdb")]
    CockroachDb,
    #[serde(rename = "amazon_redshift")]
    AmazonRedshift,
    #[serde(rename = "greenplum")]
    Greenplum,
    #[serde(rename = "unknown")]
    Unknown(String),
}

impl ServerFlavor {
    #[must_use]
    pub fn display_label(&self) -> String {
        match self {
            Self::MySqlOfficial => "MySQL".to_owned(),
            Self::MariaDb => "MariaDB".to_owned(),
            Self::TiDb => "TiDB".to_owned(),
            Self::SingleStore => "SingleStore".to_owned(),
            Self::PostgresOfficial => "PostgreSQL".to_owned(),
            Self::CockroachDb => "CockroachDB".to_owned(),
            Self::AmazonRedshift => "Amazon Redshift".to_owned(),
            Self::Greenplum => "Greenplum".to_owned(),
            Self::Unknown(raw) => format!("未知变体（{raw}）"),
        }
    }

    #[must_use]
    pub fn code(&self) -> String {
        match self {
            Self::MySqlOfficial => "mysql_official".to_owned(),
            Self::MariaDb => "mariadb".to_owned(),
            Self::TiDb => "tidb".to_owned(),
            Self::SingleStore => "singlestore".to_owned(),
            Self::PostgresOfficial => "postgres_official".to_owned(),
            Self::CockroachDb => "cockroachdb".to_owned(),
            Self::AmazonRedshift => "amazon_redshift".to_owned(),
            Self::Greenplum => "greenplum".to_owned(),
            Self::Unknown(raw) => format!("unknown:{raw}"),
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

impl CapabilityLevel {
    #[must_use]
    pub const fn rank(&self) -> u8 {
        match self {
            Self::Unavailable { .. } => 0,
            Self::ReadOnly => 1,
            Self::PlanOnly => 2,
            Self::Executable => 3,
            Self::Verifiable => 4,
        }
    }

    #[must_use]
    pub const fn is_writable(&self) -> bool {
        matches!(self, Self::Executable | Self::Verifiable)
    }

    /// Returns the lower (more restrictive) capability level, never upgrading `Unavailable`.
    #[must_use]
    pub fn cap_at(self, ceiling: Self) -> Self {
        if self.rank() <= ceiling.rank() {
            self
        } else {
            ceiling
        }
    }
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
    fn engine_kind_slugs_and_display_names_are_stable() {
        assert_eq!(EngineKind::MySql.as_slug(), "mysql");
        assert_eq!(EngineKind::Postgres.as_slug(), "postgres");
        assert_eq!(EngineKind::MySql.display_name(), "MySQL");
        assert_eq!(EngineKind::Postgres.display_name(), "PostgreSQL");
        assert_eq!(
            EngineKind::from_slug_compat("mysql"),
            Some(EngineKind::MySql)
        );
        assert_eq!(
            EngineKind::from_slug_compat("mysql84"),
            Some(EngineKind::MySql)
        );
        assert_eq!(
            EngineKind::from_slug_compat("postgres"),
            Some(EngineKind::Postgres)
        );
        assert_eq!(
            EngineKind::from_slug_compat("postgres17"),
            Some(EngineKind::Postgres)
        );
        assert_eq!(
            EngineKind::from_slug_compat("postgresql"),
            Some(EngineKind::Postgres)
        );
        assert_eq!(EngineKind::from_slug_compat("unknown_engine"), None);
    }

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
