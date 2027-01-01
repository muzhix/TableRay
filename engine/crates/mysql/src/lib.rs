//! MySQL 8.4 driver and dialect adapter for TableRay.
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

pub use dump::MySqlSqlDumpEmitter;
pub use normalizer::{MySqlMigrationEmitter, MySqlNormalizer};
pub use session::{
    MySqlConnectParams, MySqlDriver, MySqlMultiResult, MySqlResultSet, MySqlSession,
};

#[must_use]
pub fn descriptor() -> DriverDescriptor {
    DriverDescriptor {
        dialect: Dialect::MySql84,
        driver_crate: "tableray-mysql".to_owned(),
        target_server_baseline: "mysql:8.4.4".to_owned(),
    }
}

#[must_use]
pub fn driver() -> Arc<dyn DatabaseDriver> {
    Arc::new(MySqlDriver)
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
