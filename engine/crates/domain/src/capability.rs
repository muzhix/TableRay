use serde::{Deserialize, Serialize};

use crate::{
    CapabilityLevel, EngineKind, SafetyProfile, ServerFlavor, ServerVersion,
    probe_support_tier_and_features,
};

/// Three-tier verification and safety degradation classification (`ADR-0014`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SupportTier {
    /// Verified end-to-end across dual-DB automation and fault injection (MySQL 8.0/8.4, PG 14–17).
    Tier1Verified,
    /// Protocol-compatible non-baseline version: browse/query/export/row-edit work; single-table DDL capped at PlanOnly.
    Tier2CompatibleDegraded,
    /// Legacy version or unadapted derivative flavor: GUI writes, DDL, compare, and import disabled.
    Tier3ReadOnlyFallback,
}

/// Fine-grained server capabilities probed from version and flavor (`ADR-0014`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)]
pub struct EngineFeatureFlags {
    pub uses_schema_namespace: bool,
    pub supports_row_level_for_update: bool,
    pub supports_transactional_ddl: bool,
    pub supports_check_constraints_catalog: bool,
    pub supports_generated_columns: bool,
    pub supports_virtual_generated_columns: bool,
    pub supports_expression_indexes: bool,
    pub supports_invisible_indexes: bool,
    pub supports_include_indexes: bool,
    pub supports_identity_columns: bool,
    pub supports_rls_metadata: bool,
    pub supports_server_cancel_handle: bool,
    pub supports_consistent_read_snapshot: bool,
}

/// Five-state capability matrix probed from a live database session and capped by `SupportTier` and `SafetyProfile`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityMatrix {
    #[serde(alias = "dialect")]
    pub engine_kind: EngineKind,
    pub server_version: String,
    #[serde(default)]
    pub parsed_version: Option<ServerVersion>,
    pub server_flavor: ServerFlavor,
    pub support_tier: SupportTier,
    /// Strictly equivalent to `support_tier == SupportTier::Tier1Verified`.
    pub baseline_verified: bool,
    #[serde(default)]
    pub features: EngineFeatureFlags,
    /// Structured user-facing degradation notices (empty on normal Tier 1 sessions).
    #[serde(default)]
    pub degraded_reasons: Vec<String>,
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
    /// Deterministic pure derivation of `CapabilityMatrix` from handshake probe results (`ADR-0014`).
    #[must_use]
    pub fn derive_from_probe(
        engine_kind: EngineKind,
        server_version: String,
        parsed_version: Option<ServerVersion>,
        account_context: String,
        safety_profile: SafetyProfile,
        server_read_only_enforced: bool,
        mut extra_degraded_reasons: Vec<String>,
    ) -> Self {
        let (support_tier, features, mut degraded_reasons) =
            probe_support_tier_and_features(engine_kind, parsed_version.as_ref());
        degraded_reasons.append(&mut extra_degraded_reasons);

        let server_flavor = parsed_version
            .as_ref()
            .map(|v| v.flavor.clone())
            .unwrap_or_else(|| ServerFlavor::Unknown(server_version.clone()));

        let tier3_reason = degraded_reasons.first().cloned().unwrap_or_else(|| {
            "当前服务端处于只读兜底模式（Tier 3），已禁用该管理写入能力。".to_owned()
        });

        let (mut row_edit, mut single_table_ddl, mut cross_env_compare, mut import_data) =
            match support_tier {
                SupportTier::Tier1Verified => (
                    CapabilityLevel::Verifiable,
                    CapabilityLevel::Executable,
                    CapabilityLevel::PlanOnly,
                    CapabilityLevel::Executable,
                ),
                SupportTier::Tier2CompatibleDegraded => {
                    let row_edit = if features.supports_row_level_for_update {
                        CapabilityLevel::Executable
                    } else {
                        CapabilityLevel::ReadOnly
                    };
                    (
                        row_edit,
                        CapabilityLevel::PlanOnly,
                        CapabilityLevel::PlanOnly,
                        CapabilityLevel::Executable,
                    )
                }
                SupportTier::Tier3ReadOnlyFallback => (
                    CapabilityLevel::ReadOnly,
                    CapabilityLevel::Unavailable {
                        reason: tier3_reason.clone(),
                    },
                    CapabilityLevel::Unavailable {
                        reason: tier3_reason.clone(),
                    },
                    CapabilityLevel::Unavailable {
                        reason: tier3_reason,
                    },
                ),
            };

        if server_read_only_enforced {
            let ro_reason = "当前数据库会话或服务端处于只读状态，已禁用写入与导入。".to_owned();
            row_edit = row_edit.cap_at(CapabilityLevel::ReadOnly);
            single_table_ddl = single_table_ddl.cap_at(CapabilityLevel::PlanOnly);
            import_data = import_data.cap_at(CapabilityLevel::Unavailable { reason: ro_reason });
        }

        // Preserve cross_env_compare upper bound (`PlanOnly`) in all modes.
        cross_env_compare = cross_env_compare.cap_at(CapabilityLevel::PlanOnly);

        // Analytical / OLAP engines explicitly disable cross-env compare (and Redshift disables import).
        if matches!(
            engine_kind,
            EngineKind::DuckDb | EngineKind::ClickHouse | EngineKind::Redshift
        ) {
            let reason = "分析型引擎在阶段二不支持跨环境结构比较与自动迁移。".to_owned();
            cross_env_compare = cross_env_compare.cap_at(CapabilityLevel::Unavailable { reason });
        }
        if engine_kind == EngineKind::Redshift {
            let reason =
                "Amazon Redshift 在阶段二不支持直连批量参数化写入导入（建议使用 COPY/S3）。"
                    .to_owned();
            import_data = import_data.cap_at(CapabilityLevel::Unavailable { reason });
        }

        let matrix = Self {
            engine_kind,
            server_version,
            parsed_version,
            server_flavor,
            support_tier,
            baseline_verified: support_tier == SupportTier::Tier1Verified,
            features,
            degraded_reasons,
            account_context,
            safety_profile,
            server_read_only_enforced,
            browse_data: CapabilityLevel::ReadOnly,
            execute_query: CapabilityLevel::Executable,
            row_edit,
            single_table_ddl,
            cross_env_compare,
            export_data: CapabilityLevel::Executable,
            import_data,
        };

        matrix.with_safety_profile_cap(safety_profile)
    }

    /// Applies client-side `SafetyProfile::ReadOnlyGuard` cap via lower-bound clamping.
    /// Never upgrades `Unavailable` to `PlanOnly` or `ReadOnly` (`plan-multi-engine-phase1.md §3.2.2`).
    #[must_use]
    pub fn with_safety_profile_cap(mut self, profile: SafetyProfile) -> Self {
        self.safety_profile = profile;
        if profile == SafetyProfile::ReadOnlyGuard {
            let reason =
                "安全护栏处于只读护栏（ReadOnlyGuard）档位，已禁用全部图形写、DDL 与导入入口。"
                    .to_owned();
            self.row_edit = self.row_edit.cap_at(CapabilityLevel::ReadOnly);
            self.single_table_ddl = self.single_table_ddl.cap_at(CapabilityLevel::PlanOnly);
            self.cross_env_compare = self.cross_env_compare.cap_at(CapabilityLevel::PlanOnly);
            self.import_data = self
                .import_data
                .cap_at(CapabilityLevel::Unavailable { reason });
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
    #[serde(default)]
    pub parsed_version: Option<ServerVersion>,
    #[serde(default)]
    pub server_flavor: Option<ServerFlavor>,
    #[serde(default)]
    pub support_tier: Option<SupportTier>,
    pub baseline_verified: bool,
    #[serde(default)]
    pub degraded_reasons: Vec<String>,
    pub tls_active: bool,
    pub session_tz: Option<String>,
    pub account_context: Option<String>,
    pub summary: String,
    pub next_action: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_server_version;

    #[test]
    fn tier3_unavailable_is_never_upgraded_by_read_only_guard() {
        let maria = parse_server_version(EngineKind::MySql, "11.4.4-MariaDB").expect("maria");
        let matrix = CapabilityMatrix::derive_from_probe(
            EngineKind::MySql,
            "11.4.4-MariaDB".to_owned(),
            Some(maria),
            "root@127.0.0.1".to_owned(),
            SafetyProfile::ReadOnlyGuard,
            true,
            Vec::new(),
        );
        assert_eq!(matrix.support_tier, SupportTier::Tier3ReadOnlyFallback);
        assert!(!matrix.baseline_verified);
        assert!(matches!(
            matrix.single_table_ddl,
            CapabilityLevel::Unavailable { .. }
        ));
        assert!(matches!(
            matrix.cross_env_compare,
            CapabilityLevel::Unavailable { .. }
        ));
        assert!(matches!(
            matrix.import_data,
            CapabilityLevel::Unavailable { .. }
        ));
        assert_eq!(matrix.row_edit, CapabilityLevel::ReadOnly);
        assert_eq!(matrix.execute_query, CapabilityLevel::Executable);
    }

    #[test]
    fn tier2_caps_single_table_ddl_to_plan_only_while_keeping_row_edit() {
        let v57 = parse_server_version(EngineKind::MySql, "5.7.44").expect("5.7");
        let matrix = CapabilityMatrix::derive_from_probe(
            EngineKind::MySql,
            "5.7.44".to_owned(),
            Some(v57),
            "dev@127.0.0.1".to_owned(),
            SafetyProfile::Standard,
            false,
            Vec::new(),
        );
        assert_eq!(matrix.support_tier, SupportTier::Tier2CompatibleDegraded);
        assert!(!matrix.baseline_verified);
        assert_eq!(matrix.row_edit, CapabilityLevel::Executable);
        assert_eq!(matrix.single_table_ddl, CapabilityLevel::PlanOnly);
        assert_eq!(matrix.cross_env_compare, CapabilityLevel::PlanOnly);
        assert_eq!(matrix.import_data, CapabilityLevel::Executable);
    }
}
