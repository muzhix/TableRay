//! MySQL multi-version driver and dialect adapter for TableRay (`ADR-0014`).
//!
//! Boundary: `CLOSED` crate. May only depend on `tableray-domain` and `tableray-transport`.

pub(crate) mod adapter;
pub(crate) mod apply;
pub(crate) mod ddl_planner;
pub(crate) mod decode;
pub(crate) mod dump;
pub(crate) mod metadata;
pub(crate) mod normalizer;
pub(crate) mod schema;
pub(crate) mod session;
pub(crate) mod syntax;

use std::sync::Arc;

use tableray_domain::{
    DatabaseDriver, DialectDdlPlanner, DialectNormalizer, DialectSqlDumpEmitter, DialectSqlEmitter,
    DialectSyntax, DriverDescriptor, EngineKind, EngineRegistration,
};

pub use adapter::{
    MariaDbDdlPlanner, MariaDbDriver, MariaDbMigrationEmitter, MariaDbNormalizer,
    MariaDbSqlDumpEmitter, MariaDbSyntax, mariadb_descriptor, mariadb_registration,
};
pub use ddl_planner::MySqlDdlPlanner;
pub use dump::MySqlSqlDumpEmitter;
pub use normalizer::{MySqlMigrationEmitter, MySqlNormalizer};
pub use session::{
    MySqlConnectParams, MySqlDriver, MySqlMultiResult, MySqlResultSet, MySqlSession,
};
pub use syntax::MySqlSyntax;

#[must_use]
pub fn descriptor() -> DriverDescriptor {
    DriverDescriptor {
        engine_kind: EngineKind::MySql,
        driver_crate: "tableray-mysql".to_owned(),
        target_server_baseline: "mysql:8.4.4".to_owned(),
        default_port: 3306,
        uses_schema_namespace: false,
        default_schema_name: None,
        requires_reconnect_on_database_switch: false,
    }
}

#[must_use]
pub fn driver() -> Arc<dyn DatabaseDriver> {
    Arc::new(MySqlDriver)
}

#[must_use]
pub fn syntax() -> Arc<dyn DialectSyntax> {
    Arc::new(MySqlSyntax)
}

#[must_use]
pub fn ddl_planner() -> Arc<dyn DialectDdlPlanner> {
    Arc::new(MySqlDdlPlanner)
}

#[must_use]
pub fn normalizer() -> Arc<dyn DialectNormalizer> {
    Arc::new(MySqlNormalizer)
}

#[must_use]
pub fn sql_emitter() -> Arc<dyn DialectSqlEmitter> {
    Arc::new(MySqlMigrationEmitter)
}

#[must_use]
pub fn sql_dump_emitter() -> Arc<dyn DialectSqlDumpEmitter> {
    Arc::new(MySqlSqlDumpEmitter)
}

/// Complete `EngineRegistration` bundle for `CoreEngineFacade::initialize_with_engines`.
#[must_use]
pub fn registration() -> EngineRegistration {
    EngineRegistration {
        driver: driver(),
        syntax: syntax(),
        ddl_planner: ddl_planner(),
        normalizer: normalizer(),
        migration_emitter: sql_emitter(),
        sql_dump_emitter: sql_dump_emitter(),
    }
}
