import Foundation

/// Static catalog definitions for M1 offline synthetic demo and local Docker dual-engine fixtures.
enum PrototypeCatalogs {
    struct EntrySpec {
        let connId: String
        let database: String
        let schema: String?
        let table: String
        let env: EnvironmentTag
        let title: String
        let dialect: AppDialect
        let safety: AppSafetyProfile
        let isDemo: Bool
        let recent: Bool
        let sql: String
    }

    static func demoEntries() -> [WorkspaceObjectEntry] {
        [
            build(EntrySpec(
                connId: "conn_demo_dev", database: "sales", schema: nil, table: "orders",
                env: .dev, title: "本地开发 (MySQL 8.4)", dialect: .mysql84,
                safety: .standard, isDemo: true, recent: true,
                sql: "SELECT * FROM sales.orders ORDER BY id ASC"
            )),
            build(EntrySpec(
                connId: "conn_demo_test", database: "sales", schema: nil, table: "orders",
                env: .test, title: "测试环境 (MySQL 8.4)", dialect: .mysql84,
                safety: .protected, isDemo: true, recent: true,
                sql: "SELECT * FROM sales.orders ORDER BY id ASC"
            )),
            build(EntrySpec(
                connId: "conn_demo_test_pg", database: "sales", schema: "public", table: "orders",
                env: .test, title: "测试环境 (PostgreSQL 17)", dialect: .postgres17,
                safety: .protected, isDemo: true, recent: false,
                sql: "SELECT * FROM public.orders ORDER BY id ASC"
            )),
            build(EntrySpec(
                connId: "conn_demo_test_pg", database: "sales", schema: "audit", table: "orders",
                env: .test, title: "测试环境 (PostgreSQL 17)", dialect: .postgres17,
                safety: .readOnlyGuard, isDemo: true, recent: false,
                sql: "SELECT * FROM audit.orders ORDER BY id ASC"
            )),
            build(EntrySpec(
                connId: "conn_demo_test", database: "tableray_m1", schema: nil, table: "wide_200_cols",
                env: .test, title: "测试环境 (MySQL 8.4)", dialect: .mysql84,
                safety: .readOnlyGuard, isDemo: true, recent: false,
                sql: "SELECT * FROM tableray_m1.wide_200_cols ORDER BY id ASC"
            )),
        ]
    }

    static func liveDockerEntries() -> [WorkspaceObjectEntry] {
        [
            build(EntrySpec(
                connId: "conn_docker_mysql_dev", database: "sales_dev", schema: nil, table: "orders",
                env: .dev, title: "Docker MySQL 8.4 (开发)", dialect: .mysql84,
                safety: .readOnlyGuard, isDemo: false, recent: true,
                sql: "SELECT * FROM sales_dev.orders ORDER BY id ASC"
            )),
            build(EntrySpec(
                connId: "conn_docker_mysql_test", database: "sales_test", schema: nil, table: "orders",
                env: .test, title: "Docker MySQL 8.4 (测试)", dialect: .mysql84,
                safety: .readOnlyGuard, isDemo: false, recent: true,
                sql: "SELECT * FROM sales_test.orders ORDER BY id ASC"
            )),
            build(EntrySpec(
                connId: "conn_docker_pg_test", database: "tableray_m0", schema: "sales_test", table: "orders",
                env: .test, title: "Docker PostgreSQL 17 (测试)", dialect: .postgres17,
                safety: .readOnlyGuard, isDemo: false, recent: false,
                sql: "SELECT * FROM sales_test.orders ORDER BY id ASC"
            )),
            build(EntrySpec(
                connId: "conn_docker_pg_test", database: "tableray_m0", schema: "tableray_m1", table: "wide_200_cols",
                env: .test, title: "Docker PostgreSQL 17 (200列宽表)", dialect: .postgres17,
                safety: .readOnlyGuard, isDemo: false, recent: false,
                sql: "SELECT * FROM tableray_m1.wide_200_cols ORDER BY id ASC"
            )),
            build(EntrySpec(
                connId: "conn_docker_mysql_test", database: "tableray_m1", schema: nil, table: "restricted_secrets",
                env: .test, title: "Docker MySQL 8.4 (权限拦截测试)", dialect: .mysql84,
                safety: .readOnlyGuard, isDemo: false, recent: false,
                sql: "SELECT * FROM tableray_m1.restricted_secrets"
            )),
        ]
    }

    private static func build(_ spec: EntrySpec) -> WorkspaceObjectEntry {
        WorkspaceObjectEntry(
            identity: AppObjectIdentity(
                connectionId: spec.connId,
                configRevision: 1,
                accountContext: spec.isDemo ? "demo@local" : "tableray_ro@localhost",
                database: spec.database,
                schema: spec.schema,
                objectType: .table,
                objectName: spec.table
            ),
            environmentTag: spec.env,
            connectionName: spec.title,
            dialect: spec.dialect,
            safetyProfile: spec.safety,
            isDemoData: spec.isDemo,
            isRecent: spec.recent,
            defaultQuerySQL: spec.sql,
            primaryKeyColumn: "id"
        )
    }
}
