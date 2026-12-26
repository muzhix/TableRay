//! Compile-time driver assembly and UniFFI bridge boundary (`tableray_ffi_v1`).

use tableray_domain::EngineError;
use tableray_runtime::{CoreEngineConfig, CoreEngineFacade, EngineInfo};

/// Constructs the runtime with both compile-time 1.0 drivers registered.
pub fn assemble_engine(data_dir: String) -> Result<CoreEngineFacade, EngineError> {
    let drivers = vec![
        tableray_mysql::descriptor(),
        tableray_postgres::descriptor(),
    ];
    CoreEngineFacade::initialize(CoreEngineConfig::with_data_dir(data_dir), drivers)
}

pub fn engine_info(facade: &CoreEngineFacade) -> EngineInfo {
    facade.info()
}
