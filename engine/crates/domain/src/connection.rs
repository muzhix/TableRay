use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    ConnectionId, EndpointKind, EngineError, EngineKind, ErrorCategory, ExecutionPhase,
    KnownEffect, SafetyProfile, TlsPolicy,
};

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

/// SSH tunnel policy for TCP database endpoints (`ADR-0011`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum SshPolicy {
    #[default]
    #[serde(alias = "None")]
    None,
    #[serde(alias = "OpenSsh")]
    OpenSsh {
        bastion_host: String,
        bastion_port: u16,
        bastion_user: String,
        identity_file: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        credential_ref: Option<String>,
    },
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

    #[must_use]
    pub fn credential_ref(&self) -> Option<&str> {
        match self {
            Self::None => None,
            Self::OpenSsh { credential_ref, .. } => credential_ref.as_deref(),
        }
    }
}

/// Default SQLite busy timeout in milliseconds (`5000 ms`).
pub const DEFAULT_LOCAL_FILE_BUSY_TIMEOUT_MS: u32 = 5_000;

fn default_true() -> bool {
    true
}

fn default_busy_timeout_ms() -> u32 {
    DEFAULT_LOCAL_FILE_BUSY_TIMEOUT_MS
}

/// Strongly-typed polymorphic database connection endpoint (`ADR-0015`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConnectionEndpoint {
    Tcp {
        host: String,
        port: u16,
        username: String,
        tls_policy: TlsPolicy,
        #[serde(default)]
        ssh_policy: SshPolicy,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        credential_ref: Option<String>,
    },
    LocalFile {
        /// Normalized absolute path explicitly chosen by the user (`NSOpenPanel`/`NSSavePanel`).
        file_path: String,
        #[serde(default)]
        open_read_only: bool,
        #[serde(default)]
        create_if_missing: bool,
        #[serde(default = "default_true")]
        enable_foreign_keys: bool,
        #[serde(default = "default_busy_timeout_ms")]
        busy_timeout_ms: u32,
    },
    CloudHttp {
        endpoint_url: String,
        #[serde(default)]
        username: Option<String>,
        tls_policy: TlsPolicy,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        credential_ref: Option<String>,
        /// Additional non-secret routing parameters (NEVER store passwords or auth tokens here).
        #[serde(default)]
        extra_params: BTreeMap<String, String>,
    },
}

impl ConnectionEndpoint {
    #[must_use]
    pub const fn kind(&self) -> EndpointKind {
        match self {
            Self::Tcp { .. } => EndpointKind::Tcp,
            Self::LocalFile { .. } => EndpointKind::LocalFile,
            Self::CloudHttp { .. } => EndpointKind::CloudHttp,
        }
    }

    /// Returns a credential-free copy safe for portable sanitized export or profile duplication.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        match self {
            Self::Tcp {
                host,
                port,
                username,
                tls_policy,
                ssh_policy,
                credential_ref: _,
            } => Self::Tcp {
                host: host.clone(),
                port: *port,
                username: username.clone(),
                tls_policy: tls_policy.clone(),
                ssh_policy: ssh_policy.sanitized(),
                credential_ref: None,
            },
            Self::LocalFile {
                file_path,
                open_read_only,
                create_if_missing,
                enable_foreign_keys,
                busy_timeout_ms,
            } => Self::LocalFile {
                file_path: file_path.clone(),
                open_read_only: *open_read_only,
                create_if_missing: *create_if_missing,
                enable_foreign_keys: *enable_foreign_keys,
                busy_timeout_ms: *busy_timeout_ms,
            },
            Self::CloudHttp {
                endpoint_url,
                username,
                tls_policy,
                credential_ref: _,
                extra_params,
            } => Self::CloudHttp {
                endpoint_url: endpoint_url.clone(),
                username: username.clone(),
                tls_policy: tls_policy.clone(),
                credential_ref: None,
                extra_params: extra_params.clone(),
            },
        }
    }

    /// Concise human-readable endpoint summary for launcher cards and SQLite `endpoint_summary`.
    #[must_use]
    pub fn summary_label(&self) -> String {
        match self {
            Self::Tcp { host, port, .. } => format!("{host}:{port}"),
            Self::LocalFile {
                file_path,
                open_read_only,
                ..
            } => {
                let short = compact_file_path_label(file_path);
                if *open_read_only {
                    format!("{short} · 只读")
                } else {
                    short
                }
            }
            Self::CloudHttp { endpoint_url, .. } => endpoint_url.clone(),
        }
    }

    /// Deterministic `account_context` bound into `ObjectIdentity` (`ADR-0015`).
    #[must_use]
    pub fn account_context(&self) -> String {
        match self {
            Self::Tcp {
                host,
                port,
                username,
                ..
            } => format!("{username}@{host}:{port}"),
            Self::LocalFile { file_path, .. } => {
                let mut hasher = Sha256::new();
                hasher.update(file_path.trim().as_bytes());
                let digest = hasher.finalize();
                let mut hex_prefix = String::with_capacity(12);
                for byte in digest.iter().take(6) {
                    use std::fmt::Write as _;
                    let _ = write!(&mut hex_prefix, "{byte:02x}");
                }
                format!("local_file:{hex_prefix}")
            }
            Self::CloudHttp {
                endpoint_url,
                username,
                ..
            } => {
                let user = username
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("token");
                let host_port = extract_url_authority(endpoint_url);
                format!("{user}@{host_port}")
            }
        }
    }

    #[must_use]
    pub fn credential_ref(&self) -> Option<&str> {
        match self {
            Self::Tcp { credential_ref, .. } | Self::CloudHttp { credential_ref, .. } => {
                credential_ref.as_deref()
            }
            Self::LocalFile { .. } => None,
        }
    }

    #[must_use]
    pub fn tls_policy(&self) -> Option<&TlsPolicy> {
        match self {
            Self::Tcp { tls_policy, .. } | Self::CloudHttp { tls_policy, .. } => Some(tls_policy),
            Self::LocalFile { .. } => None,
        }
    }

    #[must_use]
    pub fn ssh_policy(&self) -> Option<&SshPolicy> {
        match self {
            Self::Tcp { ssh_policy, .. } => Some(ssh_policy),
            Self::LocalFile { .. } | Self::CloudHttp { .. } => None,
        }
    }

    #[must_use]
    pub fn is_tls_requested(&self) -> bool {
        match self {
            Self::Tcp { tls_policy, .. } | Self::CloudHttp { tls_policy, .. } => {
                !matches!(tls_policy, TlsPolicy::Disabled)
            }
            Self::LocalFile { .. } => false,
        }
    }

    /// Validates required fields for this endpoint variant before persisting or connecting.
    pub fn validate(&self) -> Result<(), EngineError> {
        match self {
            Self::Tcp {
                host,
                port,
                username,
                ..
            } => {
                if host.trim().is_empty() || *port == 0 || username.trim().is_empty() {
                    return Err(EngineError::new(
                        ErrorCategory::Constraint,
                        ExecutionPhase::Prepare,
                        KnownEffect::None,
                        false,
                        "TCP 连接的主机地址、有效端口与用户名均不能为空。",
                        "请填写完整的连接信息后再保存或测试。",
                    ));
                }
                Ok(())
            }
            Self::LocalFile { file_path, .. } => {
                let trimmed = file_path.trim();
                if trimmed.is_empty() || trimmed.contains('\0') {
                    return Err(EngineError::new(
                        ErrorCategory::Constraint,
                        ExecutionPhase::Prepare,
                        KnownEffect::None,
                        false,
                        "本地数据库文件路径不能为空。",
                        "请通过系统文件选择器选择数据库文件后再保存或测试。",
                    ));
                }
                Ok(())
            }
            Self::CloudHttp { endpoint_url, .. } => {
                let trimmed = endpoint_url.trim();
                let valid_scheme = trimmed.starts_with("http://")
                    || trimmed.starts_with("https://")
                    || trimmed.starts_with("libsql://");
                if !valid_scheme || extract_url_authority(trimmed).is_empty() {
                    return Err(EngineError::new(
                        ErrorCategory::Constraint,
                        ExecutionPhase::Prepare,
                        KnownEffect::None,
                        false,
                        "云端 HTTP 端点 URL 必须以 http://、https:// 或 libsql:// 开头且包含有效主机。",
                        "请填写完整的服务端点 URL 后再保存或测试。",
                    ));
                }
                Ok(())
            }
        }
    }
}

fn compact_file_path_label(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let parts: Vec<&str> = trimmed.split('/').filter(|s| !s.is_empty()).collect();
    if parts.len() <= 2 {
        return trimmed.to_owned();
    }
    format!("…/{}/{}", parts[parts.len() - 2], parts[parts.len() - 1])
}

fn extract_url_authority(url: &str) -> &str {
    let after_scheme = url
        .split_once("://")
        .map_or(url, |(_, rest)| rest)
        .trim_start_matches('/');
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(after_scheme);
    authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host)
}

/// Persisted connection configuration with monotonic `config_revision` (`blueprint.md §4.1`, `ADR-0015`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionProfile {
    pub connection_id: ConnectionId,
    pub name: String,
    pub group_name: String,
    pub environment_tag: EnvironmentTag,
    pub safety_profile: SafetyProfile,
    #[serde(alias = "dialect")]
    pub engine_kind: EngineKind,
    pub endpoint: ConnectionEndpoint,
    pub default_database: Option<String>,
    pub timezone_policy: Option<String>,
    pub config_revision: u64,
    pub updated_at: String,
}

impl ConnectionProfile {
    /// Returns true if any identity, channel, or security field differs (which MUST increment `config_revision`).
    /// Display-only fields (`name`, `group_name`, `environment_tag`) intentionally do NOT trigger revision bump.
    #[must_use]
    pub fn identity_or_security_changed(&self, draft: &ProfileDraft) -> bool {
        self.engine_kind != draft.engine_kind
            || self.endpoint != draft.endpoint
            || self.default_database != draft.default_database
            || self.timezone_policy != draft.timezone_policy
            || self.safety_profile != draft.safety_profile
    }

    #[must_use]
    pub fn account_context(&self) -> String {
        self.endpoint.account_context()
    }

    #[must_use]
    pub fn endpoint_kind(&self) -> EndpointKind {
        self.endpoint.kind()
    }

    #[must_use]
    pub fn endpoint_summary(&self) -> String {
        self.endpoint.summary_label()
    }

    #[must_use]
    pub fn credential_ref(&self) -> Option<&str> {
        self.endpoint.credential_ref()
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
    pub endpoint: ConnectionEndpoint,
    pub default_database: Option<String>,
    pub timezone_policy: Option<String>,
}

/// Outcome of saving a `ConnectionProfile`, indicating whether `config_revision` was incremented.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveProfileResult {
    pub profile: ConnectionProfile,
    pub revision_incremented: bool,
}

/// Sanitized, credential-free connection entry for portable export/import (`blueprint.md §4.1`, `ADR-0015`).
///
/// Serializes using `schema_v = 3` polymorphic `endpoint`, while transparently deserializing
/// legacy `schema_v = 1 / 2` flat TCP entries (`host`, `port`, `username`, `tls_policy`, `ssh_policy`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SanitizedProfileExport {
    pub name: String,
    pub group_name: String,
    pub environment_tag: EnvironmentTag,
    pub safety_profile: SafetyProfile,
    pub engine_kind: EngineKind,
    pub endpoint: ConnectionEndpoint,
    pub default_database: Option<String>,
    pub timezone_policy: Option<String>,
}

#[derive(Deserialize)]
struct SanitizedProfileExportWire {
    name: String,
    group_name: String,
    environment_tag: EnvironmentTag,
    safety_profile: SafetyProfile,
    #[serde(alias = "dialect")]
    engine_kind: EngineKind,
    #[serde(default)]
    endpoint: Option<ConnectionEndpoint>,
    #[serde(default)]
    host: Option<String>,
    #[serde(default)]
    port: Option<u16>,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    tls_policy: Option<TlsPolicy>,
    #[serde(default)]
    ssh_policy: SshPolicy,
    #[serde(default)]
    default_database: Option<String>,
    #[serde(default)]
    timezone_policy: Option<String>,
}

impl<'de> Deserialize<'de> for SanitizedProfileExport {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let wire = SanitizedProfileExportWire::deserialize(deserializer)?;
        let endpoint = if let Some(ep) = wire.endpoint {
            ep.sanitized()
        } else {
            let host = wire
                .host
                .ok_or_else(|| serde::de::Error::missing_field("endpoint or host"))?;
            let port = wire
                .port
                .ok_or_else(|| serde::de::Error::missing_field("endpoint or port"))?;
            let username = wire
                .username
                .ok_or_else(|| serde::de::Error::missing_field("endpoint or username"))?;
            let tls_policy = wire.tls_policy.unwrap_or(TlsPolicy::Disabled);
            ConnectionEndpoint::Tcp {
                host,
                port,
                username,
                tls_policy,
                ssh_policy: wire.ssh_policy.sanitized(),
                credential_ref: None,
            }
        };

        Ok(Self {
            name: wire.name,
            group_name: wire.group_name,
            environment_tag: wire.environment_tag,
            safety_profile: wire.safety_profile,
            engine_kind: wire.engine_kind,
            endpoint,
            default_database: wire.default_database,
            timezone_policy: wire.timezone_policy,
        })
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
            endpoint: profile.endpoint.sanitized(),
            default_database: profile.default_database.clone(),
            timezone_policy: profile.timezone_policy.clone(),
        }
    }
}

/// Versioned JSON bundle for password-free profile transfer (`schema_v = 3`, imports `1 / 2 / 3`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SanitizedProfileBundle {
    pub schema_v: u32,
    pub exported_at: String,
    pub profiles: Vec<SanitizedProfileExport>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_tcp_endpoint() -> ConnectionEndpoint {
        ConnectionEndpoint::Tcp {
            host: "127.0.0.1".to_owned(),
            port: 13306,
            username: "tableray_ro".to_owned(),
            tls_policy: TlsPolicy::Disabled,
            ssh_policy: SshPolicy::None,
            credential_ref: Some("cred_01JTEST".to_owned()),
        }
    }

    fn sample_profile() -> ConnectionProfile {
        ConnectionProfile {
            connection_id: ConnectionId("conn_01JTEST".to_owned()),
            name: "Dev MySQL".to_owned(),
            group_name: "Local".to_owned(),
            environment_tag: EnvironmentTag::dev(),
            safety_profile: SafetyProfile::Standard,
            engine_kind: EngineKind::MySql,
            endpoint: sample_tcp_endpoint(),
            default_database: Some("sales_dev".to_owned()),
            timezone_policy: Some("+00:00".to_owned()),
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
            endpoint: profile.endpoint.clone(),
            default_database: profile.default_database.clone(),
            timezone_policy: profile.timezone_policy.clone(),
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
            endpoint: profile.endpoint.clone(),
            default_database: profile.default_database.clone(),
            timezone_policy: profile.timezone_policy.clone(),
        };
        assert!(profile.identity_or_security_changed(&draft));

        draft.safety_profile = SafetyProfile::Standard;
        draft.endpoint = ConnectionEndpoint::Tcp {
            host: "127.0.0.1".to_owned(),
            port: 13306,
            username: "tableray_ro".to_owned(),
            tls_policy: TlsPolicy::VerifyFull {
                custom_ca_pem: None,
            },
            ssh_policy: SshPolicy::None,
            credential_ref: Some("cred_01JTEST".to_owned()),
        };
        assert!(profile.identity_or_security_changed(&draft));
    }

    #[test]
    fn local_file_and_cloud_http_account_context_and_sanitization() {
        let file_ep = ConnectionEndpoint::LocalFile {
            file_path: "/tmp/tableray/sample.sqlite".to_owned(),
            open_read_only: true,
            create_if_missing: false,
            enable_foreign_keys: true,
            busy_timeout_ms: 5000,
        };
        let ctx = file_ep.account_context();
        assert!(ctx.starts_with("local_file:"));
        assert_eq!(ctx.len(), "local_file:".len() + 12);
        assert_eq!(file_ep.summary_label(), "…/tableray/sample.sqlite · 只读");

        let http_ep = ConnectionEndpoint::CloudHttp {
            endpoint_url: "https://ch.internal:8443".to_owned(),
            username: Some("analyst".to_owned()),
            tls_policy: TlsPolicy::VerifyFull {
                custom_ca_pem: None,
            },
            credential_ref: Some("cred_secret".to_owned()),
            extra_params: BTreeMap::new(),
        };
        assert_eq!(http_ep.account_context(), "analyst@ch.internal:8443");
        assert!(http_ep.sanitized().credential_ref().is_none());
    }
}
