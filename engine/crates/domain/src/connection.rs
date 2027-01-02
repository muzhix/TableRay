use serde::{Deserialize, Serialize};

use crate::{ConnectionId, EngineKind, SafetyProfile, TlsPolicy};

/// System semantic color token for `EnvironmentTag` (never raw RGB/Hex).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SemanticColorToken {
    Blue,
    Teal,
    Orange,
    Red,
    Purple,
    Gray,
}

/// Pure visual/semantic environment badge orthogonal to `SafetyProfile` (blueprint §4.1).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EnvironmentTag {
    pub name: String,
    pub symbol_name: String,
    pub color_token: SemanticColorToken,
}

impl EnvironmentTag {
    #[must_use]
    pub fn dev() -> Self {
        Self {
            name: "开发".to_owned(),
            symbol_name: "hammer.circle.fill".to_owned(),
            color_token: SemanticColorToken::Blue,
        }
    }

    #[must_use]
    pub fn test() -> Self {
        Self {
            name: "测试".to_owned(),
            symbol_name: "checkmark.seal.fill".to_owned(),
            color_token: SemanticColorToken::Teal,
        }
    }

    #[must_use]
    pub fn staging() -> Self {
        Self {
            name: "预发".to_owned(),
            symbol_name: "shield.lefthalf.filled".to_owned(),
            color_token: SemanticColorToken::Orange,
        }
    }

    #[must_use]
    pub fn prod() -> Self {
        Self {
            name: "生产".to_owned(),
            symbol_name: "exclamationmark.shield.fill".to_owned(),
            color_token: SemanticColorToken::Red,
        }
    }
}

/// SSH tunnel policy placeholder (active OpenSSH `SSH_ASKPASS` execution lands in M4 after Spike S5).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum SshPolicy {
    #[default]
    None,
    OpenSsh {
        bastion_host: String,
        bastion_port: u16,
        bastion_user: String,
        identity_file: Option<String>,
        credential_ref: Option<String>,
    },
}

/// Persisted connection configuration with monotonic `config_revision` (blueprint §4.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionProfile {
    pub connection_id: ConnectionId,
    pub name: String,
    pub group_name: String,
    pub environment_tag: EnvironmentTag,
    pub safety_profile: SafetyProfile,
    #[serde(alias = "dialect")]
    pub engine_kind: EngineKind,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub default_database: Option<String>,
    pub timezone_policy: Option<String>,
    pub tls_policy: TlsPolicy,
    pub ssh_policy: SshPolicy,
    pub credential_ref: Option<String>,
    pub config_revision: u64,
    pub updated_at: String,
}

impl ConnectionProfile {
    /// Returns true if any identity, channel, or security field differs (which MUST increment `config_revision`).
    /// Display-only fields (`name`, `group_name`, `environment_tag`) intentionally do NOT trigger revision bump.
    #[must_use]
    pub fn identity_or_security_changed(&self, draft: &ProfileDraft) -> bool {
        self.engine_kind != draft.engine_kind
            || self.host != draft.host
            || self.port != draft.port
            || self.username != draft.username
            || self.default_database != draft.default_database
            || self.timezone_policy != draft.timezone_policy
            || self.tls_policy != draft.tls_policy
            || self.ssh_policy != draft.ssh_policy
            || self.credential_ref != draft.credential_ref
            || self.safety_profile != draft.safety_profile
    }

    #[must_use]
    pub fn account_context(&self) -> String {
        format!("{}@{}:{}", self.username, self.host, self.port)
    }
}

/// Mutable draft input for creating or updating a `ConnectionProfile`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileDraft {
    pub connection_id: Option<ConnectionId>,
    pub name: String,
    pub group_name: String,
    pub environment_tag: EnvironmentTag,
    pub safety_profile: SafetyProfile,
    #[serde(alias = "dialect")]
    pub engine_kind: EngineKind,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub default_database: Option<String>,
    pub timezone_policy: Option<String>,
    pub tls_policy: TlsPolicy,
    pub ssh_policy: SshPolicy,
    pub credential_ref: Option<String>,
}

/// Outcome of saving a `ConnectionProfile`, indicating whether `config_revision` was incremented.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveProfileResult {
    pub profile: ConnectionProfile,
    pub revision_incremented: bool,
}

/// Sanitized, credential-free connection entry for portable export/import (`blueprint.md §4.1`).
/// Intentionally omits `credential_ref`, passwords, and secrets at the type level,
/// while preserving sanitized SSH tunnel topology (`credential_ref: None`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SanitizedProfileExport {
    pub name: String,
    pub group_name: String,
    pub environment_tag: EnvironmentTag,
    pub safety_profile: SafetyProfile,
    #[serde(alias = "dialect")]
    pub engine_kind: EngineKind,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub default_database: Option<String>,
    pub timezone_policy: Option<String>,
    pub tls_policy: TlsPolicy,
    #[serde(default)]
    pub ssh_policy: SshPolicy,
}

impl SshPolicy {
    /// Returns a copy with any Keychain `credential_ref` stripped for sanitized export/duplication.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        match self {
            Self::None => Self::None,
            Self::OpenSsh {
                bastion_host,
                bastion_port,
                bastion_user,
                identity_file,
                credential_ref: _,
            } => Self::OpenSsh {
                bastion_host: bastion_host.clone(),
                bastion_port: *bastion_port,
                bastion_user: bastion_user.clone(),
                identity_file: identity_file.clone(),
                credential_ref: None,
            },
        }
    }
}

impl From<&ConnectionProfile> for SanitizedProfileExport {
    fn from(profile: &ConnectionProfile) -> Self {
        Self {
            name: profile.name.clone(),
            group_name: profile.group_name.clone(),
            environment_tag: profile.environment_tag.clone(),
            safety_profile: profile.safety_profile,
            engine_kind: profile.engine_kind,
            host: profile.host.clone(),
            port: profile.port,
            username: profile.username.clone(),
            default_database: profile.default_database.clone(),
            timezone_policy: profile.timezone_policy.clone(),
            tls_policy: profile.tls_policy.clone(),
            ssh_policy: profile.ssh_policy.sanitized(),
        }
    }
}

/// Versioned JSON bundle for password-free profile transfer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SanitizedProfileBundle {
    pub schema_v: u32,
    pub exported_at: String,
    pub profiles: Vec<SanitizedProfileExport>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_profile() -> ConnectionProfile {
        ConnectionProfile {
            connection_id: ConnectionId("conn_01JTEST".to_owned()),
            name: "Dev MySQL".to_owned(),
            group_name: "Local".to_owned(),
            environment_tag: EnvironmentTag::dev(),
            safety_profile: SafetyProfile::Standard,
            engine_kind: EngineKind::MySql,
            host: "127.0.0.1".to_owned(),
            port: 13306,
            username: "tableray_ro".to_owned(),
            default_database: Some("sales_dev".to_owned()),
            timezone_policy: Some("+00:00".to_owned()),
            tls_policy: TlsPolicy::Disabled,
            ssh_policy: SshPolicy::None,
            credential_ref: Some("cred_01JTEST".to_owned()),
            config_revision: 1,
            updated_at: "2026-12-27T00:00:00Z".to_owned(),
        }
    }

    #[test]
    fn display_only_changes_do_not_bump_config_revision() {
        let profile = sample_profile();
        let draft = ProfileDraft {
            connection_id: Some(profile.connection_id.clone()),
            name: "Renamed Dev".to_owned(),
            group_name: "Team A".to_owned(),
            environment_tag: EnvironmentTag::test(),
            safety_profile: profile.safety_profile,
            engine_kind: profile.engine_kind,
            host: profile.host.clone(),
            port: profile.port,
            username: profile.username.clone(),
            default_database: profile.default_database.clone(),
            timezone_policy: profile.timezone_policy.clone(),
            tls_policy: profile.tls_policy.clone(),
            ssh_policy: profile.ssh_policy.clone(),
            credential_ref: profile.credential_ref.clone(),
        };
        assert!(!profile.identity_or_security_changed(&draft));
    }

    #[test]
    fn security_or_channel_changes_require_config_revision_bump() {
        let profile = sample_profile();
        let mut draft = ProfileDraft {
            connection_id: Some(profile.connection_id.clone()),
            name: profile.name.clone(),
            group_name: profile.group_name.clone(),
            environment_tag: profile.environment_tag.clone(),
            safety_profile: SafetyProfile::Protected,
            engine_kind: profile.engine_kind,
            host: profile.host.clone(),
            port: profile.port,
            username: profile.username.clone(),
            default_database: profile.default_database.clone(),
            timezone_policy: profile.timezone_policy.clone(),
            tls_policy: profile.tls_policy.clone(),
            ssh_policy: profile.ssh_policy.clone(),
            credential_ref: profile.credential_ref.clone(),
        };
        assert!(profile.identity_or_security_changed(&draft));

        draft.safety_profile = SafetyProfile::Standard;
        draft.tls_policy = TlsPolicy::VerifyFull {
            custom_ca_pem: None,
        };
        assert!(profile.identity_or_security_changed(&draft));
    }
}
