//! PostgreSQL 17 driver and dialect adapter for TableRay.
//!
//! Boundary: `CLOSED` crate. May only depend on `tableray-domain` and `tableray-transport`.

use tableray_domain::{Dialect, DriverDescriptor};

#[must_use]
pub fn descriptor() -> DriverDescriptor {
    DriverDescriptor {
        dialect: Dialect::Postgres17,
        driver_crate: "tableray-postgres".to_owned(),
        target_server_baseline: "postgres:17.2".to_owned(),
    }
}
