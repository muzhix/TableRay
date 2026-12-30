use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use tableray_domain::{
    BatchLimits, BrowseSpec, ColumnMeta, ConnectionId, CsvExportMode, CsvNullSentinel, Dialect,
    EngineError, EphemeralCredential, ErrorCategory, ExecutionPhase, ExportFormat, ExportOutcome,
    ExportPreviewSample, ExportScope, ExportSpec, FilterOperator, JsonExportStyle, KnownEffect,
    RunState, SessionPurpose, TaskKind, TaskProgress, TaskStatus, TypedRow, TypedValue,
    validate_sql_identifier,
};

use crate::CoreEngineFacade;
use crate::connection::connect_request_from_profile_with_ssh;

const JS_MAX_SAFE_INT: i64 = 9_007_199_254_740_991;
const JS_MAX_SAFE_UINT: u64 = 9_007_199_254_740_991;

/// Produces a live encoding preview showing `NULL`, `""`, formula text, negative decimal,
/// `UInt64::MAX`, and UTF-8 text so users see exact output semantics before exporting.
#[must_use]
pub fn preview_export_sample(format: &ExportFormat) -> ExportPreviewSample {
    let columns = vec![
        ColumnMeta {
            ordinal: 0,
            name: "id".to_owned(),
            dialect_type: "bigint unsigned".to_owned(),
            nullable: false,
        },
        ColumnMeta {
            ordinal: 1,
            name: "note".to_owned(),
            dialect_type: "text".to_owned(),
            nullable: true,
        },
        ColumnMeta {
            ordinal: 2,
            name: "amount".to_owned(),
            dialect_type: "decimal(18,2)".to_owned(),
            nullable: false,
        },
    ];
    let rows = vec![
        TypedRow {
            values: vec![
                TypedValue::UInt64(u64::MAX),
                TypedValue::Null,
                TypedValue::Decimal {
                    raw: "-42.50".to_owned(),
                    scale: 2,
                },
            ],
        },
        TypedRow {
            values: vec![
                TypedValue::Int64(2),
                TypedValue::EmptyString,
                TypedValue::Decimal {
                    raw: "100.00".to_owned(),
                    scale: 2,
                },
            ],
        },
        TypedRow {
            values: vec![
                TypedValue::Int64(3),
                TypedValue::Text("=SUM(A1:A2),\"中文\"".to_owned()),
                TypedValue::Decimal {
                    raw: "0.01".to_owned(),
                    scale: 2,
                },
            ],
        },
    ];

    let mut buf = Vec::new();
    let _ = encode_rows_to_writer(&mut buf, &columns, &rows, format);
    let preview_text = String::from_utf8_lossy(&buf).into_owned();

    let mut warnings = Vec::new();
    match format {
        ExportFormat::Csv {
            mode: CsvExportMode::SpreadsheetSafe,
            ..
        } => {
            warnings.push(
                "已启用电子表格安全转义模式：以 = + - @ 制表符开头的文本将加前缀单引号，不可无损往返导入；纯数值负数保持数值语义。"
                    .to_owned(),
            );
        }
        ExportFormat::Csv {
            mode: CsvExportMode::Rfc4180Lossless,
            null_sentinel,
            ..
        } => {
            let null_desc = match null_sentinel {
                CsvNullSentinel::EmptyUnquoted => "未加引号空字段",
                CsvNullSentinel::Custom { token } => token.as_str(),
            };
            warnings.push(format!(
                "RFC 4180 原始无损交换模式：NULL 输出为 {null_desc}，空字符串输出为 \"\"。"
            ));
        }
        ExportFormat::Json {
            preserve_big_numbers_as_string: false,
            ..
        } => {
            warnings.push(
                "未启用大整数/高精度小数字符串保真：超 2^53-1 整数或高精度 DECIMAL 在部分 JSON 解析器中可能丢失精度。"
                    .to_owned(),
            );
        }
        ExportFormat::Json { .. } => {}
    }

    ExportPreviewSample {
        preview_text,
        warnings,
    }
}

/// Executes a formal atomic export task tracked in `task_jobs` & `execution_receipts`,
/// writing into a `0600` temp file in the target directory, calling `sync_all()`, and
/// atomically renaming on completion.
pub async fn run_export_task(
    facade: &CoreEngineFacade,
    spec: ExportSpec,
    target_path: &Path,
    credential: Option<EphemeralCredential>,
    ssh_credential: Option<EphemeralCredential>,
) -> Result<ExportOutcome, EngineError> {
    let parent = target_path.parent().ok_or_else(|| {
        EngineError::new(
            ErrorCategory::Constraint,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "导出目标路径缺少父目录。",
            "请通过系统文件面板重新选择有效导出路径。",
        )
    })?;
    fs::create_dir_all(parent).map_err(|e| {
        EngineError::new(
            ErrorCategory::Internal,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!("无法准备导出目录：{e}"),
            "请检查目录权限与可用磁盘空间。",
        )
    })?;

    let (conn_id, scope_summary) = describe_export_scope(&spec);
    let started = Instant::now();
    let task = facade.store().create_task_job(
        TaskKind::Export,
        conn_id,
        None,
        scope_summary,
        TaskProgress {
            rows_processed: 0,
            total_rows_estimate: None,
            bytes_written: 0,
            elapsed_ms: 0,
            phase_label: "正在准备流式导出".to_owned(),
        },
    )?;
    let cancel_flag = facade.tasks.register_cancellable(task.task_id.clone());

    let tmp_path = parent.join(format!(".tableray-export-{}.tmp", ulid::Ulid::new()));
    let exec_res = execute_export_to_temp(
        facade,
        &task.task_id,
        &spec,
        &tmp_path,
        credential,
        ssh_credential,
        Arc::clone(&cancel_flag),
        started,
    )
    .await;

    facade.tasks.unregister(&task.task_id);

    match exec_res {
        Ok((rows_written, bytes_written, cancelled)) => {
            if cancelled {
                let _ = fs::remove_file(&tmp_path);
                let _ = facade.store().finish_task_job(
                    &task.task_id,
                    TaskStatus::Cancelled,
                    TaskProgress {
                        rows_processed: rows_written,
                        total_rows_estimate: None,
                        bytes_written: 0,
                        elapsed_ms: started.elapsed().as_millis() as u64,
                        phase_label: "导出已取消，临时文件已清理".to_owned(),
                    },
                );
                let _ = facade.store().record_execution_receipt(
                    task.task_id.clone(),
                    1,
                    "cancelled".to_owned(),
                    format!("用户取消导出（已清理临时文件，原目标文件不受影响，中途已处理 {rows_written} 行）"),
                    Some(ErrorCategory::Cancelled),
                    None,
                    None,
                    true,
                    None,
                );
                return Ok(ExportOutcome {
                    task_id: task.task_id,
                    rows_written,
                    bytes_written: 0,
                    output_path: target_path.display().to_string(),
                    cancelled: true,
                });
            }

            if let Err(err) = fs::rename(&tmp_path, target_path) {
                let _ = fs::remove_file(&tmp_path);
                let eng_err = EngineError::new(
                    ErrorCategory::Internal,
                    ExecutionPhase::Commit,
                    KnownEffect::None,
                    true,
                    format!("原子替换目标导出文件失败：{err}"),
                    "请检查目标目录写入权限；既有同名文件未被损毁。",
                );
                record_export_failure(facade, &task.task_id, rows_written, started, &eng_err);
                return Err(eng_err);
            }

            let summary = format!("已导出 {rows_written} 行（{bytes_written} 字节）");
            let _ = facade.store().finish_task_job(
                &task.task_id,
                TaskStatus::Succeeded,
                TaskProgress {
                    rows_processed: rows_written,
                    total_rows_estimate: Some(rows_written),
                    bytes_written,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    phase_label: summary.clone(),
                },
            );
            let _ = facade.store().record_execution_receipt(
                task.task_id.clone(),
                1,
                "export_complete".to_owned(),
                summary,
                None,
                None,
                None,
                true,
                None,
            );

            Ok(ExportOutcome {
                task_id: task.task_id,
                rows_written,
                bytes_written,
                output_path: target_path.display().to_string(),
                cancelled: false,
            })
        }
        Err(err) => {
            let _ = fs::remove_file(&tmp_path);
            record_export_failure(facade, &task.task_id, 0, started, &err);
            Err(err)
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_export_to_temp(
    facade: &CoreEngineFacade,
    task_id: &str,
    spec: &ExportSpec,
    tmp_path: &Path,
    credential: Option<EphemeralCredential>,
    ssh_credential: Option<EphemeralCredential>,
    cancel_flag: Arc<AtomicBool>,
    started: Instant,
) -> Result<(u64, u64, bool), EngineError> {
    let file = create_private_temp_file(tmp_path)?;
    let mut writer = CountingBufWriter::new(file);

    match &spec.scope {
        ExportScope::Selection { columns, rows, .. }
        | ExportScope::LoadedBuffer { columns, rows, .. } => {
            let mut encoder = StreamRowEncoder::new(&spec.format, columns);
            encoder.write_start(&mut writer)?;
            let mut count = 0_u64;
            for row in rows {
                if cancel_flag.load(Ordering::SeqCst) {
                    return Ok((count, writer.bytes_written(), true));
                }
                encoder.write_row(&mut writer, row)?;
                count += 1;
                if count.is_multiple_of(4096) {
                    let _ = facade.store().update_task_progress(
                        task_id,
                        TaskProgress {
                            rows_processed: count,
                            total_rows_estimate: Some(rows.len() as u64),
                            bytes_written: writer.bytes_written(),
                            elapsed_ms: started.elapsed().as_millis() as u64,
                            phase_label: format!("正在写出第 {count} 行"),
                        },
                    );
                }
            }
            encoder.write_end(&mut writer)?;
            let bytes = writer.finish_and_sync()?;
            Ok((count, bytes, false))
        }
        ExportScope::FullTableBrowse {
            connection_id,
            config_revision,
            browse_spec,
        } => {
            let profile = load_checked_profile(facade, connection_id, *config_revision)?;
            let sql = build_unpaginated_browse_sql(profile.dialect, browse_spec)?;
            let cred = credential.ok_or_else(missing_cred_err)?;
            stream_sql_into_writer(
                facade,
                task_id,
                &profile,
                browse_spec.target.database.clone(),
                browse_spec.target.schema.clone(),
                sql,
                &spec.format,
                cred,
                ssh_credential,
                cancel_flag,
                started,
                writer,
            )
            .await
        }
        ExportScope::FullConfirmedQuery {
            connection_id,
            config_revision,
            database,
            schema,
            confirmed_sql,
        } => {
            let profile = load_checked_profile(facade, connection_id, *config_revision)?;
            let cred = credential.ok_or_else(missing_cred_err)?;
            stream_sql_into_writer(
                facade,
                task_id,
                &profile,
                database.clone(),
                schema.clone(),
                confirmed_sql.clone(),
                &spec.format,
                cred,
                ssh_credential,
                cancel_flag,
                started,
                writer,
            )
            .await
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn stream_sql_into_writer(
    facade: &CoreEngineFacade,
    task_id: &str,
    profile: &tableray_domain::ConnectionProfile,
    database: String,
    schema: Option<String>,
    sql: String,
    format: &ExportFormat,
    credential: EphemeralCredential,
    ssh_credential: Option<EphemeralCredential>,
    cancel_flag: Arc<AtomicBool>,
    started: Instant,
    mut writer: CountingBufWriter<File>,
) -> Result<(u64, u64, bool), EngineError> {
    let connect_req = connect_request_from_profile_with_ssh(
        profile,
        credential,
        ssh_credential,
        Some(database),
        schema,
        SessionPurpose::Browse,
    );
    let sess = facade.open_session(connect_req).await?;

    // Full streaming export: unbounded rows, full cells (no Unloaded truncation), strict 2-batch backpressure.
    let limits = BatchLimits {
        max_rows: facade.config().batch_max_rows,
        max_bytes: facade.config().batch_max_bytes,
        max_total_rows: None,
        preview_threshold_bytes: usize::MAX,
    };

    let run = match facade.start_query_with_limits(sess.session_id, sql, limits) {
        Ok(r) => r,
        Err(err) => {
            let _ = facade.close_session(sess.session_id).await;
            return Err(err);
        }
    };

    let mut encoder: Option<StreamRowEncoder> = None;
    let mut rows_written = 0_u64;
    let mut cancelled = false;
    let mut write_err: Option<EngineError> = None;

    while let Some(batch) = match facade.read_next_live_batch(run.run_id).await {
        Ok(b) => b,
        Err(err) => {
            facade.close_result(run.run_id);
            let _ = facade.close_session(sess.session_id).await;
            return Err(err);
        }
    } {
        if cancel_flag.load(Ordering::SeqCst) {
            cancelled = true;
            let _ = facade.cancel_run(run.run_id).await;
            break;
        }

        if encoder.is_none() && !batch.columns.is_empty() {
            let mut enc = StreamRowEncoder::new(format, &batch.columns);
            if let Err(err) = enc.write_start(&mut writer) {
                write_err = Some(err);
                let _ = facade.cancel_run(run.run_id).await;
                break;
            }
            encoder = Some(enc);
        }

        if let Some(enc) = encoder.as_mut() {
            for row in &batch.rows {
                if let Err(err) = enc.write_row(&mut writer, row) {
                    write_err = Some(err);
                    break;
                }
                rows_written += 1;
                if rows_written.is_multiple_of(4096) {
                    let _ = facade.store().update_task_progress(
                        task_id,
                        TaskProgress {
                            rows_processed: rows_written,
                            total_rows_estimate: None,
                            bytes_written: writer.bytes_written(),
                            elapsed_ms: started.elapsed().as_millis() as u64,
                            phase_label: format!("流式导出中：已写 {rows_written} 行"),
                        },
                    );
                }
            }
            if write_err.is_some() {
                let _ = facade.cancel_run(run.run_id).await;
                break;
            }
        }
        drop(batch);
    }

    // Drain terminal event so session cleans up deterministically.
    let mut last_seq = 0_u64;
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

    let run_err = facade.live_run_error(run.run_id);
    facade.close_result(run.run_id);
    let _ = facade.close_session(sess.session_id).await;

    if let Some(err) = write_err {
        return Err(err);
    }
    if cancelled || terminal_state == RunState::Cancelled {
        return Ok((rows_written, 0, true));
    }
    if terminal_state == RunState::Failed || terminal_state == RunState::UnknownAfterDisconnect {
        return Err(run_err.unwrap_or_else(|| {
            EngineError::new(
                ErrorCategory::Network,
                ExecutionPhase::Stream,
                KnownEffect::None,
                true,
                "全量流式导出在读取阶段中断，已清理临时文件并保留既有目标文件。",
                "请检查网络连接后重新导出。",
            )
        }));
    }

    if let Some(mut enc) = encoder {
        enc.write_end(&mut writer)?;
    }
    let bytes = writer.finish_and_sync()?;
    Ok((rows_written, bytes, false))
}

/// Pure streaming row encoder decoupled from files so unit tests can inject bounded/failing writers.
pub struct StreamRowEncoder {
    format: ExportFormat,
    columns: Vec<ColumnMeta>,
    json_keys: Vec<String>,
    row_index: u64,
}

impl StreamRowEncoder {
    #[must_use]
    pub fn new(format: &ExportFormat, columns: &[ColumnMeta]) -> Self {
        let json_keys = deduplicate_column_names(columns);
        Self {
            format: format.clone(),
            columns: columns.to_vec(),
            json_keys,
            row_index: 0,
        }
    }

    pub fn write_start<W: Write>(&mut self, out: &mut W) -> Result<(), EngineError> {
        match &self.format {
            ExportFormat::Csv {
                include_header: true,
                delimiter,
                ..
            } => {
                for (i, col) in self.columns.iter().enumerate() {
                    if i > 0 {
                        write_io(out.write_all(&[*delimiter]))?;
                    }
                    write_io(write_csv_escaped_str(out, &col.name, *delimiter))?;
                }
                write_io(out.write_all(b"\r\n"))?;
            }
            ExportFormat::Csv {
                include_header: false,
                ..
            } => {}
            ExportFormat::Json {
                style: JsonExportStyle::JsonArray,
                ..
            } => {
                write_io(out.write_all(b"[\n"))?;
            }
            ExportFormat::Json {
                style: JsonExportStyle::Ndjson,
                ..
            } => {}
        }
        Ok(())
    }

    pub fn write_row<W: Write>(&mut self, out: &mut W, row: &TypedRow) -> Result<(), EngineError> {
        match &self.format {
            ExportFormat::Csv {
                mode,
                null_sentinel,
                delimiter,
                ..
            } => {
                for (i, cell) in row.values.iter().enumerate() {
                    if i > 0 {
                        write_io(out.write_all(&[*delimiter]))?;
                    }
                    write_io(write_csv_cell(out, cell, *mode, null_sentinel, *delimiter))?;
                }
                write_io(out.write_all(b"\r\n"))?;
            }
            ExportFormat::Json {
                style,
                preserve_big_numbers_as_string,
            } => {
                if *style == JsonExportStyle::JsonArray {
                    if self.row_index > 0 {
                        write_io(out.write_all(b",\n"))?;
                    }
                    write_io(out.write_all(b"  "))?;
                }
                write_io(write_json_row(
                    out,
                    &self.json_keys,
                    row,
                    *preserve_big_numbers_as_string,
                ))?;
                if *style == JsonExportStyle::Ndjson {
                    write_io(out.write_all(b"\n"))?;
                }
            }
        }
        self.row_index += 1;
        Ok(())
    }

    pub fn write_end<W: Write>(&mut self, out: &mut W) -> Result<(), EngineError> {
        if let ExportFormat::Json {
            style: JsonExportStyle::JsonArray,
            ..
        } = &self.format
        {
            if self.row_index > 0 {
                write_io(out.write_all(b"\n"))?;
            }
            write_io(out.write_all(b"]\n"))?;
        }
        Ok(())
    }
}

pub fn encode_rows_to_writer<W: Write>(
    out: &mut W,
    columns: &[ColumnMeta],
    rows: &[TypedRow],
    format: &ExportFormat,
) -> Result<(), EngineError> {
    let mut enc = StreamRowEncoder::new(format, columns);
    enc.write_start(out)?;
    for row in rows {
        enc.write_row(out, row)?;
    }
    enc.write_end(out)
}

fn write_csv_cell<W: Write>(
    out: &mut W,
    value: &TypedValue,
    mode: CsvExportMode,
    null_sentinel: &CsvNullSentinel,
    delimiter: u8,
) -> std::io::Result<()> {
    match value {
        TypedValue::Null | TypedValue::DbDefault => match null_sentinel {
            CsvNullSentinel::EmptyUnquoted => Ok(()),
            CsvNullSentinel::Custom { token } => write_csv_escaped_str(out, token, delimiter),
        },
        TypedValue::EmptyString => out.write_all(b"\"\""),
        // Pure database numbers keep numeric representation even in SpreadsheetSafe mode.
        TypedValue::Int64(v) => write!(out, "{v}"),
        TypedValue::UInt64(v) => write!(out, "{v}"),
        TypedValue::Decimal { raw, .. } => write_csv_escaped_str(out, raw, delimiter),
        TypedValue::Temporal { raw, .. } => write_csv_escaped_str(out, raw, delimiter),
        TypedValue::Text(s) => write_csv_text_cell(out, s, mode, delimiter),
        TypedValue::Unloaded { preview, .. } => {
            if let Some(p) = preview {
                write_csv_text_cell(out, p, mode, delimiter)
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

fn write_csv_text_cell<W: Write>(
    out: &mut W,
    s: &str,
    mode: CsvExportMode,
    delimiter: u8,
) -> std::io::Result<()> {
    if mode == CsvExportMode::SpreadsheetSafe && needs_spreadsheet_formula_escape(s) {
        let mut prefixed = String::with_capacity(s.len() + 1);
        prefixed.push('\'');
        prefixed.push_str(s);
        return write_csv_escaped_str(out, &prefixed, delimiter);
    }
    write_csv_escaped_str(out, s, delimiter)
}

fn needs_spreadsheet_formula_escape(s: &str) -> bool {
    let trimmed = s.trim_start_matches(' ');
    matches!(
        trimmed.as_bytes().first(),
        Some(b'=' | b'+' | b'-' | b'@' | b'\t' | b'\r')
    )
}

fn write_csv_escaped_str<W: Write>(out: &mut W, s: &str, delimiter: u8) -> std::io::Result<()> {
    let needs_quote = s
        .as_bytes()
        .iter()
        .any(|&b| b == delimiter || matches!(b, b'"' | b'\n' | b'\r'));
    if !needs_quote {
        return out.write_all(s.as_bytes());
    }
    out.write_all(b"\"")?;
    for &byte in s.as_bytes() {
        if byte == b'"' {
            out.write_all(b"\"\"")?;
        } else {
            out.write_all(&[byte])?;
        }
    }
    out.write_all(b"\"")
}

fn write_json_row<W: Write>(
    out: &mut W,
    keys: &[String],
    row: &TypedRow,
    preserve_big_numbers_as_string: bool,
) -> std::io::Result<()> {
    out.write_all(b"{")?;
    for (idx, cell) in row.values.iter().enumerate() {
        if idx > 0 {
            out.write_all(b",")?;
        }
        let fallback;
        let key = if let Some(k) = keys.get(idx) {
            k.as_str()
        } else {
            fallback = format!("col_{idx}");
            fallback.as_str()
        };
        serde_json::to_writer(&mut *out, key).map_err(std::io::Error::other)?;
        out.write_all(b":")?;
        write_json_value(out, cell, preserve_big_numbers_as_string)?;
    }
    out.write_all(b"}")
}

fn write_json_value<W: Write>(
    out: &mut W,
    value: &TypedValue,
    preserve_big_numbers_as_string: bool,
) -> std::io::Result<()> {
    match value {
        TypedValue::Null | TypedValue::DbDefault => out.write_all(b"null"),
        TypedValue::EmptyString => out.write_all(b"\"\""),
        TypedValue::Int64(v) => {
            if preserve_big_numbers_as_string && v.unsigned_abs() > JS_MAX_SAFE_INT as u64 {
                serde_json::to_writer(out, &v.to_string()).map_err(std::io::Error::other)
            } else {
                write!(out, "{v}")
            }
        }
        TypedValue::UInt64(v) => {
            if preserve_big_numbers_as_string && *v > JS_MAX_SAFE_UINT {
                serde_json::to_writer(out, &v.to_string()).map_err(std::io::Error::other)
            } else {
                write!(out, "{v}")
            }
        }
        TypedValue::Decimal { raw, .. } => {
            if preserve_big_numbers_as_string {
                serde_json::to_writer(out, raw).map_err(std::io::Error::other)
            } else {
                out.write_all(raw.as_bytes())
            }
        }
        TypedValue::Text(s) | TypedValue::Temporal { raw: s, .. } => {
            serde_json::to_writer(out, s).map_err(std::io::Error::other)
        }
        TypedValue::Unloaded { preview, .. } => match preview {
            Some(p) => serde_json::to_writer(out, p).map_err(std::io::Error::other),
            None => out.write_all(b"null"),
        },
        TypedValue::Blob { bytes, .. }
        | TypedValue::Unknown {
            raw_bytes: bytes, ..
        } => {
            let mut hex = String::with_capacity(2 + bytes.len() * 2);
            hex.push_str("0x");
            for b in bytes {
                use std::fmt::Write as _;
                let _ = write!(&mut hex, "{b:02x}");
            }
            serde_json::to_writer(out, &hex).map_err(std::io::Error::other)
        }
    }
}

fn deduplicate_column_names(columns: &[ColumnMeta]) -> Vec<String> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    let mut out = Vec::with_capacity(columns.len());
    for col in columns {
        let count = counts.entry(col.name.as_str()).or_insert(0);
        *count += 1;
        if *count == 1 {
            out.push(col.name.clone());
        } else {
            out.push(format!("{}_{}", col.name, *count));
        }
    }
    out
}

fn build_unpaginated_browse_sql(
    dialect: Dialect,
    spec: &BrowseSpec,
) -> Result<String, EngineError> {
    validate_sql_identifier(&spec.target.database, "database")?;
    validate_sql_identifier(&spec.target.object_name, "table")?;
    if !spec.filters.is_empty() {
        for f in &spec.filters {
            validate_sql_identifier(&f.column_name, "filter column")?;
            if !matches!(
                f.operator,
                FilterOperator::IsNull | FilterOperator::IsNotNull
            ) && f.value.is_none()
            {
                return Err(EngineError::new(
                    ErrorCategory::Constraint,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!("筛选列 `{}` 缺少值。", f.column_name),
                    "请检查筛选条件后再导出。",
                ));
            }
        }
    }

    let q = |ident: &str| match dialect {
        Dialect::MySql84 => format!("`{}`", ident.replace('`', "``")),
        Dialect::Postgres17 => format!("\"{}\"", ident.replace('"', "\"\"")),
    };
    let table_ref = match dialect {
        Dialect::MySql84 => format!(
            "{}.{}",
            q(&spec.target.database),
            q(&spec.target.object_name)
        ),
        Dialect::Postgres17 => {
            let schema = spec.target.schema.as_deref().unwrap_or("public");
            validate_sql_identifier(schema, "schema")?;
            format!("{}.{}", q(schema), q(&spec.target.object_name))
        }
    };

    let mut sql = format!("SELECT * FROM {table_ref}");
    if !spec.filters.is_empty() {
        let mut clauses = Vec::with_capacity(spec.filters.len());
        for f in &spec.filters {
            let col = q(&f.column_name);
            let clause = match f.operator {
                FilterOperator::IsNull => format!("{col} IS NULL"),
                FilterOperator::IsNotNull => format!("{col} IS NOT NULL"),
                op => {
                    let sql_op = match op {
                        FilterOperator::Eq => "=",
                        FilterOperator::NotEq => "<>",
                        FilterOperator::Lt => "<",
                        FilterOperator::Lte => "<=",
                        FilterOperator::Gt => ">",
                        FilterOperator::Gte => ">=",
                        FilterOperator::Like => "LIKE",
                        FilterOperator::ILike => match dialect {
                            Dialect::MySql84 => "LIKE",
                            Dialect::Postgres17 => "ILIKE",
                        },
                        FilterOperator::IsNull | FilterOperator::IsNotNull => unreachable!(),
                    };
                    let lit = format_sql_literal_safe(f.value.as_ref().unwrap())?;
                    format!("{col} {sql_op} {lit}")
                }
            };
            clauses.push(clause);
        }
        sql.push_str(" WHERE ");
        sql.push_str(&clauses.join(" AND "));
    }
    if !spec.sorts.is_empty() {
        let mut parts = Vec::with_capacity(spec.sorts.len());
        for s in &spec.sorts {
            validate_sql_identifier(&s.column_name, "sort column")?;
            let dir = if s.ascending { "ASC" } else { "DESC" };
            parts.push(format!("{} {dir}", q(&s.column_name)));
        }
        sql.push_str(" ORDER BY ");
        sql.push_str(&parts.join(", "));
    }
    Ok(sql)
}

fn format_sql_literal_safe(val: &TypedValue) -> Result<String, EngineError> {
    match val {
        TypedValue::Int64(v) => Ok(v.to_string()),
        TypedValue::UInt64(v) => Ok(v.to_string()),
        TypedValue::Decimal { raw, .. } => Ok(raw.clone()),
        TypedValue::EmptyString => Ok("''".to_owned()),
        TypedValue::Text(s) | TypedValue::Temporal { raw: s, .. } => {
            Ok(format!("'{}'", s.replace('\'', "''")))
        }
        _ => Err(EngineError::new(
            ErrorCategory::Constraint,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "导出筛选条件包含不支持的值类型。",
            "请调整筛选条件后重试。",
        )),
    }
}

fn describe_export_scope(spec: &ExportSpec) -> (ConnectionId, String) {
    let fmt_label = match &spec.format {
        ExportFormat::Csv {
            mode: CsvExportMode::Rfc4180Lossless,
            ..
        } => "CSV (RFC 4180)",
        ExportFormat::Csv {
            mode: CsvExportMode::SpreadsheetSafe,
            ..
        } => "CSV (电子表格安全)",
        ExportFormat::Json {
            style: JsonExportStyle::JsonArray,
            ..
        } => "JSON",
        ExportFormat::Json {
            style: JsonExportStyle::Ndjson,
            ..
        } => "NDJSON",
    };

    match &spec.scope {
        ExportScope::Selection { rows, .. } => (
            ConnectionId("local_export".to_owned()),
            format!(
                "导出选区 {} 行 → {fmt_label} ({})",
                rows.len(),
                spec.target_label
            ),
        ),
        ExportScope::LoadedBuffer {
            rows, is_truncated, ..
        } => {
            let trunc = if *is_truncated {
                "，已截断非全量"
            } else {
                ""
            };
            (
                ConnectionId("local_export".to_owned()),
                format!(
                    "导出当前已读 {} 行{trunc} → {fmt_label} ({})",
                    rows.len(),
                    spec.target_label
                ),
            )
        }
        ExportScope::FullTableBrowse {
            connection_id,
            browse_spec,
            ..
        } => (
            connection_id.clone(),
            format!(
                "全量流式导出 {}.{} → {fmt_label}",
                browse_spec.target.database, browse_spec.target.object_name
            ),
        ),
        ExportScope::FullConfirmedQuery {
            connection_id,
            database,
            ..
        } => (
            connection_id.clone(),
            format!("已确认 SQL 全量流式导出 {database} → {fmt_label}"),
        ),
    }
}

fn load_checked_profile(
    facade: &CoreEngineFacade,
    connection_id: &ConnectionId,
    expected_rev: u64,
) -> Result<tableray_domain::ConnectionProfile, EngineError> {
    let profile = facade
        .store()
        .get_profile(&connection_id.0)?
        .ok_or_else(|| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!("未找到连接配置 {}。", connection_id.0),
                "请刷新连接列表后重试。",
            )
        })?;
    if profile.config_revision != expected_rev {
        return Err(EngineError::new(
            ErrorCategory::Conflict,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "连接配置修订号已变更，请重新确认导出目标。",
            "重新打开导出面板即可绑定最新连接配置。",
        ));
    }
    Ok(profile)
}

fn missing_cred_err() -> EngineError {
    EngineError::new(
        ErrorCategory::Auth,
        ExecutionPhase::Connect,
        KnownEffect::None,
        false,
        "全量流式导出需要连接凭据。",
        "请确认 Keychain 已解锁并重试。",
    )
}

fn record_export_failure(
    facade: &CoreEngineFacade,
    task_id: &str,
    rows_written: u64,
    started: Instant,
    err: &EngineError,
) {
    let _ = facade.store().finish_task_job(
        task_id,
        TaskStatus::Failed,
        TaskProgress {
            rows_processed: rows_written,
            total_rows_estimate: None,
            bytes_written: 0,
            elapsed_ms: started.elapsed().as_millis() as u64,
            phase_label: "导出失败（临时文件已清理）".to_owned(),
        },
    );
    let _ = facade.store().record_execution_receipt(
        task_id.to_owned(),
        1,
        "export_failed".to_owned(),
        err.ui_detail.clone(),
        Some(err.category),
        err.server_code,
        err.sqlstate.clone(),
        err.safe_to_retry,
        Some(err.next_action.clone()),
    );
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
            true,
            format!("无法创建导出临时文件：{e}"),
            "请检查目标目录写入权限与磁盘剩余空间。",
        )
    })
}

fn write_io(res: std::io::Result<()>) -> Result<(), EngineError> {
    res.map_err(|e| {
        EngineError::new(
            ErrorCategory::Internal,
            ExecutionPhase::Stream,
            KnownEffect::None,
            true,
            format!("写出导出文件时发生 I/O 错误：{e}"),
            "请检查可用磁盘空间与目录权限；既有目标文件未被损毁。",
        )
    })
}

struct CountingBufWriter<W: Write> {
    inner: BufWriter<W>,
    bytes: u64,
}

impl<W: Write> CountingBufWriter<W> {
    fn new(w: W) -> Self {
        Self {
            inner: BufWriter::with_capacity(64 * 1024, w),
            bytes: 0,
        }
    }

    const fn bytes_written(&self) -> u64 {
        self.bytes
    }
}

impl CountingBufWriter<File> {
    fn finish_and_sync(mut self) -> Result<u64, EngineError> {
        write_io(self.inner.flush())?;
        let file = self.inner.into_inner().map_err(|e| {
            EngineError::new(
                ErrorCategory::Internal,
                ExecutionPhase::Commit,
                KnownEffect::None,
                true,
                format!("刷新导出缓冲区失败：{}", e.error()),
                "请检查可用磁盘空间；既有目标文件未被损毁。",
            )
        })?;
        write_io(file.sync_all())?;
        Ok(self.bytes)
    }
}

impl<W: Write> Write for CountingBufWriter<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.bytes += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FailingDiskWriter {
        remaining: usize,
    }

    impl Write for FailingDiskWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if self.remaining == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::StorageFull,
                    "simulated ENOSPC disk full",
                ));
            }
            let take = buf.len().min(self.remaining);
            self.remaining -= take;
            Ok(take)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn csv_spreadsheet_safe_escapes_formulas_without_corrupting_negative_numbers() {
        let fmt = ExportFormat::Csv {
            mode: CsvExportMode::SpreadsheetSafe,
            null_sentinel: CsvNullSentinel::Custom {
                token: "\\N".to_owned(),
            },
            include_header: true,
            delimiter: b',',
        };
        let preview = preview_export_sample(&fmt);
        assert!(preview.preview_text.contains("\\N"));
        assert!(preview.preview_text.contains("\"\""));
        // Negative decimal must stay numeric (-42.50), NOT '-42.50!
        assert!(preview.preview_text.contains(",-42.50\r\n"));
        // Formula text must be prefixed with single quote!
        assert!(
            preview
                .preview_text
                .contains("\"'=SUM(A1:A2),\"\"中文\"\"\"")
        );
    }

    #[test]
    fn json_preserves_big_integers_and_decimals_and_deduplicates_duplicate_columns() {
        let cols = vec![
            ColumnMeta {
                ordinal: 0,
                name: "v".to_owned(),
                dialect_type: "bigint".to_owned(),
                nullable: false,
            },
            ColumnMeta {
                ordinal: 1,
                name: "v".to_owned(),
                dialect_type: "decimal".to_owned(),
                nullable: true,
            },
        ];
        let rows = vec![TypedRow {
            values: vec![
                TypedValue::UInt64(u64::MAX),
                TypedValue::Decimal {
                    raw: "12.3400".to_owned(),
                    scale: 4,
                },
            ],
        }];
        let mut buf = Vec::new();
        encode_rows_to_writer(
            &mut buf,
            &cols,
            &rows,
            &ExportFormat::Json {
                style: JsonExportStyle::Ndjson,
                preserve_big_numbers_as_string: true,
            },
        )
        .expect("encode ndjson");
        let text = String::from_utf8(buf).expect("utf8");
        assert_eq!(
            text.trim(),
            "{\"v\":\"18446744073709551615\",\"v_2\":\"12.3400\"}"
        );
    }

    #[test]
    fn simulated_disk_full_returns_error_and_leaves_preexisting_target_untouched() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("existing.csv");
        fs::write(&target, b"ORIGINAL_SAFE_CONTENT\n").expect("seed target");

        let cols = vec![ColumnMeta {
            ordinal: 0,
            name: "col".to_owned(),
            dialect_type: "text".to_owned(),
            nullable: false,
        }];
        let rows = vec![TypedRow {
            values: vec![TypedValue::Text("A".repeat(1024))],
        }];

        let mut writer = FailingDiskWriter { remaining: 16 };
        let res = encode_rows_to_writer(
            &mut writer,
            &cols,
            &rows,
            &ExportFormat::Csv {
                mode: CsvExportMode::Rfc4180Lossless,
                null_sentinel: CsvNullSentinel::EmptyUnquoted,
                include_header: true,
                delimiter: b',',
            },
        );
        assert!(res.is_err());
        assert_eq!(
            fs::read(&target).expect("read existing"),
            b"ORIGINAL_SAFE_CONTENT\n"
        );
    }
}
