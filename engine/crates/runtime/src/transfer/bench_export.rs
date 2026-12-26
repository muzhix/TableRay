use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tableray_domain::{
    BatchLimits, ColumnMeta, EngineError, ErrorCategory, ExecutionPhase, KnownEffect, RunState,
    TypedRow, TypedValue,
};

use crate::CoreEngineFacade;

/// Summary produced by the M1 streaming CSV export benchmark (`D05`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportBenchSummary {
    pub rows_written: u64,
    pub bytes_written: u64,
    pub output_path: PathBuf,
    pub cancelled: bool,
}

/// Writes a single RFC 4180 CSV field directly into `out`:
/// - `Null` -> unquoted empty field
/// - `EmptyString` -> `""` (lossless round-trip distinct from `Null`)
/// - `Text` / `Decimal` / `Temporal` -> RFC 4180 quoted when containing `,`, `"`, `\n`, `\r`
pub fn write_csv_field_rfc4180<W: Write>(out: &mut W, value: &TypedValue) -> std::io::Result<()> {
    match value {
        TypedValue::Null | TypedValue::DbDefault => Ok(()),
        TypedValue::EmptyString => out.write_all(b"\"\""),
        TypedValue::Int64(v) => write!(out, "{v}"),
        TypedValue::UInt64(v) => write!(out, "{v}"),
        TypedValue::Decimal { raw, .. } => write_escaped_str(out, raw),
        TypedValue::Text(s) => write_escaped_str(out, s),
        TypedValue::Temporal { raw, .. } => write_escaped_str(out, raw),
        TypedValue::Unloaded { preview, .. } => {
            if let Some(p) = preview {
                write_escaped_str(out, p)
            } else {
                Ok(())
            }
        }
        TypedValue::Blob { bytes, .. }
        | TypedValue::Unknown {
            raw_bytes: bytes, ..
        } => {
            out.write_all(b"0x")?;
            for b in bytes {
                write!(out, "{b:02x}")?;
            }
            Ok(())
        }
    }
}

fn write_escaped_str<W: Write>(out: &mut W, s: &str) -> std::io::Result<()> {
    let needs_quote = s
        .as_bytes()
        .iter()
        .any(|&b| matches!(b, b',' | b'"' | b'\n' | b'\r'));
    if !needs_quote {
        return out.write_all(s.as_bytes());
    }
    out.write_all(b"\"")?;
    for byte in s.as_bytes() {
        if *byte == b'"' {
            out.write_all(b"\"\"")?;
        } else {
            out.write_all(&[*byte])?;
        }
    }
    out.write_all(b"\"")
}

fn write_header_row<W: Write>(out: &mut W, columns: &[ColumnMeta]) -> std::io::Result<()> {
    for (idx, col) in columns.iter().enumerate() {
        if idx > 0 {
            out.write_all(b",")?;
        }
        write_escaped_str(out, &col.name)?;
    }
    out.write_all(b"\r\n")
}

fn write_data_row<W: Write>(out: &mut W, row: &TypedRow) -> std::io::Result<()> {
    for (idx, cell) in row.values.iter().enumerate() {
        if idx > 0 {
            out.write_all(b",")?;
        }
        write_csv_field_rfc4180(out, cell)?;
    }
    out.write_all(b"\r\n")
}

/// Streams a read-only query directly to a `0600` temporary file in the same directory
/// as `target_path`, calls `sync_all()`, and atomically renames on completion.
///
/// On cancellation or any error, removes the temporary file and leaves any existing
/// `target_path` completely untouched.
pub async fn stream_query_to_csv_atomic(
    facade: &CoreEngineFacade,
    session_id: u64,
    sql: String,
    target_path: &Path,
    cancel_flag: Option<Arc<AtomicBool>>,
) -> Result<ExportBenchSummary, EngineError> {
    let parent = target_path.parent().ok_or_else(|| {
        EngineError::new(
            ErrorCategory::Internal,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "Export target path has no parent directory.",
            "Choose a valid file path inside an existing directory.",
        )
    })?;
    fs::create_dir_all(parent).map_err(|e| {
        EngineError::new(
            ErrorCategory::Internal,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!("Failed to prepare export directory: {e}"),
            "Check directory permissions and free disk space.",
        )
    })?;

    let tmp_name = format!(".tableray-export-{}.tmp", ulid::Ulid::new());
    let tmp_path = parent.join(tmp_name);

    let file = create_private_temp_file(&tmp_path)?;
    let mut writer = BufWriter::with_capacity(64 * 1024, file);

    // Export mode: unbounded total rows + full untruncated cells, strict 2-batch backpressure.
    let limits = BatchLimits {
        max_rows: facade.config().batch_max_rows,
        max_bytes: facade.config().batch_max_bytes,
        max_total_rows: None,
        preview_threshold_bytes: usize::MAX,
    };

    let run = match facade.start_query_with_limits(session_id, sql, limits) {
        Ok(h) => h,
        Err(err) => {
            drop(writer);
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }
    };

    let mut wrote_header = false;
    let mut rows_written: u64 = 0;
    let mut cancelled = false;
    let mut io_err: Option<std::io::Error> = None;

    while let Some(batch) = match facade.read_next_live_batch(run.run_id).await {
        Ok(b) => b,
        Err(err) => {
            drop(writer);
            let _ = fs::remove_file(&tmp_path);
            facade.close_result(run.run_id);
            return Err(err);
        }
    } {
        if let Some(ref flag) = cancel_flag
            && flag.load(Ordering::SeqCst)
        {
            cancelled = true;
            let _ = facade.cancel_run(run.run_id).await;
            break;
        }

        if !wrote_header && !batch.columns.is_empty() {
            if let Err(err) = write_header_row(&mut writer, &batch.columns) {
                io_err = Some(err);
                let _ = facade.cancel_run(run.run_id).await;
                break;
            }
            wrote_header = true;
        }

        for row in &batch.rows {
            if let Err(err) = write_data_row(&mut writer, row) {
                io_err = Some(err);
                break;
            }
            rows_written += 1;
        }
        if io_err.is_some() {
            let _ = facade.cancel_run(run.run_id).await;
            break;
        }
        // Explicitly release batch heap memory before pulling the next bounded chunk.
        drop(batch);
    }

    // Wait for run to reach terminal state so the session is clean for reuse.
    let mut last_seq = 0;
    let mut terminal_state = RunState::Completed;
    loop {
        let events = facade.next_live_events(run.run_id, last_seq).await?;
        let mut saw_term = false;
        for ev in &events {
            last_seq = last_seq.max(ev.seq);
            if matches!(
                ev.state,
                RunState::Completed
                    | RunState::Truncated
                    | RunState::Failed
                    | RunState::Cancelled
                    | RunState::UnknownAfterDisconnect
            ) {
                terminal_state = ev.state;
                saw_term = true;
            }
        }
        if saw_term || events.is_empty() {
            break;
        }
    }

    let run_error = facade.live_run_error(run.run_id);
    facade.close_result(run.run_id);

    if let Some(err) = io_err {
        drop(writer);
        let _ = fs::remove_file(&tmp_path);
        return Err(EngineError::new(
            ErrorCategory::Internal,
            ExecutionPhase::Stream,
            KnownEffect::None,
            false,
            format!("I/O error while streaming export: {err}"),
            "Verify available disk space and target directory permissions; existing target file was preserved.",
        ));
    }

    if cancelled || terminal_state == RunState::Cancelled {
        drop(writer);
        let _ = fs::remove_file(&tmp_path);
        return Ok(ExportBenchSummary {
            rows_written,
            bytes_written: 0,
            output_path: target_path.to_path_buf(),
            cancelled: true,
        });
    }

    if terminal_state == RunState::Failed {
        drop(writer);
        let _ = fs::remove_file(&tmp_path);
        return Err(run_error.unwrap_or_else(|| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Stream,
                KnownEffect::None,
                false,
                "Export query failed before completion.",
                "Inspect the query error and retry; existing target file was preserved.",
            )
        }));
    }

    writer.flush().map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        EngineError::new(
            ErrorCategory::Internal,
            ExecutionPhase::Commit,
            KnownEffect::None,
            false,
            format!("Failed to flush export temp file: {e}"),
            "Check disk space and retry.",
        )
    })?;

    let file = writer.into_inner().map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        EngineError::new(
            ErrorCategory::Internal,
            ExecutionPhase::Commit,
            KnownEffect::None,
            false,
            format!("Failed to finalize export buffer: {e}"),
            "Check disk space and retry.",
        )
    })?;

    file.sync_all().map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        EngineError::new(
            ErrorCategory::Internal,
            ExecutionPhase::Commit,
            KnownEffect::None,
            false,
            format!("Failed to fsync export temp file: {e}"),
            "Check disk health and retry.",
        )
    })?;
    let bytes_written = file.metadata().map(|m| m.len()).unwrap_or(0);
    drop(file);

    fs::rename(&tmp_path, target_path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        EngineError::new(
            ErrorCategory::Internal,
            ExecutionPhase::Commit,
            KnownEffect::None,
            false,
            format!("Failed to atomically move export temp file into target path: {e}"),
            "Verify target file permissions and retry.",
        )
    })?;

    Ok(ExportBenchSummary {
        rows_written,
        bytes_written,
        output_path: target_path.to_path_buf(),
        cancelled: false,
    })
}

fn create_private_temp_file(path: &Path) -> Result<File, EngineError> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path).map_err(|e| {
        EngineError::new(
            ErrorCategory::Internal,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!("Failed to create 0600 export temp file: {e}"),
            "Verify write permission in the destination directory.",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc4180_distinguishes_null_empty_quotes_commas_and_newlines() {
        let row = TypedRow {
            values: vec![
                TypedValue::Null,
                TypedValue::EmptyString,
                TypedValue::Text("hello, \"TableRay\"\n中文".to_owned()),
                TypedValue::Decimal {
                    raw: "12345.000100".to_owned(),
                    scale: 6,
                },
                TypedValue::UInt64(u64::MAX),
            ],
        };
        let mut buf = Vec::new();
        write_data_row(&mut buf, &row).expect("write csv row");
        let s = String::from_utf8(buf).expect("utf8");
        assert_eq!(
            s,
            ",\"\",\"hello, \"\"TableRay\"\"\n中文\",12345.000100,18446744073709551615\r\n"
        );
    }
}
