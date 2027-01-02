import Foundation

/// Built-in offline fallback engine catalog entries split cleanly into compact per-engine builders.
public extension AppEngineCatalogEntry {
    static func builtInDefault(for engineKind: AppEngineKind) -> AppEngineCatalogEntry {
        switch engineKind {
        case .mysql: mysqlDefault()
        case .postgres: postgresDefault()
        case .mariadb: mariadbDefault()
        case .mssql: mssqlDefault()
        case .cockroachdb: cockroachDefault()
        case .sqlite: sqliteDefault()
        case .duckdb: duckdbDefault()
        case .libsql: libsqlDefault()
        case .clickhouse: clickhouseDefault()
        case .redshift: redshiftDefault()
        }
    }

    private static func mysqlDefault() -> AppEngineCatalogEntry {
        AppEngineCatalogEntry(
            engineKind: .mysql, displayName: "MySQL", shortLabel: "MySQL", category: .relational,
            supportedEndpoints: [.tcp], defaultEndpoint: .tcp, defaultPort: 3306,
            usesSchemaNamespace: false, defaultSchemaName: nil, requiresReconnectOnDatabaseSwitch: false,
            supportsTimezonePolicy: true, isAnalyticalReadOnlyFirst: false,
            targetServerBaseline: "MySQL 8.0 / 8.4（兼容 5.7 / 9.x）",
            capabilitySummary: "TCP 网络连接 · 支持行级编辑、单表结构设计与跨环境比较",
            searchAliases: ["mysql", "my", "innodb", "5.7", "8.0", "8.4"], uriSchemes: ["mysql"],
            isCompiledEnabled: true, unavailableHint: nil
        )
    }

    private static func postgresDefault() -> AppEngineCatalogEntry {
        AppEngineCatalogEntry(
            engineKind: .postgres, displayName: "PostgreSQL", shortLabel: "PG", category: .relational,
            supportedEndpoints: [.tcp], defaultEndpoint: .tcp, defaultPort: 5432,
            usesSchemaNamespace: true, defaultSchemaName: "public", requiresReconnectOnDatabaseSwitch: true,
            supportsTimezonePolicy: true, isAnalyticalReadOnlyFirst: false,
            targetServerBaseline: "PostgreSQL 14–17（兼容 12–18）",
            capabilitySummary: "TCP 网络连接 · 支持 Schema 命名空间、行级编辑与跨环境比较",
            searchAliases: ["postgres", "postgresql", "pg", "pgsql"], uriSchemes: ["postgres", "postgresql"],
            isCompiledEnabled: true, unavailableHint: nil
        )
    }

    private static func mariadbDefault() -> AppEngineCatalogEntry {
        AppEngineCatalogEntry(
            engineKind: .mariadb, displayName: "MariaDB", shortLabel: "MariaDB", category: .relational,
            supportedEndpoints: [.tcp], defaultEndpoint: .tcp, defaultPort: 3306,
            usesSchemaNamespace: false, defaultSchemaName: nil, requiresReconnectOnDatabaseSwitch: false,
            supportsTimezonePolicy: true, isAnalyticalReadOnlyFirst: false,
            targetServerBaseline: "MariaDB 10.11 / 11.4（兼容 10.6+）",
            capabilitySummary: "TCP 网络连接 · 复用 MySQL 协议并适配 MariaDB 目录与类型",
            searchAliases: ["mariadb", "maria", "mysql"], uriSchemes: ["mariadb"],
            isCompiledEnabled: false, unavailableHint: "当前构建未启用 MariaDB 专属适配"
        )
    }

    private static func mssqlDefault() -> AppEngineCatalogEntry {
        AppEngineCatalogEntry(
            engineKind: .mssql, displayName: "SQL Server", shortLabel: "MSSQL", category: .relational,
            supportedEndpoints: [.tcp], defaultEndpoint: .tcp, defaultPort: 1433,
            usesSchemaNamespace: true, defaultSchemaName: "dbo", requiresReconnectOnDatabaseSwitch: false,
            supportsTimezonePolicy: false, isAnalyticalReadOnlyFirst: false,
            targetServerBaseline: "SQL Server 2019 / 2022（兼容 2017 / Azure SQL）",
            capabilitySummary: "TDS 网络连接 · 支持 dbo Schema 命名空间与行级锁定复核",
            searchAliases: ["mssql", "sqlserver", "sql server", "ms", "tds", "azure"],
            uriSchemes: ["mssql", "sqlserver"],
            isCompiledEnabled: false, unavailableHint: "当前构建未启用 `engine-mssql` 驱动特性"
        )
    }

    private static func cockroachDefault() -> AppEngineCatalogEntry {
        AppEngineCatalogEntry(
            engineKind: .cockroachdb, displayName: "CockroachDB", shortLabel: "CRDB", category: .relational,
            supportedEndpoints: [.tcp], defaultEndpoint: .tcp, defaultPort: 26257,
            usesSchemaNamespace: true, defaultSchemaName: "public", requiresReconnectOnDatabaseSwitch: true,
            supportsTimezonePolicy: true, isAnalyticalReadOnlyFirst: false,
            targetServerBaseline: "CockroachDB 23.x / 24.x",
            capabilitySummary: "PG 线协议 · 支持分布式行级编辑与 40001 冲突分类提示",
            searchAliases: ["cockroachdb", "cockroach", "crdb", "pg"], uriSchemes: ["cockroachdb"],
            isCompiledEnabled: false, unavailableHint: "当前构建未启用 CockroachDB 专属适配"
        )
    }

    private static func sqliteDefault() -> AppEngineCatalogEntry {
        AppEngineCatalogEntry(
            engineKind: .sqlite, displayName: "SQLite", shortLabel: "SQLite", category: .embedded,
            supportedEndpoints: [.localFile], defaultEndpoint: .localFile, defaultPort: nil,
            usesSchemaNamespace: false, defaultSchemaName: nil, requiresReconnectOnDatabaseSwitch: false,
            supportsTimezonePolicy: false, isAnalyticalReadOnlyFirst: false,
            targetServerBaseline: "SQLite 3（内置 bundled）",
            capabilitySummary: "本地文件直连 · 支持主键行级编辑、原生中断取消与只读打开",
            searchAliases: ["sqlite", "sqlite3", "lite", "db", "local", "file"],
            uriSchemes: ["sqlite", "sqlite3", "file"],
            isCompiledEnabled: false, unavailableHint: "当前构建未启用 `engine-sqlite` 驱动特性"
        )
    }

    private static func duckdbDefault() -> AppEngineCatalogEntry {
        AppEngineCatalogEntry(
            engineKind: .duckdb, displayName: "DuckDB", shortLabel: "DuckDB", category: .embedded,
            supportedEndpoints: [.localFile], defaultEndpoint: .localFile, defaultPort: nil,
            usesSchemaNamespace: true, defaultSchemaName: "main", requiresReconnectOnDatabaseSwitch: false,
            supportsTimezonePolicy: false, isAnalyticalReadOnlyFirst: true,
            targetServerBaseline: "DuckDB 1.x（OLAP 列存）",
            capabilitySummary: "本地文件列存分析 · 默认分析只读优先，保留高精度数值与嵌套类型",
            searchAliases: ["duckdb", "duck", "olap", "parquet", "local"], uriSchemes: ["duckdb"],
            isCompiledEnabled: false, unavailableHint: "当前构建未启用 `engine-duckdb` 驱动特性"
        )
    }

    private static func libsqlDefault() -> AppEngineCatalogEntry {
        AppEngineCatalogEntry(
            engineKind: .libsql, displayName: "LibSQL", shortLabel: "LibSQL", category: .embedded,
            supportedEndpoints: [.localFile, .cloudHttp], defaultEndpoint: .localFile, defaultPort: nil,
            usesSchemaNamespace: false, defaultSchemaName: nil, requiresReconnectOnDatabaseSwitch: false,
            supportsTimezonePolicy: false, isAnalyticalReadOnlyFirst: false,
            targetServerBaseline: "LibSQL / Turso Hrana",
            capabilitySummary: "支持本地文件与 Turso 云端 HTTP 双模式 · SQLite 兼容方言",
            searchAliases: ["libsql", "turso", "sqld", "hrana", "sqlite"], uriSchemes: ["libsql"],
            isCompiledEnabled: false, unavailableHint: "当前构建未启用 `engine-libsql` 驱动特性"
        )
    }

    private static func clickhouseDefault() -> AppEngineCatalogEntry {
        AppEngineCatalogEntry(
            engineKind: .clickhouse, displayName: "ClickHouse", shortLabel: "CH", category: .analytical,
            supportedEndpoints: [.cloudHttp], defaultEndpoint: .cloudHttp, defaultPort: 8443,
            usesSchemaNamespace: false, defaultSchemaName: nil, requiresReconnectOnDatabaseSwitch: false,
            supportsTimezonePolicy: false, isAnalyticalReadOnlyFirst: true,
            targetServerBaseline: "ClickHouse 24.x（HTTP/HTTPS 流式）",
            capabilitySummary: "HTTP 流式分析 · 支持大结果背压、query_id 取消与只读保护",
            searchAliases: ["clickhouse", "ch", "olap", "analytics"], uriSchemes: ["clickhouse", "clickhouses"],
            isCompiledEnabled: false, unavailableHint: "当前构建未启用 `engine-clickhouse` 驱动特性"
        )
    }

    private static func redshiftDefault() -> AppEngineCatalogEntry {
        AppEngineCatalogEntry(
            engineKind: .redshift, displayName: "Amazon Redshift", shortLabel: "Redshift", category: .analytical,
            supportedEndpoints: [.tcp], defaultEndpoint: .tcp, defaultPort: 5439,
            usesSchemaNamespace: true, defaultSchemaName: "public", requiresReconnectOnDatabaseSwitch: true,
            supportsTimezonePolicy: true, isAnalyticalReadOnlyFirst: true,
            targetServerBaseline: "Amazon Redshift（PG 协议 · SVV 目录）",
            capabilitySummary: "云端数仓 · 分析只读优先，自动适配 SVV 系统视图与只读查询",
            searchAliases: ["redshift", "aws", "amazon", "rs", "olap"], uriSchemes: ["redshift"],
            isCompiledEnabled: false, unavailableHint: "当前构建未启用 Redshift 专属适配"
        )
    }
}
