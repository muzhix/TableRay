//! LibSQL / Turso dual-endpoint driver (LocalFile + Hrana v2 CloudHttp) for TableRay (`ADR-0015`, `ME2-05`).
//!
//! Boundary: `CLOSED` crate. May only depend on `tableray-domain` and `tableray-transport`.

pub(crate) mod dialect;
pub(crate) mod session;

use std::sync::Arc;

use tableray_domain::{DriverDescriptor, EngineKind, EngineRegistration};

pub use dialect::{
    LibSqlDdlPlanner, LibSqlMigrationEmitter, LibSqlNormalizer, LibSqlSqlDumpEmitter, LibSqlSyntax,
};
pub use session::LibSqlDriver;

#[must_use]
pub fn descriptor() -> DriverDescriptor {
    DriverDescriptor {
        engine_kind: EngineKind::LibSql,
        driver_crate: "tableray-libsql".to_owned(),
        target_server_baseline: "libSQL / Turso Hrana v2".to_owned(),
        default_port: 443,
        uses_schema_namespace: false,
        default_schema_name: None,
        requires_reconnect_on_database_switch: false,
    }
}

#[must_use]
pub fn registration() -> EngineRegistration {
    EngineRegistration {
        driver: Arc::new(LibSqlDriver),
        syntax: Arc::new(LibSqlSyntax),
        ddl_planner: Arc::new(LibSqlDdlPlanner),
        normalizer: Arc::new(LibSqlNormalizer),
        migration_emitter: Arc::new(LibSqlMigrationEmitter),
        sql_dump_emitter: Arc::new(LibSqlSqlDumpEmitter),
    }
}
