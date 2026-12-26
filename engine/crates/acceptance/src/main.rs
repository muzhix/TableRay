//! Headless dual-engine acceptance runner for TableRay (zero UI/AppKit/Keychain dependency).

mod d02_boundary;
mod d04_cancel;
mod mysql_s3a;
mod postgres_s3b;
mod s2_bench;

use std::env;
use std::path::PathBuf;

use tableray_runtime::{CoreEngineConfig, CoreEngineFacade};

#[tokio::main]
async fn main() {
    let args: Vec<String> = env::args().collect();
    let suite = parse_suite_arg(&args);

    let dir = tempfile::tempdir().expect("create isolated temporary data_dir");
    let drivers = vec![
        tableray_mysql::descriptor(),
        tableray_postgres::descriptor(),
    ];
    let facade = CoreEngineFacade::initialize(CoreEngineConfig::with_data_dir(dir.path()), drivers)
        .expect("initialize headless CoreEngineFacade");

    let info = facade.info();
    println!(
        "tableray-acceptance | version={} | namespace={} | drivers={}",
        info.engine_version,
        info.contract_namespace,
        info.drivers
            .iter()
            .map(|d| format!("{}({})", d.driver_crate, d.target_server_baseline))
            .collect::<Vec<_>>()
            .join(", ")
    );

    if suite == "smoke" {
        return;
    }

    if suite == "s2-rust" {
        if let Err(err) = s2_bench::run_s2_rust_benchmark().await {
            eprintln!("[S2-Rust] FAIL: {err}");
            std::process::exit(1);
        }
        return;
    }

    let mysql_port: u16 = env::var("TABLERAY_TEST_MYSQL_PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(13306);
    let pg_port: u16 = env::var("TABLERAY_TEST_PG_PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(15432);
    let cert_dir = env::var("TABLERAY_TEST_CERT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("fixtures/.generated/certs"));

    let mut failed = false;

    if (suite == "mysql" || suite == "all")
        && let Err(err) = mysql_s3a::run_mysql_s3a_suite(mysql_port, &cert_dir).await
    {
        eprintln!("[S3a] FAIL: {err}");
        failed = true;
    }

    if (suite == "postgres" || suite == "all")
        && let Err(err) = postgres_s3b::run_postgres_s3b_suite(pg_port, &cert_dir).await
    {
        eprintln!("[S3b] FAIL: {err}");
        failed = true;
    }

    if (suite == "d02" || suite == "all")
        && let Err(err) = d02_boundary::run_d02_boundary_suite(mysql_port, pg_port, &cert_dir).await
    {
        eprintln!("[D02] FAIL: {err}");
        failed = true;
    }

    if (suite == "d04" || suite == "all")
        && let Err(err) = d04_cancel::run_d04_cancel_suite(mysql_port, pg_port, &cert_dir).await
    {
        eprintln!("[D04] FAIL: {err}");
        failed = true;
    }

    if failed {
        std::process::exit(1);
    }
}

fn parse_suite_arg(args: &[String]) -> String {
    let mut iter = args.iter().skip(1);
    while let Some(arg) = iter.next() {
        if arg == "--suite"
            && let Some(val) = iter.next()
        {
            return val.clone();
        }
    }
    "smoke".to_owned()
}
