//! PostgreSQL 17 driver and dialect adapter for TableRay.
//!
//! Boundary: `CLOSED` crate. May only depend on `tableray-domain` and `tableray-transport`.

pub(crate) mod apply;
pub(crate) mod decode;
pub(crate) mod dump;
pub(crate) mod metadata;
pub(crate) mod normalizer;
pub(crate) mod schema;
pub(crate) mod session;

use std::sync::Arc;

use tableray_domain::{
    DatabaseDriver, Dialect, DialectNormalizer, DialectSqlDumpEmitter, DialectSqlEmitter,
    DriverDescriptor,
};

pub use dump::PostgresSqlDumpEmitter;
pub use normalizer::{PostgresMigrationEmitter, PostgresNormalizer};
pub use session::{
    PostgresCancelHandle, PostgresConnectParams, PostgresDriver, PostgresResultSet, PostgresSession,
};

#[must_use]
pub fn descriptor() -> DriverDescriptor {
    DriverDescriptor {
        dialect: Dialect::Postgres17,
        driver_crate: "tableray-postgres".to_owned(),
        target_server_baseline: "postgres:17.2".to_owned(),
    }
}

#[must_use]
pub fn driver() -> Arc<dyn DatabaseDriver> {
    Arc::new(PostgresDriver)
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
