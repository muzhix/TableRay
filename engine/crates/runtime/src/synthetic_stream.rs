use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use tableray_domain::{
    ColumnMeta, EngineError, ErrorCategory, ExecutionPhase, KnownEffect, RunEvent, RunState,
    SessionGeneration, TypedBatch, TypedRow, TypedValue,
};

const EIGHT_MIB: u64 = 8 * 1024 * 1024;

#[derive(Debug)]
struct SyntheticRunState {
    total_rows: u64,
    column_count: u32,
    columns: Vec<ColumnMeta>,
    rows_delivered: u64,
    next_batch_seq: u64,
    events: Vec<RunEvent>,
}

/// Deterministic synthetic batch producer & pull-event store used by Spike S2 (100k x 20 benchmark).
#[derive(Debug, Default)]
pub struct SyntheticStreamRegistry {
    next_run_id: AtomicU64,
    runs: Mutex<HashMap<u64, SyntheticRunState>>,
}

impl SyntheticStreamRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self {
            next_run_id: AtomicU64::new(1),
            runs: Mutex::new(HashMap::new()),
        }
    }

    pub fn start_stream(&self, total_rows: u64, column_count: u32) -> Result<u64, EngineError> {
        if column_count == 0 || column_count > 512 {
            return Err(EngineError::new(
                ErrorCategory::Internal,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!("Invalid synthetic column count: {column_count}"),
                "Specify between 1 and 512 columns.",
            ));
        }
        let run_id = self.next_run_id.fetch_add(1, Ordering::Relaxed);
        let columns = build_columns(column_count);
        let initial_events = vec![
            RunEvent {
                session_gen: SessionGeneration(1),
                run_id,
                seq: 1,
                state: RunState::Running,
                rows_read: 0,
                message: None,
            },
            RunEvent {
                session_gen: SessionGeneration(1),
                run_id,
                seq: 2,
                state: RunState::Streaming,
                rows_read: 0,
                message: None,
            },
        ];

        let state = SyntheticRunState {
            total_rows,
            column_count,
            columns,
            rows_delivered: 0,
            next_batch_seq: 0,
            events: initial_events,
        };
        let mut guard = self.runs.lock().expect("synthetic runs lock poisoned");
        guard.insert(run_id, state);
        Ok(run_id)
    }

    /// Pull-model event fetch (ADR-0003). Idempotently returns events with `seq > last_seq`.
    pub async fn next_events(
        &self,
        run_id: u64,
        last_seq: u64,
    ) -> Result<Vec<RunEvent>, EngineError> {
        // Yield once to exercise the async Tokio runtime boundary faithfully.
        tokio::task::yield_now().await;

        let guard = self.runs.lock().expect("synthetic runs lock poisoned");
        let run = guard.get(&run_id).ok_or_else(|| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Stream,
                KnownEffect::None,
                false,
                format!("Unknown synthetic run_id {run_id}"),
                "Start a stream before polling events.",
            )
        })?;
        let out = run
            .events
            .iter()
            .filter(|ev| ev.seq > last_seq)
            .cloned()
            .collect();
        Ok(out)
    }

    /// Reads the next bounded batch obeying `<= max_rows` AND `<= max_bytes` (whichever hits first).
    pub fn read_batch(
        &self,
        run_id: u64,
        cursor: u64,
        max_rows: usize,
        max_bytes: usize,
    ) -> Result<TypedBatch, EngineError> {
        let mut guard = self.runs.lock().expect("synthetic runs lock poisoned");
        let run = guard.get_mut(&run_id).ok_or_else(|| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Stream,
                KnownEffect::None,
                false,
                format!("Unknown synthetic run_id {run_id}"),
                "Start a stream before reading batches.",
            )
        })?;

        let row_cap = max_rows.clamp(1, 512);
        let byte_cap = max_bytes.clamp(1024, 1024 * 1024);

        let mut rows =
            Vec::with_capacity(row_cap.min((run.total_rows.saturating_sub(cursor)) as usize));
        let mut approx_bytes: usize = 0;
        let mut idx = cursor;

        while idx < run.total_rows && rows.len() < row_cap {
            let (row, row_bytes) = synthesize_row(idx, run.column_count);
            if !rows.is_empty() && approx_bytes.saturating_add(row_bytes) > byte_cap {
                break;
            }
            approx_bytes = approx_bytes.saturating_add(row_bytes);
            rows.push(row);
            idx += 1;
        }

        let is_last = idx >= run.total_rows;
        run.rows_delivered = run.rows_delivered.max(idx);
        let batch_seq = run.next_batch_seq;
        run.next_batch_seq += 1;

        if is_last
            && run
                .events
                .last()
                .is_none_or(|ev| ev.state != RunState::Completed)
        {
            let next_seq = run.events.last().map_or(1, |ev| ev.seq + 1);
            run.events.push(RunEvent {
                session_gen: SessionGeneration(1),
                run_id,
                seq: next_seq,
                state: RunState::Completed,
                rows_read: run.total_rows,
                message: None,
            });
        }

        Ok(TypedBatch {
            batch_seq,
            columns: if batch_seq == 0 {
                run.columns.clone()
            } else {
                Vec::new()
            },
            rows,
            approx_bytes: approx_bytes as u64,
            is_last,
        })
    }

    pub fn close_stream(&self, run_id: u64) -> bool {
        let mut guard = self.runs.lock().expect("synthetic runs lock poisoned");
        guard.remove(&run_id).is_some()
    }
}

fn build_columns(column_count: u32) -> Vec<ColumnMeta> {
    (0..column_count)
        .map(|ord| {
            let (name, dialect_type) = match ord % 10 {
                0 => (format!("id_{ord}"), "BIGINT"),
                1 => (format!("u64_{ord}"), "BIGINT UNSIGNED"),
                2 => (format!("amount_{ord}"), "DECIMAL(20,6)"),
                3 => (format!("title_{ord}"), "VARCHAR(255)"),
                4 => (format!("empty_or_null_{ord}"), "VARCHAR(64)"),
                5 => (format!("created_at_{ord}"), "DATETIME(6)"),
                6 => (format!("payload_8m_{ord}"), "MEDIUMTEXT"),
                7 => (format!("raw_bin_{ord}"), "VARBINARY(32)"),
                8 => (format!("custom_oid_{ord}"), "order_status_enum"),
                _ => (format!("note_{ord}"), "TEXT"),
            };
            ColumnMeta {
                ordinal: ord,
                name,
                dialect_type: dialect_type.to_owned(),
                nullable: ord != 0,
            }
        })
        .collect()
}

fn synthesize_row(row_idx: u64, column_count: u32) -> (TypedRow, usize) {
    let mut values = Vec::with_capacity(column_count as usize);
    let mut bytes = 0usize;

    for col in 0..column_count {
        let val = match col % 10 {
            0 => {
                bytes += 8;
                TypedValue::Int64(row_idx as i64)
            }
            1 => {
                bytes += 8;
                TypedValue::UInt64(u64::MAX - (row_idx % 10_000))
            }
            2 => {
                let s = format!("{}.{:06}", 1000 + (row_idx % 99_999), row_idx % 1_000_000);
                bytes += s.len();
                TypedValue::Decimal { raw: s, scale: 6 }
            }
            3 => {
                let s = format!("订单 #{row_idx} · TableRay");
                bytes += s.len();
                TypedValue::Text(s)
            }
            4 => match row_idx % 3 {
                0 => TypedValue::Null,
                1 => TypedValue::EmptyString,
                _ => {
                    let s = "ok".to_owned();
                    bytes += s.len();
                    TypedValue::Text(s)
                }
            },
            5 => {
                let s = format!(
                    "2026-12-26 08:30:{:02}.{:06}",
                    row_idx % 60,
                    row_idx % 1_000_000
                );
                bytes += s.len() + 4;
                TypedValue::Temporal {
                    raw: s,
                    precision: 6,
                    tz_context: "UTC".to_owned(),
                }
            }
            6 => {
                // Represents an 8 MiB field sent as Unloaded preview (never materialized inline).
                let preview = "{\"kind\":\"synthetic_8mib\",\"preview\":true}".to_owned();
                bytes += preview.len() + 8;
                TypedValue::Unloaded {
                    byte_len: EIGHT_MIB,
                    preview: Some(preview),
                }
            }
            7 => {
                let blob = vec![0xFF, 0x00, 0xFE, (row_idx & 0xFF) as u8];
                bytes += blob.len();
                TypedValue::Blob {
                    total_len: blob.len() as u64,
                    bytes: blob,
                }
            }
            8 => {
                let raw_bytes = b"paid".to_vec();
                bytes += raw_bytes.len() + 17;
                TypedValue::Unknown {
                    raw_bytes,
                    dialect_type: "order_status_enum".to_owned(),
                }
            }
            _ => {
                let s = format!("col_{col}_val_{row_idx}");
                bytes += s.len();
                TypedValue::Text(s)
            }
        };
        values.push(val);
    }

    (TypedRow { values }, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn synthetic_stream_obeys_row_and_byte_caps_and_emits_terminal_event() {
        let reg = SyntheticStreamRegistry::new();
        let run_id = reg.start_stream(1200, 20).expect("start stream");

        let ev0 = reg.next_events(run_id, 0).await.expect("initial events");
        assert_eq!(ev0.len(), 2);
        assert_eq!(ev0[1].state, RunState::Streaming);

        let mut cursor = 0u64;
        let mut total = 0u64;
        let mut batches = 0u64;
        loop {
            let batch = reg
                .read_batch(run_id, cursor, 512, 1024 * 1024)
                .expect("read batch");
            assert!(batch.rows.len() <= 512);
            assert!(batch.approx_bytes <= 1024 * 1024);
            if batches == 0 {
                assert_eq!(batch.columns.len(), 20);
            }
            total += batch.rows.len() as u64;
            cursor += batch.rows.len() as u64;
            batches += 1;
            if batch.is_last {
                break;
            }
        }
        assert_eq!(total, 1200);
        assert_eq!(batches, 3);

        let ev_done = reg
            .next_events(run_id, ev0[1].seq)
            .await
            .expect("terminal event");
        assert_eq!(ev_done.len(), 1);
        assert_eq!(ev_done[0].state, RunState::Completed);
        assert_eq!(ev_done[0].rows_read, 1200);

        // Idempotent re-fetch beyond terminal seq returns empty without blocking.
        let ev_empty = reg
            .next_events(run_id, ev_done[0].seq)
            .await
            .expect("idempotent empty");
        assert!(ev_empty.is_empty());
        assert!(reg.close_stream(run_id));
    }
}
