//! MySQL 8.4 driver and dialect adapter for TableRay.
//!
//! Boundary: `CLOSED` crate. May only depend on `tableray-domain` and `tableray-transport`.

pub(crate) mod decode;
pub(crate) mod session;

use tableray_domain::{Dialect, DriverDescriptor};

pub use session::{MySqlConnectParams, MySqlMultiResult, MySqlResultSet, MySqlSession};

#[must_use]
pub fn descriptor() -> DriverDescriptor {
    DriverDescriptor {
        dialect: Dialect::MySql84,
        driver_crate: "tableray-mysql".to_owned(),
        target_server_baseline: "mysql:8.4.4".to_owned(),
    }
}
