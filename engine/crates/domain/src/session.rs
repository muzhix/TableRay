use serde::{Deserialize, Serialize};

use crate::{EndpointKind, EngineCategory, EngineError, EngineKind, SessionGeneration};

/// Physical session isolation role per blueprint §5.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SessionPurpose {
    Browse,
    Query,
    Metadata,
    Apply,
    Control,
}

/// Four-state server transaction tracker (explicitly capturing PostgreSQL aborted state).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TransactionState {
    AutoCommit,
    InTransaction,
    InTransactionAborted,
    Unknown,
}

/// Query execution lifecycle state machine per blueprint §5.2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RunState {
    Queued,
    Running,
    Streaming,
    Completed,
    Truncated,
    Failed,
    CancelRequested,
    Cancelled,
    UnknownAfterDisconnect,
}

/// Pull-model incremental run event (ADR-0003) tagged with `(session_gen, run_id, seq)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunEvent {
    pub session_gen: SessionGeneration,
    pub run_id: u64,
    pub seq: u64,
    pub state: RunState,
    pub rows_read: u64,
    pub message: Option<String>,
}

/// Static descriptor registered by each compile-time database driver crate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriverDescriptor {
    #[serde(alias = "dialect")]
    pub engine_kind: EngineKind,
    pub driver_crate: String,
    pub target_server_baseline: String,
    pub default_port: u16,
    pub uses_schema_namespace: bool,
    pub default_schema_name: Option<String>,
    pub requires_reconnect_on_database_switch: bool,
}

/// Complete engine catalog metadata driving the two-step New Connection picker (`ADR-0015`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineCatalogEntry {
    pub engine_kind: EngineKind,
    pub display_name: String,
    pub short_label: String,
    pub category: EngineCategory,
    pub supported_endpoints: Vec<EndpointKind>,
    pub default_endpoint: EndpointKind,
    pub default_port: Option<u16>,
    pub uses_schema_namespace: bool,
    pub default_schema_name: Option<String>,
    pub requires_reconnect_on_database_switch: bool,
    pub supports_timezone_policy: bool,
    pub is_analytical_read_only_first: bool,
    pub target_server_baseline: String,
    pub capability_summary: String,
    pub search_aliases: Vec<String>,
    pub uri_schemes: Vec<String>,
    pub is_compiled_enabled: bool,
    pub unavailable_hint: Option<String>,
}

/// Builds the full deterministic engine catalog merged with the currently compiled/registered drivers.
#[must_use]
pub fn build_engine_catalog(registered_drivers: &[DriverDescriptor]) -> Vec<EngineCatalogEntry> {
    EngineKind::ALL
        .iter()
        .map(|&kind| {
            let compiled = registered_drivers.iter().find(|d| d.engine_kind == kind);
            let is_compiled_enabled = compiled.is_some();
            let mut entry = static_catalog_template(kind, is_compiled_enabled);
            if let Some(desc) = compiled {
                entry.target_server_baseline = desc.target_server_baseline.clone();
                entry.uses_schema_namespace = desc.uses_schema_namespace;
                entry.default_schema_name = desc.default_schema_name.clone();
                entry.requires_reconnect_on_database_switch =
                    desc.requires_reconnect_on_database_switch;
                if desc.default_port > 0 {
                    entry.default_port = Some(desc.default_port);
                }
            }
            entry
        })
        .collect()
}

fn static_catalog_template(kind: EngineKind, is_compiled_enabled: bool) -> EngineCatalogEntry {
    let hint = |feature: &str| {
        if is_compiled_enabled {
            None
        } else {
            Some(format!("当前构建未启用 `{feature}` 驱动特性"))
        }
    };
    let s = |vals: &[&str]| vals.iter().map(|v| (*v).to_owned()).collect::<Vec<_>>();

    match kind {
        EngineKind::MySql => EngineCatalogEntry {
            engine_kind: kind,
            display_name: "MySQL".to_owned(),
            short_label: "MySQL".to_owned(),
            category: EngineCategory::Relational,
            supported_endpoints: vec![EndpointKind::Tcp],
            default_endpoint: EndpointKind::Tcp,
            default_port: Some(3306),
            uses_schema_namespace: false,
            default_schema_name: None,
            requires_reconnect_on_database_switch: false,
            supports_timezone_policy: true,
            is_analytical_read_only_first: false,
            target_server_baseline: "MySQL 8.0 / 8.4（兼容 5.7 / 9.x）".to_owned(),
            capability_summary: "TCP 网络连接 · 支持行级编辑、单表结构设计与跨环境比较".to_owned(),
            search_aliases: s(&["mysql", "my", "innodb", "5.7", "8.0", "8.4"]),
            uri_schemes: s(&["mysql"]),
            is_compiled_enabled,
            unavailable_hint: hint("engine-mysql"),
        },
        EngineKind::Postgres => EngineCatalogEntry {
            engine_kind: kind,
            display_name: "PostgreSQL".to_owned(),
            short_label: "PG".to_owned(),
            category: EngineCategory::Relational,
            supported_endpoints: vec![EndpointKind::Tcp],
            default_endpoint: EndpointKind::Tcp,
            default_port: Some(5432),
            uses_schema_namespace: true,
            default_schema_name: Some("public".to_owned()),
            requires_reconnect_on_database_switch: true,
            supports_timezone_policy: true,
            is_analytical_read_only_first: false,
            target_server_baseline: "PostgreSQL 14–17（兼容 12–18）".to_owned(),
            capability_summary: "TCP 网络连接 · 支持 Schema 命名空间、行级编辑与跨环境比较"
                .to_owned(),
            search_aliases: s(&["postgres", "postgresql", "pg", "pgsql"]),
            uri_schemes: s(&["postgres", "postgresql"]),
            is_compiled_enabled,
            unavailable_hint: hint("engine-postgres"),
        },
        EngineKind::MariaDb => EngineCatalogEntry {
            engine_kind: kind,
            display_name: "MariaDB".to_owned(),
            short_label: "MariaDB".to_owned(),
            category: EngineCategory::Relational,
            supported_endpoints: vec![EndpointKind::Tcp],
            default_endpoint: EndpointKind::Tcp,
            default_port: Some(3306),
            uses_schema_namespace: false,
            default_schema_name: None,
            requires_reconnect_on_database_switch: false,
            supports_timezone_policy: true,
            is_analytical_read_only_first: false,
            target_server_baseline: "MariaDB 10.11 / 11.4（兼容 10.6+）".to_owned(),
            capability_summary: "TCP 网络连接 · 复用 MySQL 协议并适配 MariaDB 目录与类型"
                .to_owned(),
            search_aliases: s(&["mariadb", "maria", "mysql"]),
            uri_schemes: s(&["mariadb"]),
            is_compiled_enabled,
            unavailable_hint: hint("engine-mysql"),
        },
        EngineKind::Mssql => EngineCatalogEntry {
            engine_kind: kind,
            display_name: "SQL Server".to_owned(),
            short_label: "MSSQL".to_owned(),
            category: EngineCategory::Relational,
            supported_endpoints: vec![EndpointKind::Tcp],
            default_endpoint: EndpointKind::Tcp,
            default_port: Some(1433),
            uses_schema_namespace: true,
            default_schema_name: Some("dbo".to_owned()),
            requires_reconnect_on_database_switch: false,
            supports_timezone_policy: false,
            is_analytical_read_only_first: false,
            target_server_baseline: "SQL Server 2019 / 2022（兼容 2017 / Azure SQL）".to_owned(),
            capability_summary: "TDS 网络连接 · 支持 dbo Schema 命名空间与行级锁定复核".to_owned(),
            search_aliases: s(&["mssql", "sqlserver", "sql server", "ms", "tds", "azure"]),
            uri_schemes: s(&["mssql", "sqlserver"]),
            is_compiled_enabled,
            unavailable_hint: hint("engine-mssql"),
        },
        EngineKind::CockroachDb => EngineCatalogEntry {
            engine_kind: kind,
            display_name: "CockroachDB".to_owned(),
            short_label: "CRDB".to_owned(),
            category: EngineCategory::Relational,
            supported_endpoints: vec![EndpointKind::Tcp],
            default_endpoint: EndpointKind::Tcp,
            default_port: Some(26257),
            uses_schema_namespace: true,
            default_schema_name: Some("public".to_owned()),
            requires_reconnect_on_database_switch: true,
            supports_timezone_policy: true,
            is_analytical_read_only_first: false,
            target_server_baseline: "CockroachDB 23.x / 24.x".to_owned(),
            capability_summary: "PG 线协议 · 支持分布式行级编辑与 40001 冲突分类提示".to_owned(),
            search_aliases: s(&["cockroachdb", "cockroach", "crdb", "pg"]),
            uri_schemes: s(&["cockroachdb"]),
            is_compiled_enabled,
            unavailable_hint: hint("engine-postgres"),
        },
        EngineKind::Sqlite => EngineCatalogEntry {
            engine_kind: kind,
            display_name: "SQLite".to_owned(),
            short_label: "SQLite".to_owned(),
            category: EngineCategory::Embedded,
            supported_endpoints: vec![EndpointKind::LocalFile],
            default_endpoint: EndpointKind::LocalFile,
            default_port: None,
            uses_schema_namespace: false,
            default_schema_name: None,
            requires_reconnect_on_database_switch: false,
            supports_timezone_policy: false,
            is_analytical_read_only_first: false,
            target_server_baseline: "SQLite 3（内置 bundled）".to_owned(),
            capability_summary: "本地文件直连 · 支持主键行级编辑、原生中断取消与只读打开"
                .to_owned(),
            search_aliases: s(&["sqlite", "sqlite3", "lite", "db", "local", "file"]),
            uri_schemes: s(&["sqlite", "sqlite3", "file"]),
            is_compiled_enabled,
            unavailable_hint: hint("engine-sqlite"),
        },
        EngineKind::DuckDb => EngineCatalogEntry {
            engine_kind: kind,
            display_name: "DuckDB".to_owned(),
            short_label: "DuckDB".to_owned(),
            category: EngineCategory::Embedded,
            supported_endpoints: vec![EndpointKind::LocalFile],
            default_endpoint: EndpointKind::LocalFile,
            default_port: None,
            uses_schema_namespace: true,
            default_schema_name: Some("main".to_owned()),
            requires_reconnect_on_database_switch: false,
            supports_timezone_policy: false,
            is_analytical_read_only_first: true,
            target_server_baseline: "DuckDB 1.x（OLAP 列存）".to_owned(),
            capability_summary: "本地文件列存分析 · 默认分析只读优先，保留高精度数值与嵌套类型"
                .to_owned(),
            search_aliases: s(&["duckdb", "duck", "olap", "parquet", "local"]),
            uri_schemes: s(&["duckdb"]),
            is_compiled_enabled,
            unavailable_hint: hint("engine-duckdb"),
        },
        EngineKind::LibSql => EngineCatalogEntry {
            engine_kind: kind,
            display_name: "LibSQL".to_owned(),
            short_label: "LibSQL".to_owned(),
            category: EngineCategory::Embedded,
            supported_endpoints: vec![EndpointKind::LocalFile, EndpointKind::CloudHttp],
            default_endpoint: EndpointKind::LocalFile,
            default_port: None,
            uses_schema_namespace: false,
            default_schema_name: None,
            requires_reconnect_on_database_switch: false,
            supports_timezone_policy: false,
            is_analytical_read_only_first: false,
            target_server_baseline: "LibSQL / Turso Hrana".to_owned(),
            capability_summary: "支持本地文件与 Turso 云端 HTTP 双模式 · SQLite 兼容方言"
                .to_owned(),
            search_aliases: s(&["libsql", "turso", "sqld", "hrana", "sqlite"]),
            uri_schemes: s(&["libsql"]),
            is_compiled_enabled,
            unavailable_hint: hint("engine-libsql"),
        },
        EngineKind::ClickHouse => EngineCatalogEntry {
            engine_kind: kind,
            display_name: "ClickHouse".to_owned(),
            short_label: "CH".to_owned(),
            category: EngineCategory::Analytical,
            supported_endpoints: vec![EndpointKind::CloudHttp],
            default_endpoint: EndpointKind::CloudHttp,
            default_port: Some(8443),
            uses_schema_namespace: false,
            default_schema_name: None,
            requires_reconnect_on_database_switch: false,
            supports_timezone_policy: false,
            is_analytical_read_only_first: true,
            target_server_baseline: "ClickHouse 24.x（HTTP/HTTPS 流式）".to_owned(),
            capability_summary: "HTTP 流式分析 · 支持大结果背压、query_id 取消与只读保护"
                .to_owned(),
            search_aliases: s(&["clickhouse", "ch", "olap", "analytics"]),
            uri_schemes: s(&["clickhouse", "clickhouses"]),
            is_compiled_enabled,
            unavailable_hint: hint("engine-clickhouse"),
        },
        EngineKind::Redshift => EngineCatalogEntry {
            engine_kind: kind,
            display_name: "Amazon Redshift".to_owned(),
            short_label: "Redshift".to_owned(),
            category: EngineCategory::Analytical,
            supported_endpoints: vec![EndpointKind::Tcp],
            default_endpoint: EndpointKind::Tcp,
            default_port: Some(5439),
            uses_schema_namespace: true,
            default_schema_name: Some("public".to_owned()),
            requires_reconnect_on_database_switch: true,
            supports_timezone_policy: true,
            is_analytical_read_only_first: true,
            target_server_baseline: "Amazon Redshift（PG 协议 · SVV 目录）".to_owned(),
            capability_summary: "云端数仓 · 分析只读优先，自动适配 SVV 系统视图与只读查询"
                .to_owned(),
            search_aliases: s(&["redshift", "aws", "amazon", "rs", "olap"]),
            uri_schemes: s(&["redshift"]),
            is_compiled_enabled,
            unavailable_hint: hint("engine-postgres"),
        },
    }
}

/// First section of a `ScriptRunReport`: one statement that ran to completion (`blueprint.md §5.2`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptStatementOutcome {
    pub index: u32,
    pub sql_preview: String,
    pub start_line: u32,
    pub start_col: u32,
    pub duration_ms: u64,
    pub affected_rows: Option<u64>,
    pub result_row_count: Option<u64>,
}

/// Second section of a `ScriptRunReport`: the statement where fail-fast execution stopped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptFailedStatement {
    pub index: u32,
    pub sql_preview: String,
    pub start_line: u32,
    pub start_col: u32,
    pub error: EngineError,
}

/// Third section of a `ScriptRunReport`: statements that were never dispatched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptSkippedStatement {
    pub index: u32,
    pub sql_preview: String,
    pub start_line: u32,
    pub start_col: u32,
}

/// Three-part fail-fast execution report for multi-statement `ScriptRun` (`blueprint.md §5.2`, `M4-05`).
/// TableRay NEVER wraps scripts in an implicit transaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptRunReport {
    pub task_id: String,
    pub total_statements: u32,
    pub executed: Vec<ScriptStatementOutcome>,
    pub failed: Option<ScriptFailedStatement>,
    pub skipped: Vec<ScriptSkippedStatement>,
    pub cancelled: bool,
    pub unknown_after_disconnect: bool,
    pub verification_id: Option<String>,
    pub final_transaction_state: TransactionState,
    pub total_duration_ms: u64,
}
