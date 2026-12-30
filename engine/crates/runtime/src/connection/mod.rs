use std::collections::HashMap;
use std::sync::Arc;

use tableray_domain::{
    CapabilityMatrix, ConnectionId, ConnectionProfile, ConnectionTestFailureKind,
    ConnectionTestResult, DatabaseDriver, Dialect, EngineError, EphemeralCredential, ErrorCategory,
    ExecutionPhase, KnownEffect, ProfileDraft, SanitizedProfileBundle, SanitizedProfileExport,
    SessionConnectRequest, SessionGeneration, SessionPurpose,
};

use crate::storage::{LocalStore, utc_rfc3339_now};

/// Runs an ephemeral connection test and classifies failures into the 5 categories of `blueprint.md §4.2`.
pub async fn test_connection(
    drivers: &HashMap<Dialect, Arc<dyn DatabaseDriver>>,
    req: SessionConnectRequest,
) -> ConnectionTestResult {
    let Some(driver) = drivers.get(&req.dialect).cloned() else {
        return ConnectionTestResult {
            ok: false,
            failure_kind: Some(ConnectionTestFailureKind::Network),
            server_version: None,
            baseline_verified: false,
            tls_active: false,
            session_tz: None,
            account_context: None,
            summary: format!("未注册方言 {:?} 的驱动。", req.dialect),
            next_action: "请检查核心引擎初始化配置。".to_owned(),
        };
    };

    let safety_profile = req.safety_profile;
    let tls_requested = !matches!(req.tls_policy, tableray_domain::TlsPolicy::Disabled);
    let mut connect_req = req;
    connect_req.purpose = SessionPurpose::Metadata;

    let mut session = match driver.connect(connect_req, SessionGeneration(1)).await {
        Ok(s) => s,
        Err(err) => return map_connect_error_to_test_result(&err),
    };

    let caps: Result<CapabilityMatrix, EngineError> = session.inspect_capabilities().await;
    let session_tz = session.session_tz().to_owned();
    let _ = session.close().await;

    match caps {
        Ok(raw_matrix) => {
            let matrix = raw_matrix.with_safety_profile_cap(safety_profile);
            let baseline_note = if matrix.baseline_verified {
                "已通过 1.0 基线版本核验"
            } else {
                "当前服务端版本未在 1.0 固定补丁基线验证（标为未验证）"
            };
            ConnectionTestResult {
                ok: true,
                failure_kind: None,
                server_version: Some(matrix.server_version.clone()),
                baseline_verified: matrix.baseline_verified,
                tls_active: tls_requested,
                session_tz: Some(session_tz),
                account_context: Some(matrix.account_context.clone()),
                summary: format!(
                    "连接成功：{} · {}（{}）",
                    matrix.dialect.display_name(),
                    matrix.server_version,
                    baseline_note
                ),
                next_action: "可以保存配置并打开工作窗口。".to_owned(),
            }
        }
        Err(err) => map_connect_error_to_test_result(&err),
    }
}

/// Exports selected (or all) `ConnectionProfile`s to a portable JSON string with ZERO credentials or refs.
pub fn export_profiles_sanitized(
    store: &LocalStore,
    selected_ids: &[ConnectionId],
) -> Result<String, EngineError> {
    let all = store.list_profiles()?;
    let filtered: Vec<SanitizedProfileExport> = if selected_ids.is_empty() {
        all.iter().map(SanitizedProfileExport::from).collect()
    } else {
        all.iter()
            .filter(|p| selected_ids.contains(&p.connection_id))
            .map(SanitizedProfileExport::from)
            .collect()
    };

    let bundle = SanitizedProfileBundle {
        schema_v: 1,
        exported_at: utc_rfc3339_now(),
        profiles: filtered,
    };

    serde_json::to_string_pretty(&bundle).map_err(|err| {
        EngineError::new(
            ErrorCategory::Internal,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!("序列化无密码连接清单失败：{err}"),
            "请重试导出。",
        )
    })
}

/// Imports a sanitized, credential-free JSON bundle into local storage with fresh IDs and `credential_ref = None`.
pub fn import_profiles_sanitized(
    store: &LocalStore,
    json_payload: &str,
) -> Result<Vec<ConnectionProfile>, EngineError> {
    let bundle: SanitizedProfileBundle = serde_json::from_str(json_payload).map_err(|err| {
        EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!("无法解析无密码连接清单 JSON：{err}"),
            "请确认选择的是 TableRay 导出的有效连接清单文件。",
        )
    })?;

    if bundle.schema_v != 1 {
        return Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!("不支持的连接清单格式版本 schema_v={}。", bundle.schema_v),
            "请升级 TableRay 或使用 v1 清单格式。",
        ));
    }

    let mut imported = Vec::with_capacity(bundle.profiles.len());
    for entry in bundle.profiles {
        let saved = store.save_profile(ProfileDraft {
            connection_id: None,
            name: entry.name,
            group_name: entry.group_name,
            environment_tag: entry.environment_tag,
            safety_profile: entry.safety_profile,
            dialect: entry.dialect,
            host: entry.host,
            port: entry.port,
            username: entry.username,
            default_database: entry.default_database,
            timezone_policy: entry.timezone_policy,
            tls_policy: entry.tls_policy,
            ssh_policy: entry.ssh_policy.sanitized(),
            credential_ref: None,
        })?;
        imported.push(saved.profile);
    }

    Ok(imported)
}

/// Helper to build a `SessionConnectRequest` from a persisted `ConnectionProfile` and ephemeral secret.
#[must_use]
pub fn connect_request_from_profile(
    profile: &ConnectionProfile,
    credential: EphemeralCredential,
    database_override: Option<String>,
    schema_override: Option<String>,
    purpose: SessionPurpose,
) -> SessionConnectRequest {
    connect_request_from_profile_with_ssh(
        profile,
        credential,
        None,
        database_override,
        schema_override,
        purpose,
    )
}

/// Builds a `SessionConnectRequest` including an optional Keychain-hosted SSH credential (`M4-02`).
#[must_use]
pub fn connect_request_from_profile_with_ssh(
    profile: &ConnectionProfile,
    credential: EphemeralCredential,
    ssh_credential: Option<EphemeralCredential>,
    database_override: Option<String>,
    schema_override: Option<String>,
    purpose: SessionPurpose,
) -> SessionConnectRequest {
    SessionConnectRequest {
        connection_id: profile.connection_id.clone(),
        config_revision: profile.config_revision,
        dialect: profile.dialect,
        host: profile.host.clone(),
        port: profile.port,
        username: profile.username.clone(),
        credential,
        database: database_override.or_else(|| profile.default_database.clone()),
        schema: schema_override,
        tls_policy: profile.tls_policy.clone(),
        ssh_policy: profile.ssh_policy.clone(),
        ssh_credential,
        safety_profile: profile.safety_profile,
        purpose,
        timezone_policy: profile.timezone_policy.clone(),
    }
}

fn map_connect_error_to_test_result(err: &EngineError) -> ConnectionTestResult {
    let lower = format!(
        "{} {}",
        err.ui_detail.to_ascii_lowercase(),
        err.diagnostic_detail.to_ascii_lowercase()
    );
    let failure_kind = if lower.contains("ssh") && lower.contains("host key") {
        ConnectionTestFailureKind::SshHostKey
    } else if lower.contains("tls")
        || lower.contains("ssl")
        || lower.contains("cert")
        || lower.contains("hostname")
        || lower.contains("invalidcertificate")
    {
        ConnectionTestFailureKind::TlsVerification
    } else {
        match err.category {
            ErrorCategory::Auth => ConnectionTestFailureKind::Auth,
            ErrorCategory::Permission => ConnectionTestFailureKind::Permission,
            _ => ConnectionTestFailureKind::Network,
        }
    };

    let next_action = match failure_kind {
        ConnectionTestFailureKind::Network => {
            "检查主机地址、端口、防火墙或数据库容器是否正在运行。".to_owned()
        }
        ConnectionTestFailureKind::TlsVerification => {
            "核对自定义 CA 证书、主机名匹配或 TLS 档位（绝不会静默降级）。".to_owned()
        }
        ConnectionTestFailureKind::SshHostKey => {
            "SSH 主机密钥发生变化，请核实服务器指纹后再更新 known_hosts。".to_owned()
        }
        ConnectionTestFailureKind::Auth => {
            "检查用户名、Keychain 密码或服务端认证插件配置。".to_owned()
        }
        ConnectionTestFailureKind::Permission => {
            "账号已通过认证但无权访问目标库或缺少所需权限，请联系管理员授权或改用只读库。"
                .to_owned()
        }
    };

    ConnectionTestResult {
        ok: false,
        failure_kind: Some(failure_kind),
        server_version: None,
        baseline_verified: false,
        tls_active: false,
        session_tz: None,
        account_context: None,
        summary: err.ui_detail.clone(),
        next_action,
    }
}

#[cfg(test)]
mod tests {
    use tableray_domain::{EnvironmentTag, SafetyProfile, SshPolicy, TlsPolicy};

    use super::*;

    #[test]
    fn sanitized_export_strips_credentials_and_imports_cleanly() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = LocalStore::open(dir.path()).expect("store");
        let saved = store
            .save_profile(ProfileDraft {
                connection_id: None,
                name: "Prod RO".to_owned(),
                group_name: "Production".to_owned(),
                environment_tag: EnvironmentTag::prod(),
                safety_profile: SafetyProfile::ReadOnlyGuard,
                dialect: Dialect::Postgres17,
                host: "127.0.0.1".to_owned(),
                port: 15432,
                username: "tableray_ro".to_owned(),
                default_database: Some("tableray_m0".to_owned()),
                timezone_policy: Some("UTC".to_owned()),
                tls_policy: TlsPolicy::VerifyFull {
                    custom_ca_pem: None,
                },
                ssh_policy: SshPolicy::None,
                credential_ref: Some("secret_keychain_ref_do_not_export".to_owned()),
            })
            .expect("save");

        let json = export_profiles_sanitized(&store, &[saved.profile.connection_id])
            .expect("export sanitized");
        assert!(!json.contains("secret_keychain_ref_do_not_export"));
        assert!(!json.contains("credential_ref"));
        assert!(!json.contains("password"));

        let dir2 = tempfile::tempdir().expect("tempdir2");
        let store2 = LocalStore::open(dir2.path()).expect("store2");
        let imported = import_profiles_sanitized(&store2, &json).expect("import sanitized");
        assert_eq!(imported.len(), 1);
        assert_eq!(imported[0].name, "Prod RO");
        assert_eq!(imported[0].safety_profile, SafetyProfile::ReadOnlyGuard);
        assert_eq!(imported[0].config_revision, 1);
        assert!(imported[0].credential_ref.is_none());
    }
}
