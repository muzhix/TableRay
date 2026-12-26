//! Headless dual-engine acceptance runner for TableRay (zero UI/AppKit/Keychain dependency).

use tableray_runtime::{CoreEngineConfig, CoreEngineFacade};

fn main() {
    let dir = tempfile::tempdir().expect("create isolated temporary data_dir");
    let drivers = vec![
        tableray_mysql::descriptor(),
        tableray_postgres::descriptor(),
    ];
    let facade = CoreEngineFacade::initialize(CoreEngineConfig::with_data_dir(dir.path()), drivers)
        .expect("initialize headless CoreEngineFacade");

    let info = facade.info();
    println!(
        "tableray-acceptance ok | version={} | namespace={} | drivers={}",
        info.engine_version,
        info.contract_namespace,
        info.drivers
            .iter()
            .map(|d| format!("{}({})", d.driver_crate, d.target_server_baseline))
            .collect::<Vec<_>>()
            .join(", ")
    );
}
