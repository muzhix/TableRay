//! Headless dual-engine acceptance runner for TableRay (zero UI/AppKit/Keychain dependency).

mod d02_boundary;
mod d04_cancel;
mod d05_bench;
mod d07_t02_t06;
mod m2_t01_t03;
mod m5_t05_compare;
mod me1_matrix;
mod me2_matrix;
mod mysql_s3a;
mod postgres_s3b;
mod s2_bench;
mod tcp_fault_proxy;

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
        tableray_mysql::mariadb_descriptor(),
        tableray_postgres::descriptor(),
        tableray_postgres::cockroach_descriptor(),
        tableray_postgres::redshift_descriptor(),
        tableray_sqlite::descriptor(),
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

    if suite == "me1" {
        if let Err(err) = me1_matrix::run_me1_matrix_suite().await {
            eprintln!("[ME1-Matrix] FAIL: {err}");
            std::process::exit(1);
        }
        return;
    }

    if suite == "me2-sqlite" {
        if let Err(err) = me2_matrix::run_me2_sqlite_headless_suite().await {
            eprintln!("[ME2-SQLite] FAIL: {err}");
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

    if (suite == "m2" || suite == "all")
        && let Err(err) = m2_t01_t03::run_m2_t01_t03_suite(mysql_port, pg_port, &cert_dir).await
    {
        eprintln!("[M2-T01/T03] FAIL: {err}");
        failed = true;
    }

    if (suite == "d07" || suite == "all")
        && let Err(err) = d07_t02_t06::run_d07_suite(mysql_port, pg_port, &cert_dir).await
    {
        eprintln!("[D07] FAIL: {err}");
        failed = true;
    }

    if (suite == "m5" || suite == "all")
        && let Err(err) = m5_t05_compare::run_m5_t05_suite(mysql_port, pg_port, &cert_dir).await
    {
        eprintln!("[M5-T05] FAIL: {err}");
        failed = true;
    }

    if suite == "d05-export-1m"
        && let Err(err) =
            d05_bench::run_d05_export_1m_suite(None, mysql_port, pg_port, &cert_dir).await
    {
        eprintln!("[D05-Export-1M] FAIL: {err}");
        failed = true;
    }

    if suite == "d05-export-1m-mysql"
        && let Err(err) = d05_bench::run_d05_export_1m_suite(
            Some(tableray_domain::EngineKind::MySql),
            mysql_port,
            pg_port,
            &cert_dir,
        )
        .await
    {
        eprintln!("[D05-Export-1M/MySQL] FAIL: {err}");
        failed = true;
    }

    if suite == "d05-export-1m-pg"
        && let Err(err) = d05_bench::run_d05_export_1m_suite(
            Some(tableray_domain::EngineKind::Postgres),
            mysql_port,
            pg_port,
            &cert_dir,
        )
        .await
    {
        eprintln!("[D05-Export-1M/PG] FAIL: {err}");
        failed = true;
    }

    if suite == "d05-wide"
        && let Err(err) = d05_bench::run_d05_wide_suite(mysql_port, pg_port, &cert_dir).await
    {
        eprintln!("[D05-Wide] FAIL: {err}");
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
