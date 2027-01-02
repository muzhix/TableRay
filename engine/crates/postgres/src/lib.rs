//! PostgreSQL multi-version driver and dialect adapter for TableRay (`ADR-0014`).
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
    CockroachDriver, PgDerivativeAdapter, RedshiftDriver, cockroach_descriptor,
    cockroach_registration, redshift_descriptor, redshift_registration,
};
pub use ddl_planner::PostgresDdlPlanner;
pub use dump::PostgresSqlDumpEmitter;
pub use normalizer::{PostgresMigrationEmitter, PostgresNormalizer};
pub use session::{
    PostgresCancelHandle, PostgresConnectParams, PostgresDriver, PostgresResultSet, PostgresSession,
};
pub use syntax::PostgresSyntax;

#[must_use]
pub fn descriptor() -> DriverDescriptor {
    DriverDescriptor {
        engine_kind: EngineKind::Postgres,
        driver_crate: "tableray-postgres".to_owned(),
        target_server_baseline: "postgres:17.2".to_owned(),
        default_port: 5432,
        uses_schema_namespace: true,
        default_schema_name: Some("public".to_owned()),
        requires_reconnect_on_database_switch: true,
    }
}

#[must_use]
pub fn driver() -> Arc<dyn DatabaseDriver> {
    Arc::new(PostgresDriver)
}

#[must_use]
pub fn syntax() -> Arc<dyn DialectSyntax> {
    Arc::new(PostgresSyntax)
}

#[must_use]
pub fn ddl_planner() -> Arc<dyn DialectDdlPlanner> {
    Arc::new(PostgresDdlPlanner)
}

#[must_use]
pub fn normalizer() -> Arc<dyn DialectNormalizer> {
    Arc::new(PostgresNormalizer)
}

#[must_use]
pub fn sql_emitter() -> Arc<dyn DialectSqlEmitter> {
    Arc::new(PostgresMigrationEmitter)
}

#[must_use]
pub fn sql_dump_emitter() -> Arc<dyn DialectSqlDumpEmitter> {
    Arc::new(PostgresSqlDumpEmitter)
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
