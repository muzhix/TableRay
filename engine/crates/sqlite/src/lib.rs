//! Native SQLite 3 embedded driver and dialect adapter for TableRay (`ADR-0015`, `ME2-03`).
//!
//! Boundary: `CLOSED` crate. May only depend on `tableray-domain` (zero network/transport deps).

pub(crate) mod ddl_planner;
pub(crate) mod decode;
pub(crate) mod dump;
pub(crate) mod normalizer;
pub(crate) mod schema;
pub(crate) mod session;
pub(crate) mod syntax;

use std::sync::Arc;

use tableray_domain::{
    DatabaseDriver, DialectDdlPlanner, DialectNormalizer, DialectSqlDumpEmitter, DialectSqlEmitter,
    DialectSyntax, DriverDescriptor, EngineKind, EngineRegistration,
};

pub use ddl_planner::SqliteDdlPlanner;
pub use dump::SqliteSqlDumpEmitter;
pub use normalizer::{SqliteMigrationEmitter, SqliteNormalizer};
pub use session::{SqliteDriver, SqliteSession};
pub use syntax::SqliteSyntax;

#[must_use]
pub fn descriptor() -> DriverDescriptor {
    DriverDescriptor {
        engine_kind: EngineKind::Sqlite,
        driver_crate: "tableray-sqlite".to_owned(),
        target_server_baseline: format!("SQLite {}", rusqlite::version()),
        default_port: 0,
        uses_schema_namespace: false,
        default_schema_name: None,
        requires_reconnect_on_database_switch: false,
    }
}

#[must_use]
pub fn driver() -> Arc<dyn DatabaseDriver> {
    Arc::new(SqliteDriver)
}

#[must_use]
pub fn syntax() -> Arc<dyn DialectSyntax> {
    Arc::new(SqliteSyntax)
}

#[must_use]
pub fn ddl_planner() -> Arc<dyn DialectDdlPlanner> {
    Arc::new(SqliteDdlPlanner)
}

#[must_use]
pub fn normalizer() -> Arc<dyn DialectNormalizer> {
    Arc::new(SqliteNormalizer)
}

#[must_use]
pub fn sql_emitter() -> Arc<dyn DialectSqlEmitter> {
    Arc::new(SqliteMigrationEmitter)
}

#[must_use]
pub fn sql_dump_emitter() -> Arc<dyn DialectSqlDumpEmitter> {
    Arc::new(SqliteSqlDumpEmitter)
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
