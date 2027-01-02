//! Pure-Rust ClickHouse HTTP/HTTPS streaming analytical driver for TableRay (`ADR-0015`, `ME2-08`).
//!
//! Boundary: `CLOSED` crate. May only depend on `tableray-domain` and `tableray-transport`.

pub(crate) mod ddl_and_dump;
pub(crate) mod decode;
pub(crate) mod session;
pub(crate) mod syntax;

use std::sync::Arc;

use tableray_domain::{DriverDescriptor, EngineKind, EngineRegistration};

pub use ddl_and_dump::{
    ClickHouseDdlPlanner, ClickHouseMigrationEmitter, ClickHouseNormalizer,
    ClickHouseSqlDumpEmitter,
};
pub use session::{ClickHouseDriver, ClickHouseSession};
pub use syntax::ClickHouseSyntax;

#[must_use]
pub fn descriptor() -> DriverDescriptor {
    DriverDescriptor {
        engine_kind: EngineKind::ClickHouse,
        driver_crate: "tableray-clickhouse".to_owned(),
        target_server_baseline: "clickhouse:24.8".to_owned(),
        default_port: 8123,
        uses_schema_namespace: false,
        default_schema_name: None,
        requires_reconnect_on_database_switch: false,
    }
}

#[must_use]
pub fn registration() -> EngineRegistration {
    EngineRegistration {
        driver: Arc::new(ClickHouseDriver),
        syntax: Arc::new(ClickHouseSyntax),
        ddl_planner: Arc::new(ClickHouseDdlPlanner),
        normalizer: Arc::new(ClickHouseNormalizer),
        migration_emitter: Arc::new(ClickHouseMigrationEmitter),
        sql_dump_emitter: Arc::new(ClickHouseSqlDumpEmitter),
    }
}
