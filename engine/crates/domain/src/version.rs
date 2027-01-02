use serde::{Deserialize, Serialize};

use crate::{EngineFeatureFlags, EngineKind, ServerFlavor, SupportTier};

/// Structured semantic server version dynamically probed at handshake (`ADR-0014`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ServerVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    /// PostgreSQL raw integer version (`server_version_num`, e.g. `170002`); `None` for non-PG engines.
    pub numeric_code: Option<u32>,
    pub raw: String,
    pub flavor: ServerFlavor,
}

impl ServerVersion {
    /// Human-readable short version string, e.g. `"8.4.4"` or `"17.2"`.
    #[must_use]
    pub fn short_version(&self) -> String {
        match self.flavor {
            ServerFlavor::PostgresOfficial if self.major >= 10 && self.minor == 0 => {
                format!("{}.{}", self.major, self.patch)
            }
            _ => format!("{}.{}.{}", self.major, self.minor, self.patch),
        }
    }

    /// Concise display label combining flavor and short version, e.g. `"MySQL 8.4.4"` or `"PostgreSQL 17.2"`.
    #[must_use]
    pub fn display_summary(&self) -> String {
        format!("{} {}", self.flavor.display_label(), self.short_version())
    }
}

/// Parses a raw server version string according to `EngineKind` (`ADR-0014`, `ADR-0015`).
#[must_use]
pub fn parse_server_version(engine_kind: EngineKind, raw: &str) -> Option<ServerVersion> {
    match engine_kind {
        EngineKind::MySql | EngineKind::MariaDb => parse_mysql_server_version(raw),
        EngineKind::Postgres | EngineKind::CockroachDb | EngineKind::Redshift => {
            parse_postgres_server_version(None, raw, None)
        }
        EngineKind::Sqlite => parse_simple_semver(raw, ServerFlavor::Sqlite),
        EngineKind::DuckDb => parse_simple_semver(raw, ServerFlavor::DuckDb),
        EngineKind::LibSql => parse_simple_semver(raw, ServerFlavor::LibSql),
        EngineKind::ClickHouse => parse_simple_semver(raw, ServerFlavor::ClickHouse),
        EngineKind::Mssql => {
            let lower = raw.to_ascii_lowercase();
            let flavor = if lower.contains("azure") {
                ServerFlavor::AzureSql
            } else {
                ServerFlavor::SqlServer
            };
            parse_simple_semver(raw, flavor)
        }
    }
}

fn parse_simple_semver(raw: &str, flavor: ServerFlavor) -> Option<ServerVersion> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (major, minor, patch) = extract_semver_triplet(trimmed)?;
    Some(ServerVersion {
        major,
        minor,
        patch,
        numeric_code: None,
        raw: trimmed.to_owned(),
        flavor,
    })
}

/// Parses a MySQL / MariaDB / TiDB / SingleStore `VERSION()` string.
#[must_use]
pub fn parse_mysql_server_version(raw: &str) -> Option<ServerVersion> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let flavor = if lower.contains("mariadb") {
        ServerFlavor::MariaDb
    } else if lower.contains("tidb") {
        ServerFlavor::TiDb
    } else if lower.contains("singlestore") || lower.contains("memsql") {
        ServerFlavor::SingleStore
    } else {
        ServerFlavor::MySqlOfficial
    };

    // MariaDB often emits a replication compatibility prefix like `5.5.5-10.11.8-MariaDB`.
    let version_slice = if flavor == ServerFlavor::MariaDb {
        if let Some(rest) = trimmed.strip_prefix("5.5.5-") {
            rest
        } else {
            trimmed
        }
    } else {
        trimmed
    };

    let (major, minor, patch) = extract_semver_triplet(version_slice)?;
    Some(ServerVersion {
        major,
        minor,
        patch,
        numeric_code: None,
        raw: trimmed.to_owned(),
        flavor,
    })
}

/// Parses PostgreSQL or PG-wire derivative version from `server_version_num` and `version()` banner.
#[must_use]
pub fn parse_postgres_server_version(
    numeric_code: Option<u32>,
    version_banner: &str,
    short_version: Option<&str>,
) -> Option<ServerVersion> {
    let banner_trimmed = version_banner.trim();
    let short_trimmed = short_version.map(str::trim).filter(|s| !s.is_empty());
    let raw = if !banner_trimmed.is_empty() {
        banner_trimmed
    } else {
        short_trimmed?
    };

    let lower = raw.to_ascii_lowercase();
    let flavor = if lower.contains("cockroachdb") {
        ServerFlavor::CockroachDb
    } else if lower.contains("redshift") {
        ServerFlavor::AmazonRedshift
    } else if lower.contains("greenplum") {
        ServerFlavor::Greenplum
    } else {
        ServerFlavor::PostgresOfficial
    };

    if let Some(num) = numeric_code {
        let (major, minor, patch) = decode_pg_version_num(num);
        return Some(ServerVersion {
            major,
            minor,
            patch,
            numeric_code: Some(num),
            raw: raw.to_owned(),
            flavor,
        });
    }

    let source = short_trimmed.unwrap_or(raw);
    let token = extract_version_token(source)?;
    let parts: Vec<u32> = token
        .split('.')
        .filter_map(|p| p.parse::<u32>().ok())
        .collect();
    if parts.is_empty() {
        return None;
    }

    let major = parts[0];
    let (minor, patch, derived_num) = if major >= 10 {
        if parts.len() == 2 {
            // PostgreSQL 10+ uses `<major>.<patch>` (e.g. `17.2` -> major=17, minor=0, patch=2).
            let patch = parts[1];
            (
                0,
                patch,
                Some(major.saturating_mul(10_000).saturating_add(patch)),
            )
        } else if parts.len() >= 3 && flavor == ServerFlavor::PostgresOfficial && parts[1] == 0 {
            let patch = parts[2];
            (
                0,
                patch,
                Some(major.saturating_mul(10_000).saturating_add(patch)),
            )
        } else if parts.len() >= 3 {
            (parts[1], parts[2], None)
        } else {
            (0, 0, Some(major.saturating_mul(10_000)))
        }
    } else {
        let minor = parts.get(1).copied().unwrap_or(0);
        let patch = parts.get(2).copied().unwrap_or(0);
        let num = major
            .saturating_mul(10_000)
            .saturating_add(minor.saturating_mul(100))
            .saturating_add(patch);
        (minor, patch, Some(num))
    };

    Some(ServerVersion {
        major,
        minor,
        patch,
        numeric_code: derived_num,
        raw: raw.to_owned(),
        flavor,
    })
}

#[must_use]
pub fn decode_pg_version_num(num: u32) -> (u32, u32, u32) {
    if num >= 100_000 {
        let major = num / 10_000;
        let patch = num % 10_000;
        (major, 0, patch)
    } else {
        let major = num / 10_000;
        let minor = (num % 10_000) / 100;
        let patch = num % 100;
        (major, minor, patch)
    }
}

fn extract_version_token(raw: &str) -> Option<&str> {
    raw.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .find(|part| {
            !part.is_empty()
                && part.chars().next().is_some_and(|c| c.is_ascii_digit())
                && part.chars().any(|c| c.is_ascii_digit())
        })
}

fn extract_semver_triplet(raw: &str) -> Option<(u32, u32, u32)> {
    let token = extract_version_token(raw)?;
    let mut parts = token.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    let patch = parts
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    Some((major, minor, patch))
}

/// Deterministic derivation of `SupportTier`, `EngineFeatureFlags`, and structured degraded reasons
/// from `EngineKind` and parsed `ServerVersion` (`ADR-0014`, `ADR-0015`).
#[must_use]
pub fn probe_support_tier_and_features(
    engine_kind: EngineKind,
    version: Option<&ServerVersion>,
) -> (SupportTier, EngineFeatureFlags, Vec<String>) {
    match engine_kind {
        EngineKind::MySql => probe_mysql_tier_and_features(version),
        EngineKind::Postgres => probe_postgres_tier_and_features(version),
        EngineKind::MariaDb => probe_mariadb_tier_and_features(version),
        EngineKind::Sqlite => probe_sqlite_tier_and_features(version),
        EngineKind::DuckDb => probe_duckdb_tier_and_features(version),
        EngineKind::LibSql => probe_libsql_tier_and_features(version),
        EngineKind::CockroachDb => probe_cockroach_tier_and_features(version),
        EngineKind::Redshift => probe_redshift_tier_and_features(version),
        EngineKind::ClickHouse => probe_clickhouse_tier_and_features(version),
        EngineKind::Mssql => probe_mssql_tier_and_features(version),
    }
}

fn probe_mariadb_tier_and_features(
    version: Option<&ServerVersion>,
) -> (SupportTier, EngineFeatureFlags, Vec<String>) {
    let Some(v) = version else {
        return (
            SupportTier::Tier3ReadOnlyFallback,
            EngineFeatureFlags {
                supports_server_cancel_handle: true,
                ..EngineFeatureFlags::default()
            },
            vec!["未能解析 MariaDB 版本信息，已降级为只读兜底模式。".to_owned()],
        );
    };
    let triplet = (v.major, v.minor, v.patch);
    let features = EngineFeatureFlags {
        uses_schema_namespace: false,
        supports_row_level_for_update: true,
        supports_transactional_ddl: false,
        supports_check_constraints_catalog: triplet >= (10, 2, 1),
        supports_generated_columns: true,
        supports_virtual_generated_columns: true,
        supports_expression_indexes: false,
        supports_invisible_indexes: false,
        supports_include_indexes: false,
        supports_identity_columns: false,
        supports_rls_metadata: false,
        supports_server_cancel_handle: true,
        supports_consistent_read_snapshot: true,
    };
    if matches!((v.major, v.minor), (10, 11) | (11, 4)) {
        (SupportTier::Tier1Verified, features, Vec::new())
    } else if triplet >= (10, 6, 0) {
        (
            SupportTier::Tier2CompatibleDegraded,
            features,
            vec![format!(
                "MariaDB {} 处于兼容降级模式（Tier 2）：单表 DDL 封顶为仅计划，行编辑与导出导入可用。",
                v.short_version()
            )],
        )
    } else {
        (
            SupportTier::Tier3ReadOnlyFallback,
            EngineFeatureFlags {
                supports_server_cancel_handle: true,
                ..EngineFeatureFlags::default()
            },
            vec![format!(
                "MariaDB {} 低于受支持可写基线（10.6+），已降级为只读兜底模式。",
                v.short_version()
            )],
        )
    }
}

fn probe_sqlite_tier_and_features(
    version: Option<&ServerVersion>,
) -> (SupportTier, EngineFeatureFlags, Vec<String>) {
    let features = EngineFeatureFlags {
        uses_schema_namespace: false,
        supports_row_level_for_update: true,
        supports_transactional_ddl: true,
        supports_check_constraints_catalog: false,
        supports_generated_columns: true,
        supports_virtual_generated_columns: true,
        supports_expression_indexes: true,
        supports_invisible_indexes: false,
        supports_include_indexes: false,
        supports_identity_columns: false,
        supports_rls_metadata: false,
        supports_server_cancel_handle: true,
        supports_consistent_read_snapshot: true,
    };
    if version.is_some_and(|v| (v.major, v.minor) >= (3, 35)) {
        (SupportTier::Tier1Verified, features, Vec::new())
    } else {
        (
            SupportTier::Tier2CompatibleDegraded,
            features,
            vec!["SQLite 运行时版本低于 3.35，单表 DDL 封顶为仅计划模式。".to_owned()],
        )
    }
}

fn probe_duckdb_tier_and_features(
    _version: Option<&ServerVersion>,
) -> (SupportTier, EngineFeatureFlags, Vec<String>) {
    (
        SupportTier::Tier2CompatibleDegraded,
        EngineFeatureFlags {
            uses_schema_namespace: true,
            supports_row_level_for_update: false,
            supports_transactional_ddl: true,
            supports_server_cancel_handle: true,
            supports_consistent_read_snapshot: true,
            ..EngineFeatureFlags::default()
        },
        vec!["DuckDB 为分析型列存引擎（OLAP）：默认禁用图形行编辑（ReadOnly），单表 DDL 封顶为仅计划。".to_owned()],
    )
}

fn probe_libsql_tier_and_features(
    _version: Option<&ServerVersion>,
) -> (SupportTier, EngineFeatureFlags, Vec<String>) {
    (
        SupportTier::Tier2CompatibleDegraded,
        EngineFeatureFlags {
            uses_schema_namespace: false,
            supports_row_level_for_update: false,
            supports_transactional_ddl: true,
            supports_generated_columns: true,
            supports_virtual_generated_columns: true,
            supports_server_cancel_handle: true,
            supports_consistent_read_snapshot: false,
            ..EngineFeatureFlags::default()
        },
        vec!["LibSQL / Turso 处于兼容模式（Tier 2）：远端 HTTP 通道不支持交互式锁复核，图形行编辑默认只读，单表 DDL 封顶为仅计划。".to_owned()],
    )
}

fn probe_cockroach_tier_and_features(
    version: Option<&ServerVersion>,
) -> (SupportTier, EngineFeatureFlags, Vec<String>) {
    let label = version
        .map(ServerVersion::short_version)
        .unwrap_or_else(|| "unknown".to_owned());
    (
        SupportTier::Tier2CompatibleDegraded,
        EngineFeatureFlags {
            uses_schema_namespace: true,
            supports_row_level_for_update: true,
            supports_transactional_ddl: false,
            supports_check_constraints_catalog: true,
            supports_generated_columns: true,
            supports_virtual_generated_columns: true,
            supports_expression_indexes: true,
            supports_invisible_indexes: false,
            supports_include_indexes: true,
            supports_identity_columns: false,
            supports_rls_metadata: false,
            supports_server_cancel_handle: true,
            supports_consistent_read_snapshot: true,
        },
        vec![format!(
            "CockroachDB {label} 处于兼容降级模式（Tier 2）：支持受控行编辑（遇 SQLSTATE 40001 请手动重试），单表 DDL 与结构比较封顶为仅计划。"
        )],
    )
}

fn probe_redshift_tier_and_features(
    _version: Option<&ServerVersion>,
) -> (SupportTier, EngineFeatureFlags, Vec<String>) {
    (
        SupportTier::Tier2CompatibleDegraded,
        EngineFeatureFlags {
            uses_schema_namespace: true,
            supports_row_level_for_update: false,
            supports_transactional_ddl: true,
            supports_server_cancel_handle: true,
            supports_consistent_read_snapshot: false,
            ..EngineFeatureFlags::default()
        },
        vec!["Amazon Redshift 为云端分析数仓：行编辑固定只读（无行级 FOR UPDATE 锁），单表 DDL 封顶为仅计划，跨环境比较与导入不可用。".to_owned()],
    )
}

fn probe_clickhouse_tier_and_features(
    _version: Option<&ServerVersion>,
) -> (SupportTier, EngineFeatureFlags, Vec<String>) {
    (
        SupportTier::Tier2CompatibleDegraded,
        EngineFeatureFlags {
            uses_schema_namespace: false,
            supports_row_level_for_update: false,
            supports_transactional_ddl: false,
            supports_server_cancel_handle: true,
            supports_consistent_read_snapshot: false,
            ..EngineFeatureFlags::default()
        },
        vec!["ClickHouse 为 OLAP 列式分析引擎：行编辑固定只读（禁止隐式下发 ALTER UPDATE mutation），单表 DDL 封顶为仅计划。".to_owned()],
    )
}

fn probe_mssql_tier_and_features(
    version: Option<&ServerVersion>,
) -> (SupportTier, EngineFeatureFlags, Vec<String>) {
    let features = EngineFeatureFlags {
        uses_schema_namespace: true,
        supports_row_level_for_update: true,
        supports_transactional_ddl: true,
        supports_check_constraints_catalog: true,
        supports_generated_columns: true,
        supports_virtual_generated_columns: true,
        supports_expression_indexes: false,
        supports_invisible_indexes: false,
        supports_include_indexes: true,
        supports_identity_columns: true,
        supports_rls_metadata: false,
        supports_server_cancel_handle: true,
        supports_consistent_read_snapshot: true,
    };
    if let Some(v) = version
        && v.flavor == ServerFlavor::SqlServer
        && v.major >= 15
    {
        (SupportTier::Tier1Verified, features, Vec::new())
    } else {
        (
            SupportTier::Tier2CompatibleDegraded,
            features,
            vec!["SQL Server / Azure SQL 处于兼容模式（Tier 2）：支持 WITH (UPDLOCK, ROWLOCK) 行级并发复核，单表 DDL 封顶为仅计划。".to_owned()],
        )
    }
}

fn probe_mysql_tier_and_features(
    version: Option<&ServerVersion>,
) -> (SupportTier, EngineFeatureFlags, Vec<String>) {
    let Some(v) = version else {
        return (
            SupportTier::Tier3ReadOnlyFallback,
            EngineFeatureFlags {
                supports_server_cancel_handle: true,
                ..EngineFeatureFlags::default()
            },
            vec![
                "未能解析服务端版本字符串，已降级为只读兜底模式（禁用图形写入、单表 DDL、结构比较与导入）。"
                    .to_owned(),
            ],
        );
    };

    if v.flavor != ServerFlavor::MySqlOfficial {
        return (
            SupportTier::Tier3ReadOnlyFallback,
            EngineFeatureFlags {
                supports_server_cancel_handle: true,
                ..EngineFeatureFlags::default()
            },
            vec![format!(
                "检测到同协议变体 {}（{}），当前版本尚未启用该变体专属适配器，已降级为只读兜底模式（查询、浏览与导出可用；图形写入、单表 DDL、结构比较与导入已禁用）。",
                v.flavor.display_label(),
                v.short_version()
            )],
        );
    }

    let triplet = (v.major, v.minor, v.patch);
    match (v.major, v.minor) {
        (8, 0) | (8, 4) => (
            SupportTier::Tier1Verified,
            EngineFeatureFlags {
                uses_schema_namespace: false,
                supports_row_level_for_update: true,
                supports_transactional_ddl: false,
                supports_check_constraints_catalog: triplet >= (8, 0, 16),
                supports_generated_columns: true,
                supports_virtual_generated_columns: true,
                supports_expression_indexes: triplet >= (8, 0, 13),
                supports_invisible_indexes: true,
                supports_include_indexes: false,
                supports_identity_columns: false,
                supports_rls_metadata: false,
                supports_server_cancel_handle: true,
                supports_consistent_read_snapshot: true,
            },
            Vec::new(),
        ),
        (5, 7) => (
            SupportTier::Tier2CompatibleDegraded,
            EngineFeatureFlags {
                uses_schema_namespace: false,
                supports_row_level_for_update: true,
                supports_transactional_ddl: false,
                supports_check_constraints_catalog: false,
                supports_generated_columns: triplet >= (5, 7, 6),
                supports_virtual_generated_columns: triplet >= (5, 7, 6),
                supports_expression_indexes: false,
                supports_invisible_indexes: false,
                supports_include_indexes: false,
                supports_identity_columns: false,
                supports_rls_metadata: false,
                supports_server_cancel_handle: true,
                supports_consistent_read_snapshot: true,
            },
            vec![
                format!(
                    "MySQL {} 处于兼容降级模式（Tier 2）：单表 DDL 封顶为仅计划（可设计预览不可直执）；行编辑与参数化导入可用。",
                    v.short_version()
                ),
                "MySQL 5.7 服务端缺少 CHECK_CONSTRAINTS、表达式索引与隐藏索引目录视图，相关对象将在结构快照中记入未覆盖清单。"
                    .to_owned(),
            ],
        ),
        (9, _) => (
            SupportTier::Tier2CompatibleDegraded,
            EngineFeatureFlags {
                uses_schema_namespace: false,
                supports_row_level_for_update: true,
                supports_transactional_ddl: false,
                supports_check_constraints_catalog: true,
                supports_generated_columns: true,
                supports_virtual_generated_columns: true,
                supports_expression_indexes: true,
                supports_invisible_indexes: true,
                supports_include_indexes: false,
                supports_identity_columns: false,
                supports_rls_metadata: false,
                supports_server_cancel_handle: true,
                supports_consistent_read_snapshot: true,
            },
            vec![format!(
                "MySQL {} 为非基线前瞻版本，处于兼容降级模式（Tier 2）：单表 DDL 封顶为仅计划；查询、浏览、受控行编辑与导入导出可用。",
                v.short_version()
            )],
        ),
        _ => (
            SupportTier::Tier3ReadOnlyFallback,
            EngineFeatureFlags {
                supports_server_cancel_handle: true,
                ..EngineFeatureFlags::default()
            },
            vec![format!(
                "MySQL {} 超出受支持可写版本范围（5.7 / 8.0 / 8.4 / 9.x），已降级为只读兜底模式（禁用图形写入、单表 DDL、结构比较与导入）。",
                v.short_version()
            )],
        ),
    }
}

fn probe_postgres_tier_and_features(
    version: Option<&ServerVersion>,
) -> (SupportTier, EngineFeatureFlags, Vec<String>) {
    let Some(v) = version else {
        return (
            SupportTier::Tier3ReadOnlyFallback,
            EngineFeatureFlags {
                uses_schema_namespace: true,
                supports_transactional_ddl: true,
                supports_server_cancel_handle: true,
                ..EngineFeatureFlags::default()
            },
            vec![
                "未能解析 PostgreSQL 服务端版本信息，已降级为只读兜底模式（目录内省回退标准 information_schema，禁用图形写入、DDL、结构比较与导入）。"
                    .to_owned(),
            ],
        );
    };

    if v.flavor != ServerFlavor::PostgresOfficial {
        return (
            SupportTier::Tier3ReadOnlyFallback,
            EngineFeatureFlags {
                uses_schema_namespace: true,
                supports_transactional_ddl: true,
                supports_server_cancel_handle: true,
                ..EngineFeatureFlags::default()
            },
            vec![format!(
                "检测到 PostgreSQL 协议衍生库 {}（{}），当前版本尚未启用该变体专属目录适配器，已降级为只读兜底模式（目录内省回退 information_schema；禁用图形写入、DDL、结构比较与导入）。",
                v.flavor.display_label(),
                v.short_version()
            )],
        );
    }

    let num = v.numeric_code.unwrap_or_else(|| {
        if v.major >= 10 {
            v.major.saturating_mul(10_000).saturating_add(v.patch)
        } else {
            v.major
                .saturating_mul(10_000)
                .saturating_add(v.minor.saturating_mul(100))
                .saturating_add(v.patch)
        }
    });

    if (140_000..180_000).contains(&num) {
        (
            SupportTier::Tier1Verified,
            EngineFeatureFlags {
                uses_schema_namespace: true,
                supports_row_level_for_update: true,
                supports_transactional_ddl: true,
                supports_check_constraints_catalog: true,
                supports_generated_columns: true,
                supports_virtual_generated_columns: false,
                supports_expression_indexes: true,
                supports_invisible_indexes: false,
                supports_include_indexes: true,
                supports_identity_columns: true,
                supports_rls_metadata: true,
                supports_server_cancel_handle: true,
                supports_consistent_read_snapshot: true,
            },
            Vec::new(),
        )
    } else if (120_000..140_000).contains(&num) {
        (
            SupportTier::Tier2CompatibleDegraded,
            EngineFeatureFlags {
                uses_schema_namespace: true,
                supports_row_level_for_update: true,
                supports_transactional_ddl: true,
                supports_check_constraints_catalog: true,
                supports_generated_columns: true,
                supports_virtual_generated_columns: false,
                supports_expression_indexes: true,
                supports_invisible_indexes: false,
                supports_include_indexes: true,
                supports_identity_columns: true,
                supports_rls_metadata: true,
                supports_server_cancel_handle: true,
                supports_consistent_read_snapshot: true,
            },
            vec![format!(
                "PostgreSQL {} 非 Tier 1 固定基线（14–17），处于兼容降级模式（Tier 2）：单表 DDL 封顶为仅计划；查询、浏览、受控行编辑与导入导出可用。",
                v.short_version()
            )],
        )
    } else if num >= 180_000 {
        (
            SupportTier::Tier2CompatibleDegraded,
            EngineFeatureFlags {
                uses_schema_namespace: true,
                supports_row_level_for_update: true,
                supports_transactional_ddl: true,
                supports_check_constraints_catalog: true,
                supports_generated_columns: true,
                supports_virtual_generated_columns: true,
                supports_expression_indexes: true,
                supports_invisible_indexes: false,
                supports_include_indexes: true,
                supports_identity_columns: true,
                supports_rls_metadata: true,
                supports_server_cancel_handle: true,
                supports_consistent_read_snapshot: true,
            },
            vec![format!(
                "PostgreSQL {} 为前瞻版本，处于兼容降级模式（Tier 2）：单表 DDL 封顶为仅计划；虚拟生成列将自动识别为只读不可覆盖。",
                v.short_version()
            )],
        )
    } else if (100_000..120_000).contains(&num) {
        (
            SupportTier::Tier3ReadOnlyFallback,
            EngineFeatureFlags {
                uses_schema_namespace: true,
                supports_row_level_for_update: false,
                supports_transactional_ddl: true,
                supports_check_constraints_catalog: true,
                supports_generated_columns: false,
                supports_virtual_generated_columns: false,
                supports_expression_indexes: true,
                supports_invisible_indexes: false,
                supports_include_indexes: num >= 110_000,
                supports_identity_columns: true,
                supports_rls_metadata: true,
                supports_server_cancel_handle: true,
                supports_consistent_read_snapshot: true,
            },
            vec![format!(
                "PostgreSQL {} 低于最低可写版本基线（12+），已降级为只读兜底模式（禁用图形写入、单表 DDL、结构比较与导入）。",
                v.short_version()
            )],
        )
    } else {
        (
            SupportTier::Tier3ReadOnlyFallback,
            EngineFeatureFlags {
                uses_schema_namespace: true,
                supports_row_level_for_update: false,
                supports_transactional_ddl: true,
                supports_check_constraints_catalog: false,
                supports_generated_columns: false,
                supports_virtual_generated_columns: false,
                supports_expression_indexes: false,
                supports_invisible_indexes: false,
                supports_include_indexes: false,
                supports_identity_columns: false,
                supports_rls_metadata: num >= 90_500,
                supports_server_cancel_handle: true,
                supports_consistent_read_snapshot: false,
            },
            vec![format!(
                "PostgreSQL {} 低于 10.0，已降级为只读兜底模式（目录内省回退兼容查询，禁用图形写入、DDL、结构比较与导入）。",
                v.short_version()
            )],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mysql_official_versions_and_variants() {
        let v84 = parse_server_version(EngineKind::MySql, "8.4.4-commercial").expect("8.4.4");
        assert_eq!((v84.major, v84.minor, v84.patch), (8, 4, 4));
        assert_eq!(v84.flavor, ServerFlavor::MySqlOfficial);

        let v80 =
            parse_server_version(EngineKind::MySql, "8.0.40-0ubuntu0.22.04.1").expect("8.0.40");
        assert_eq!((v80.major, v80.minor, v80.patch), (8, 0, 40));
        assert_eq!(v80.flavor, ServerFlavor::MySqlOfficial);

        let v57 = parse_server_version(EngineKind::MySql, "5.7.44-log").expect("5.7.44");
        assert_eq!((v57.major, v57.minor, v57.patch), (5, 7, 44));
        assert_eq!(v57.flavor, ServerFlavor::MySqlOfficial);

        let v91 = parse_server_version(EngineKind::MySql, "9.1.0").expect("9.1.0");
        assert_eq!((v91.major, v91.minor, v91.patch), (9, 1, 0));
        assert_eq!(v91.flavor, ServerFlavor::MySqlOfficial);

        let maria1 =
            parse_server_version(EngineKind::MySql, "11.4.4-MariaDB-ubu2404").expect("mariadb 11");
        assert_eq!((maria1.major, maria1.minor, maria1.patch), (11, 4, 4));
        assert_eq!(maria1.flavor, ServerFlavor::MariaDb);

        // Critical: MariaDB `5.5.5-10.11.8-MariaDB` replication prefix must be skipped.
        let maria2 =
            parse_server_version(EngineKind::MySql, "5.5.5-10.11.8-MariaDB").expect("mariadb 10");
        assert_eq!((maria2.major, maria2.minor, maria2.patch), (10, 11, 8));
        assert_eq!(maria2.flavor, ServerFlavor::MariaDb);

        let tidb = parse_server_version(EngineKind::MySql, "8.0.11-TiDB-v8.1.0").expect("tidb");
        assert_eq!((tidb.major, tidb.minor, tidb.patch), (8, 0, 11));
        assert_eq!(tidb.flavor, ServerFlavor::TiDb);
    }

    #[test]
    fn parses_postgres_numeric_and_banner_versions() {
        let pg17 = parse_postgres_server_version(
            Some(170_002),
            "PostgreSQL 17.2 (Debian 17.2-1.pgdg120+1)",
            Some("17.2"),
        )
        .expect("pg17");
        assert_eq!((pg17.major, pg17.minor, pg17.patch), (17, 0, 2));
        assert_eq!(pg17.numeric_code, Some(170_002));
        assert_eq!(pg17.flavor, ServerFlavor::PostgresOfficial);
        assert_eq!(pg17.short_version(), "17.2");

        let pg12 = parse_postgres_server_version(Some(120_020), "PostgreSQL 12.20", Some("12.20"))
            .expect("pg12");
        assert_eq!((pg12.major, pg12.minor, pg12.patch), (12, 0, 20));
        assert_eq!(pg12.flavor, ServerFlavor::PostgresOfficial);

        let pg18 = parse_postgres_server_version(Some(180_000), "PostgreSQL 18.0", Some("18.0"))
            .expect("pg18");
        assert_eq!((pg18.major, pg18.minor, pg18.patch), (18, 0, 0));
        let (tier18, flags18, reasons18) =
            probe_support_tier_and_features(EngineKind::Postgres, Some(&pg18));
        assert_eq!(tier18, SupportTier::Tier2CompatibleDegraded);
        assert!(flags18.supports_virtual_generated_columns);
        assert!(!reasons18.is_empty());

        let crdb = parse_postgres_server_version(
            Some(130_000),
            "CockroachDB CCL v24.1.0 (x86_64-pc-linux-gnu)",
            None,
        )
        .expect("crdb");
        assert_eq!(crdb.flavor, ServerFlavor::CockroachDb);
        let (tier_crdb, flags_crdb, _) =
            probe_support_tier_and_features(EngineKind::Postgres, Some(&crdb));
        assert_eq!(tier_crdb, SupportTier::Tier3ReadOnlyFallback);
        assert!(!flags_crdb.supports_generated_columns);

        let pg96 =
            parse_postgres_server_version(Some(90_624), "PostgreSQL 9.6.24", None).expect("pg96");
        assert_eq!((pg96.major, pg96.minor, pg96.patch), (9, 6, 24));
        let (tier96, flags96, _) =
            probe_support_tier_and_features(EngineKind::Postgres, Some(&pg96));
        assert_eq!(tier96, SupportTier::Tier3ReadOnlyFallback);
        assert!(flags96.supports_rls_metadata);
        assert!(!flags96.supports_identity_columns);
    }

    #[test]
    fn probes_mysql_tiers_and_feature_flags_accurately() {
        let v84 = parse_server_version(EngineKind::MySql, "8.4.4").expect("8.4.4");
        let (t84, f84, r84) = probe_support_tier_and_features(EngineKind::MySql, Some(&v84));
        assert_eq!(t84, SupportTier::Tier1Verified);
        assert!(f84.supports_check_constraints_catalog);
        assert!(f84.supports_expression_indexes);
        assert!(f84.supports_invisible_indexes);
        assert!(r84.is_empty());

        let v57 = parse_server_version(EngineKind::MySql, "5.7.44").expect("5.7.44");
        let (t57, f57, r57) = probe_support_tier_and_features(EngineKind::MySql, Some(&v57));
        assert_eq!(t57, SupportTier::Tier2CompatibleDegraded);
        assert!(!f57.supports_check_constraints_catalog);
        assert!(!f57.supports_expression_indexes);
        assert!(!f57.supports_invisible_indexes);
        assert!(f57.supports_generated_columns);
        assert!(!r57.is_empty());

        let maria = parse_server_version(EngineKind::MySql, "11.4.4-MariaDB").expect("mariadb");
        let (tm, fm, rm) = probe_support_tier_and_features(EngineKind::MySql, Some(&maria));
        assert_eq!(tm, SupportTier::Tier3ReadOnlyFallback);
        assert!(!fm.supports_row_level_for_update);
        assert!(!rm.is_empty());
    }
}
