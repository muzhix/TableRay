use std::time::Instant;

use tableray_domain::RunState;
use tableray_runtime::{CoreEngineConfig, CoreEngineFacade};

/// Runs the Rust-side S2 synthetic wide-table batch benchmark (100,000 rows x 20 columns,
/// bounded 512 rows / 1 MiB batches, 20 iterations) and reports P50 / P95 / Max latency.
pub async fn run_s2_rust_benchmark() -> Result<(), String> {
    const TOTAL_ROWS: u64 = 100_000;
    const COLS: u32 = 20;
    const ROUNDS: usize = 20;
    const MAX_ROWS: usize = 512;
    const MAX_BYTES: usize = 1024 * 1024;

    let dir = tempfile::tempdir().map_err(|e| format!("tempdir: {e}"))?;
    let facade = CoreEngineFacade::initialize(
        CoreEngineConfig::with_data_dir(dir.path()),
        vec![
            tableray_mysql::descriptor(),
            tableray_postgres::descriptor(),
        ],
    )
    .map_err(|e| format!("init facade: {e}"))?;

    let mut first_batch_ms = Vec::with_capacity(ROUNDS);
    let mut full_stream_ms = Vec::with_capacity(ROUNDS);
    let mut last_batch_count = 0u64;

    for _ in 0..ROUNDS {
        let run_id = facade
            .start_synthetic_stream(TOTAL_ROWS, COLS)
            .map_err(|e| format!("start_synthetic_stream: {e}"))?;

        let t0 = Instant::now();
        let evs = facade
            .next_synthetic_events(run_id, 0)
            .await
            .map_err(|e| format!("next_synthetic_events: {e}"))?;
        let last_seq = evs.last().map_or(0, |e| e.seq);

        let first = facade
            .read_synthetic_batch(run_id, 0, MAX_ROWS, MAX_BYTES)
            .map_err(|e| format!("read first batch: {e}"))?;
        let first_elapsed = t0.elapsed().as_secs_f64() * 1000.0;
        first_batch_ms.push(first_elapsed);

        if first.columns.len() != COLS as usize || first.rows.len() > MAX_ROWS {
            return Err(format!(
                "Unexpected first batch dimensions: cols={} rows={}",
                first.columns.len(),
                first.rows.len()
            ));
        }

        let mut cursor = first.rows.len() as u64;
        let mut batches = 1u64;
        let mut is_last = first.is_last;

        while !is_last {
            let batch = facade
                .read_synthetic_batch(run_id, cursor, MAX_ROWS, MAX_BYTES)
                .map_err(|e| format!("read batch at cursor {cursor}: {e}"))?;
            if batch.approx_bytes > MAX_BYTES as u64 || batch.rows.len() > MAX_ROWS {
                return Err(format!(
                    "Batch exceeded cap: rows={} bytes={}",
                    batch.rows.len(),
                    batch.approx_bytes
                ));
            }
            cursor += batch.rows.len() as u64;
            batches += 1;
            is_last = batch.is_last;
        }

        let done_evs = facade
            .next_synthetic_events(run_id, last_seq)
            .await
            .map_err(|e| format!("terminal events: {e}"))?;
        if done_evs.last().map(|e| e.state) != Some(RunState::Completed) {
            return Err(format!(
                "Expected Completed terminal event, got {done_evs:?}"
            ));
        }

        full_stream_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        last_batch_count = batches;

        if cursor != TOTAL_ROWS {
            return Err(format!("Expected {TOTAL_ROWS} rows, delivered {cursor}"));
        }
        facade.close_synthetic_stream(run_id);
    }

    first_batch_ms.sort_by(|a, b| a.total_cmp(b));
    full_stream_ms.sort_by(|a, b| a.total_cmp(b));

    let p50_first = percentile(&first_batch_ms, 50);
    let p95_first = percentile(&first_batch_ms, 95);
    let max_first = *first_batch_ms.last().unwrap_or(&0.0);

    let p50_full = percentile(&full_stream_ms, 50);
    let p95_full = percentile(&full_stream_ms, 95);
    let max_full = *full_stream_ms.last().unwrap_or(&0.0);

    println!(
        "[S2-Rust] PASS — {TOTAL_ROWS} rows x {COLS} cols ({last_batch_count} batches/run, {ROUNDS} rounds)"
    );
    println!(
        "          First batch (512x20) Rust-side: P50={p50_first:.2}ms  P95={p95_first:.2}ms  Max={max_first:.2}ms (Swift FFI decode pending macOS实机)"
    );
    println!(
        "          Full 100k stream Rust-side:     P50={p50_full:.2}ms  P95={p95_full:.2}ms  Max={max_full:.2}ms"
    );

    Ok(())
}

fn percentile(sorted: &[f64], pct: usize) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() * pct).div_ceil(100)).saturating_sub(1);
    sorted[idx.min(sorted.len() - 1)]
}
