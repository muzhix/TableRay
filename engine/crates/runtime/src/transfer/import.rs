use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use tableray_domain::{
    ColumnEditInfo, ConnectionProfile, CsvFormatOptions, DEFAULT_IMPORT_BATCH_ROWS, DatabaseDriver,
    EngineError, EphemeralCredential, ErrorCategory, ExecutionPhase, ImportIssueKind,
    ImportOutcome, ImportPrecheckIssue, ImportPrecheckReport, ImportSpec, KnownEffect,
    MAX_IMPORT_BATCH_ROWS, MAX_PRECHECK_PREVIEW_ROWS, MAX_PRECHECK_SAMPLE_ISSUES,
    RemainingCsvExportOutcome, SafetyProfile, SessionGeneration, SessionPurpose,
    TableEditCapability, TaskKind, TaskProgress, TaskStatus, TypedValue,
    VerificationExpectedSummary, VerificationScope, VerificationSourceKind, WriteApproval,
};
use ulid::Ulid;

use crate::TaskManager;
use crate::connection::connect_request_from_profile_with_ssh;
use crate::storage::LocalStore;
use crate::task::verification::check_apply_gates;

/// Single parsed CSV cell preserving whether the raw CSV field was quoted (to distinguish `NULL` vs `""`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CsvCell {
    pub raw: String,
    pub was_quoted: bool,
}

/// Single parsed CSV record with 1-based physical start/end line numbers and raw record bytes.
#[derive(Debug, Clone)]
pub(crate) struct CsvRecord {
    pub start_line: u64,
    pub end_line: u64,
    pub cells: Vec<CsvCell>,
    pub raw_bytes: Vec<u8>,
}

/// Streaming RFC 4180 CSV parser that handles UTF-8 BOM, quoted fields, `""` escapes,
/// embedded `\n`/`\r\n`, exact 1-based line numbers, and per-cell quote metadata in $O(1)$ memory.
pub(crate) struct StreamingCsvReader<R: BufRead> {
    reader: R,
    delimiter: u8,
    trim_bom: bool,
    started: bool,
    current_line: u64,
    eof: bool,
}

impl<R: BufRead> StreamingCsvReader<R> {
    pub(crate) fn new(reader: R, options: &CsvFormatOptions) -> Self {
        Self {
            reader,
            delimiter: options.delimiter,
            trim_bom: options.trim_bom,
            started: false,
            current_line: 1,
            eof: false,
        }
    }

    pub(crate) fn next_record(&mut self) -> Result<Option<CsvRecord>, EngineError> {
        if self.eof {
            return Ok(None);
        }

        let mut raw_bytes = Vec::new();
        let mut cells = Vec::new();
        let mut field_bytes = Vec::new();
        let mut in_quotes = false;
        let mut field_was_quoted = false;
        let mut at_field_start = true;
        let start_line = self.current_line;
        let mut saw_any_byte = false;

        loop {
            let buf = self.reader.fill_buf().map_err(|err| {
                EngineError::new(
                    ErrorCategory::Internal,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!("读取 CSV 文件失败: {err}"),
                    "请检查文件权限及磁盘状态后重试。",
                )
            })?;

            if buf.is_empty() {
                self.eof = true;
                if !saw_any_byte {
                    return Ok(None);
                }
                if in_quotes {
                    return Err(EngineError::new(
                        ErrorCategory::Syntax,
                        ExecutionPhase::Prepare,
                        KnownEffect::None,
                        false,
                        format!("第 {start_line} 行存在未闭合的双引号字段。"),
                        "请修复 CSV 引号格式后重新预检。",
                    ));
                }
                let text = String::from_utf8(std::mem::take(&mut field_bytes)).map_err(|_| {
                    EngineError::new(
                        ErrorCategory::Syntax,
                        ExecutionPhase::Prepare,
                        KnownEffect::None,
                        false,
                        format!("第 {start_line} 行包含非法 UTF-8 字节序列。"),
                        "请将 CSV 转为 UTF-8 编码后重新导入。",
                    )
                })?;
                cells.push(CsvCell {
                    raw: text,
                    was_quoted: field_was_quoted,
                });
                return Ok(Some(CsvRecord {
                    start_line,
                    end_line: self.current_line,
                    cells,
                    raw_bytes,
                }));
            }

            let mut consumed = 0usize;
            if !self.started {
                self.started = true;
                if self.trim_bom && buf.starts_with(&[0xEF, 0xBB, 0xBF]) {
                    consumed = 3;
                }
            }

            let mut finished_record = false;
            while consumed < buf.len() {
                let b = buf[consumed];
                consumed += 1;
                saw_any_byte = true;
                raw_bytes.push(b);

                if in_quotes {
                    if b == b'"' {
                        // Look ahead for escaped quote `""`
                        let next_byte = if consumed < buf.len() {
                            Some(buf[consumed])
                        } else {
                            // Need to commit consumed and peek next buffer
                            self.reader.consume(consumed);
                            consumed = 0;
                            let next_buf = self.reader.fill_buf().map_err(|err| {
                                EngineError::new(
                                    ErrorCategory::Internal,
                                    ExecutionPhase::Prepare,
                                    KnownEffect::None,
                                    false,
                                    format!("读取 CSV 文件失败: {err}"),
                                    "请重试。",
                                )
                            })?;
                            if next_buf.first() == Some(&b'"') {
                                raw_bytes.push(b'"');
                                field_bytes.push(b'"');
                                self.reader.consume(1);
                                break;
                            }
                            in_quotes = false;
                            break;
                        };

                        if next_byte == Some(b'"') {
                            consumed += 1;
                            raw_bytes.push(b'"');
                            field_bytes.push(b'"');
                        } else {
                            in_quotes = false;
                        }
                    } else {
                        if b == b'\n' {
                            self.current_line += 1;
                        }
                        field_bytes.push(b);
                    }
                } else if at_field_start && b == b'"' {
                    in_quotes = true;
                    field_was_quoted = true;
                    at_field_start = false;
                } else if b == self.delimiter {
                    let text =
                        String::from_utf8(std::mem::take(&mut field_bytes)).map_err(|_| {
                            EngineError::new(
                                ErrorCategory::Syntax,
                                ExecutionPhase::Prepare,
                                KnownEffect::None,
                                false,
                                format!("第 {start_line} 行包含非法 UTF-8 字节序列。"),
                                "请将 CSV 转为 UTF-8 编码后重新导入。",
                            )
                        })?;
                    cells.push(CsvCell {
                        raw: text,
                        was_quoted: field_was_quoted,
                    });
                    field_was_quoted = false;
                    at_field_start = true;
                } else if b == b'\r' {
                    // Wait for following `\n` if present; ignore standalone `\r` in line endings.
                    at_field_start = false;
                } else if b == b'\n' {
                    let text =
                        String::from_utf8(std::mem::take(&mut field_bytes)).map_err(|_| {
                            EngineError::new(
                                ErrorCategory::Syntax,
                                ExecutionPhase::Prepare,
                                KnownEffect::None,
                                false,
                                format!("第 {start_line} 行包含非法 UTF-8 字节序列。"),
                                "请将 CSV 转为 UTF-8 编码后重新导入。",
                            )
                        })?;
                    cells.push(CsvCell {
                        raw: text,
                        was_quoted: field_was_quoted,
                    });
                    self.current_line += 1;
                    finished_record = true;
                    break;
                } else {
                    field_bytes.push(b);
                    at_field_start = false;
                }
            }

            if consumed > 0 {
                self.reader.consume(consumed);
            }

            if finished_record {
                return Ok(Some(CsvRecord {
                    start_line,
                    end_line: self.current_line.saturating_sub(1).max(start_line),
                    cells,
                    raw_bytes,
                }));
            }
        }
    }
}

/// Converts one raw CSV cell into a `TypedValue` honoring `null_sentinel` and quote fidelity.
pub(crate) fn parse_csv_cell_to_typed_value(
    cell: &CsvCell,
    col_info: &ColumnEditInfo,
    options: &CsvFormatOptions,
) -> Result<TypedValue, String> {
    if let Some(sentinel) = options.null_sentinel.as_deref()
        && !cell.was_quoted
        && cell.raw == sentinel
    {
        return Ok(TypedValue::Null);
    }

    if cell.raw.is_empty() {
        if !cell.was_quoted && options.unquoted_empty_is_null {
            return Ok(TypedValue::Null);
        }
        return Ok(TypedValue::EmptyString);
    }

    let dtype = col_info.meta.dialect_type.to_ascii_lowercase();
    let base_type = dtype.split(['(', ' ']).next().unwrap_or(&dtype).trim();

    match base_type {
        "tinyint" | "smallint" | "mediumint" | "int" | "integer" | "bigint" | "int2" | "int4"
        | "int8" => {
            let trimmed = cell.raw.trim();
            if dtype.contains("unsigned") {
                let val = trimmed
                    .parse::<u64>()
                    .map_err(|_| format!("期望无符号整数，实际为 '{}'", cell.raw))?;
                let max_val: u64 = match base_type {
                    "tinyint" => u64::from(u8::MAX),
                    "smallint" | "int2" => u64::from(u16::MAX),
                    "mediumint" => 16_777_215,
                    "int" | "integer" | "int4" => u64::from(u32::MAX),
                    _ => u64::MAX,
                };
                if val > max_val {
                    return Err(format!(
                        "无符号整数 '{}' 超出 {base_type} 范围 (0..={max_val})",
                        cell.raw
                    ));
                }
                Ok(TypedValue::UInt64(val))
            } else {
                let val = trimmed
                    .parse::<i64>()
                    .map_err(|_| format!("期望整数，实际为 '{}'", cell.raw))?;
                let (min_val, max_val): (i64, i64) = match base_type {
                    "tinyint" => (i64::from(i8::MIN), i64::from(i8::MAX)),
                    "smallint" | "int2" => (i64::from(i16::MIN), i64::from(i16::MAX)),
                    "mediumint" => (-8_388_608, 8_388_607),
                    "int" | "integer" | "int4" => (i64::from(i32::MIN), i64::from(i32::MAX)),
                    _ => (i64::MIN, i64::MAX),
                };
                if val < min_val || val > max_val {
                    return Err(format!(
                        "整数 '{}' 超出 {base_type} 范围 ({min_val}..={max_val})",
                        cell.raw
                    ));
                }
                Ok(TypedValue::Int64(val))
            }
        }
        "decimal" | "dec" | "numeric" | "fixed" => {
            let trimmed = cell.raw.trim();
            if !is_valid_decimal_literal(trimmed) {
                return Err(format!("期望十进制数值，实际为 '{}'", cell.raw));
            }
            let scale = trimmed
                .split_once('.')
                .map(|(_, frac)| frac.len().min(255) as u8)
                .unwrap_or(0);
            Ok(TypedValue::Decimal {
                raw: trimmed.to_owned(),
                scale,
            })
        }
        "bool" | "boolean" => {
            let lower = cell.raw.trim().to_ascii_lowercase();
            if matches!(lower.as_str(), "true" | "false" | "t" | "f" | "1" | "0") {
                Ok(TypedValue::Text(cell.raw.trim().to_owned()))
            } else {
                Err(format!(
                    "期望布尔值 (true/false/1/0)，实际为 '{}'",
                    cell.raw
                ))
            }
        }
        "json" | "jsonb" => {
            serde_json::from_str::<serde_json::Value>(&cell.raw)
                .map_err(|_| format!("期望合法 JSON，实际为 '{}'", cell.raw))?;
            Ok(TypedValue::Text(cell.raw.clone()))
        }
        "date" | "datetime" | "timestamp" | "timestamptz" | "time" => {
            let trimmed = cell.raw.trim();
            if !is_plausible_temporal_literal(base_type, trimmed) {
                return Err(format!(
                    "期望合法日期/时间格式 ({base_type})，实际为 '{}'",
                    cell.raw
                ));
            }
            Ok(TypedValue::Temporal {
                raw: trimmed.to_owned(),
                precision: 0,
                tz_context: String::new(),
            })
        }
        _ => Ok(TypedValue::Text(cell.raw.clone())),
    }
}

fn is_plausible_temporal_literal(base_type: &str, s: &str) -> bool {
    if s.len() < 4 || !s.as_bytes()[0].is_ascii_digit() {
        return false;
    }
    match base_type {
        "date" => {
            let parts: Vec<&str> = s.split('-').collect();
            parts.len() == 3
                && parts[0].len() == 4
                && parts[0].bytes().all(|b| b.is_ascii_digit())
                && parts[1].len() == 2
                && parts[1].bytes().all(|b| b.is_ascii_digit())
                && parts[2].len() == 2
                && parts[2].bytes().all(|b| b.is_ascii_digit())
        }
        "time" => {
            s.contains(':')
                && s.bytes().all(|b| {
                    b.is_ascii_digit() || matches!(b, b':' | b'.' | b'+' | b'-' | b'Z' | b'z')
                })
        }
        _ => s.contains('-') && s.bytes().filter(|b| b.is_ascii_digit()).count() >= 6,
    }
}

fn is_valid_decimal_literal(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    let body = s.strip_prefix(['+', '-']).unwrap_or(s);
    if body.is_empty() {
        return false;
    }
    let mut seen_dot = false;
    let mut seen_digit = false;
    for ch in body.chars() {
        if ch.is_ascii_digit() {
            seen_digit = true;
        } else if ch == '.' && !seen_dot {
            seen_dot = true;
        } else {
            return false;
        }
    }
    seen_digit
}

/// Phase-1 pure client-side full-file CSV precheck (`blueprint.md §8.2`, zero DB writes).
pub fn precheck_csv_file(
    spec: &ImportSpec,
    table_cap: &TableEditCapability,
    safety_profile: SafetyProfile,
) -> Result<ImportPrecheckReport, EngineError> {
    let mut sample_issues = Vec::new();
    let mut issue_count = 0u64;

    let mut push_issue = |issue: ImportPrecheckIssue| {
        issue_count += 1;
        if sample_issues.len() < MAX_PRECHECK_SAMPLE_ISSUES {
            sample_issues.push(issue);
        }
    };

    let col_map: HashMap<&str, &ColumnEditInfo> = table_cap
        .columns
        .iter()
        .map(|c| (c.meta.name.as_str(), c))
        .collect();

    if spec.mappings.is_empty() {
        push_issue(ImportPrecheckIssue {
            csv_line_number: 1,
            column_name: None,
            kind: ImportIssueKind::MissingRequiredTargetColumn,
            message: "至少需要映射 1 个目标列。".to_owned(),
        });
    }

    let mut mapped_targets = HashSet::new();
    let mut resolved_mappings: Vec<(usize, &ColumnEditInfo)> = Vec::new();
    for m in &spec.mappings {
        let Some(col_info) = col_map.get(m.target_column_name.as_str()).copied() else {
            push_issue(ImportPrecheckIssue {
                csv_line_number: 1,
                column_name: Some(m.target_column_name.clone()),
                kind: ImportIssueKind::TargetColumnReadOnly,
                message: format!("目标表中不存在列 `{}`。", m.target_column_name),
            });
            continue;
        };
        if col_info.is_generated {
            push_issue(ImportPrecheckIssue {
                csv_line_number: 1,
                column_name: Some(col_info.meta.name.clone()),
                kind: ImportIssueKind::TargetColumnReadOnly,
                message: format!("列 `{}` 为生成列，禁止导入写入。", col_info.meta.name),
            });
            continue;
        }
        if !mapped_targets.insert(col_info.meta.name.as_str()) {
            push_issue(ImportPrecheckIssue {
                csv_line_number: 1,
                column_name: Some(col_info.meta.name.clone()),
                kind: ImportIssueKind::TargetColumnReadOnly,
                message: format!(
                    "目标列 `{}` 被重复映射，每列仅允许映射一次。",
                    col_info.meta.name
                ),
            });
            continue;
        }
        resolved_mappings.push((m.csv_column_index, col_info));
    }

    // Check unmapped NOT NULL columns that have neither default nor auto_increment/identity.
    for col in &table_cap.columns {
        if !col.meta.nullable
            && !col.has_default
            && !col.is_auto_increment_or_identity
            && !col.is_generated
            && !mapped_targets.contains(col.meta.name.as_str())
        {
            push_issue(ImportPrecheckIssue {
                csv_line_number: 1,
                column_name: Some(col.meta.name.clone()),
                kind: ImportIssueKind::MissingRequiredTargetColumn,
                message: format!(
                    "必填列 `{}` 无默认值且非自增，必须在导入映射中提供来源列。",
                    col.meta.name
                ),
            });
        }
    }

    let file = File::open(&spec.csv_path).map_err(|err| {
        EngineError::new(
            ErrorCategory::Internal,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!("无法打开 CSV 文件 '{}': {err}", spec.csv_path),
            "请确认文件路径有效且应用具有读取权限。",
        )
    })?;
    let mut reader = StreamingCsvReader::new(BufReader::new(file), &spec.format);

    let mut csv_headers = Vec::new();
    let mut expected_col_count: Option<usize> = None;
    if spec.format.has_header
        && let Some(header_rec) = reader.next_record()?
    {
        expected_col_count = Some(header_rec.cells.len());
        csv_headers = header_rec.cells.into_iter().map(|c| c.raw).collect();
    }

    let mut total_data_rows = 0u64;
    let mut valid_rows = 0u64;
    let mut preview_rows = Vec::new();

    while let Some(rec) = reader.next_record()? {
        total_data_rows += 1;
        let expected = *expected_col_count.get_or_insert(rec.cells.len());
        let mut row_valid = true;

        if rec.cells.len() != expected {
            row_valid = false;
            push_issue(ImportPrecheckIssue {
                csv_line_number: rec.start_line,
                column_name: None,
                kind: ImportIssueKind::ColumnCountMismatch,
                message: format!(
                    "第 {} 行列数为 {}，与表头/首行列数 {} 不一致。",
                    rec.start_line,
                    rec.cells.len(),
                    expected
                ),
            });
        }

        let mut parsed_row = Vec::with_capacity(resolved_mappings.len());
        for &(csv_idx, col_info) in &resolved_mappings {
            let Some(cell) = rec.cells.get(csv_idx) else {
                row_valid = false;
                parsed_row.push(TypedValue::Null);
                continue;
            };
            match parse_csv_cell_to_typed_value(cell, col_info, &spec.format) {
                Ok(val) => {
                    // Explicit SQL `NULL` in `INSERT (col) VALUES (NULL)` violates `NOT NULL` even when the column has a DEFAULT.
                    if matches!(val, TypedValue::Null) && !col_info.meta.nullable {
                        row_valid = false;
                        push_issue(ImportPrecheckIssue {
                            csv_line_number: rec.start_line,
                            column_name: Some(col_info.meta.name.clone()),
                            kind: ImportIssueKind::NullInNotNullColumn,
                            message: format!(
                                "第 {} 行列 `{}` 为 NULL，但目标列不允许为空（若需使用列默认值请取消映射该列）。",
                                rec.start_line, col_info.meta.name
                            ),
                        });
                    }
                    parsed_row.push(val);
                }
                Err(msg) => {
                    row_valid = false;
                    push_issue(ImportPrecheckIssue {
                        csv_line_number: rec.start_line,
                        column_name: Some(col_info.meta.name.clone()),
                        kind: ImportIssueKind::TypeParseError,
                        message: format!(
                            "第 {} 行列 `{}`: {msg}",
                            rec.start_line, col_info.meta.name
                        ),
                    });
                    parsed_row.push(TypedValue::Text(cell.raw.clone()));
                }
            }
        }

        if row_valid {
            valid_rows += 1;
        }
        if preview_rows.len() < MAX_PRECHECK_PREVIEW_ROWS {
            preview_rows.push(parsed_row);
        }
    }

    let can_proceed =
        issue_count == 0 && total_data_rows > 0 && safety_profile != SafetyProfile::ReadOnlyGuard;

    Ok(ImportPrecheckReport {
        csv_headers,
        total_data_rows,
        valid_rows,
        issue_count,
        sample_issues,
        preview_rows,
        can_proceed,
    })
}

/// Metadata persisted in `execution_receipts.detail_json` so remaining CSV rows can be exported later.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ImportReceiptDetail {
    pub csv_path: String,
    pub format: CsvFormatOptions,
    pub committed_batches: u64,
    pub committed_rows: u64,
    pub failed_batch_index: Option<u64>,
    pub failed_csv_start_line: Option<u64>,
    pub failed_csv_end_line: Option<u64>,
    pub remaining_unimported_rows: u64,
    pub resume_from_data_row_index: u64,
}

/// Phase-2 batched fail-fast parameterized CSV import (`blueprint.md §8.2`, `M4-04`).
#[allow(clippy::too_many_arguments)]
pub async fn start_csv_import_inner(
    store: &LocalStore,
    tasks: &TaskManager,
    driver: &dyn DatabaseDriver,
    profile: &ConnectionProfile,
    spec: &ImportSpec,
    approval: &WriteApproval,
    credential: EphemeralCredential,
    ssh_credential: Option<EphemeralCredential>,
) -> Result<ImportOutcome, EngineError> {
    if profile.safety_profile == SafetyProfile::ReadOnlyGuard {
        return Err(EngineError::new(
            ErrorCategory::Permission,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "ReadOnlyGuard 只读护栏禁止执行 CSV 导入写入。",
            "请切换连接安全护栏后再试。",
        ));
    }

    if profile.config_revision != approval.expected_config_revision
        || profile.config_revision != spec.target.config_revision
    {
        return Err(EngineError::new(
            ErrorCategory::Conflict,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "连接配置修订号已变化，导入任务已取消。",
            "请刷新连接后重新执行预检并导入。",
        ));
    }

    check_apply_gates(store, profile, &spec.target, approval)?;

    let batch_size = if spec.batch_size == 0 {
        DEFAULT_IMPORT_BATCH_ROWS
    } else {
        spec.batch_size.clamp(1, MAX_IMPORT_BATCH_ROWS)
    };

    let started = Instant::now();
    let connect_req = connect_request_from_profile_with_ssh(
        profile,
        credential,
        ssh_credential,
        Some(spec.target.database.clone()),
        spec.target.schema.clone(),
        SessionPurpose::Apply,
    );
    let mut apply_sess = driver.connect(connect_req, SessionGeneration(1)).await?;

    // ADR-0014 zero-roundtrip engine write hard-gating: verify handshake-cached CapabilityMatrix
    // before starting any precheck or batch insert.
    if let Some(caps) = apply_sess.cached_capability_matrix()
        && !caps.import_data.is_writable()
    {
        let _ = apply_sess.close().await;
        let reason = match caps.import_data {
            tableray_domain::CapabilityLevel::Unavailable { reason } => reason,
            _ => format!(
                "目标服务端 {}（{:?}）不支持数据导入写入（import_data = {:?}）。",
                caps.server_version, caps.support_tier, caps.import_data
            ),
        };
        return Err(EngineError::new(
            ErrorCategory::Permission,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            reason,
            "请切换至受支持的可写数据库实例后重试导入。",
        ));
    }

    let table_cap = match apply_sess
        .describe_table_edit_capability(&spec.target)
        .await
    {
        Ok(cap) => cap,
        Err(err) => {
            let _ = apply_sess.close().await;
            return Err(err);
        }
    };

    // Re-run fast precheck off the async executor to guarantee zero schema drift & obtain total row count.
    let spec_for_precheck = spec.clone();
    let cap_for_precheck = table_cap.clone();
    let safety_for_precheck = profile.safety_profile;
    let precheck = match tokio::task::spawn_blocking(move || {
        precheck_csv_file(&spec_for_precheck, &cap_for_precheck, safety_for_precheck)
    })
    .await
    {
        Ok(Ok(r)) => r,
        Ok(Err(err)) => {
            let _ = apply_sess.close().await;
            return Err(err);
        }
        Err(join_err) => {
            let _ = apply_sess.close().await;
            return Err(EngineError::new(
                ErrorCategory::Internal,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!("CSV 预检后台任务异常中断：{join_err}"),
                "请重试预检。",
            ));
        }
    };
    if !precheck.can_proceed {
        let _ = apply_sess.close().await;
        return Err(EngineError::new(
            ErrorCategory::Constraint,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!(
                "CSV 预检未通过（共发现 {} 处问题，数据行 {} 条），已拒绝写入。",
                precheck.issue_count, precheck.total_data_rows
            ),
            "请修复预检报告中的问题行后重新导入。",
        ));
    }

    let col_map: HashMap<&str, &ColumnEditInfo> = table_cap
        .columns
        .iter()
        .map(|c| (c.meta.name.as_str(), c))
        .collect();
    let mut target_column_names = Vec::with_capacity(spec.mappings.len());
    let mut resolved_mappings = Vec::with_capacity(spec.mappings.len());
    for m in &spec.mappings {
        let col_info = *col_map.get(m.target_column_name.as_str()).ok_or_else(|| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!("目标列 `{}` 不存在。", m.target_column_name),
                "请刷新表结构后重试。",
            )
        })?;
        target_column_names.push(col_info.meta.name.clone());
        resolved_mappings.push((m.csv_column_index, col_info));
    }

    let scope_summary = format!(
        "CSV 导入 → {}.{}（{} 行，每批 {} 行）",
        spec.target.database, spec.target.object_name, precheck.total_data_rows, batch_size
    );
    let task = store.create_task_job(
        TaskKind::Import,
        profile.connection_id.clone(),
        None,
        scope_summary,
        TaskProgress {
            rows_processed: 0,
            total_rows_estimate: Some(precheck.total_data_rows),
            bytes_written: 0,
            elapsed_ms: started.elapsed().as_millis() as u64,
            phase_label: "正在分批导入 CSV".to_owned(),
            output_path: None,
        },
    )?;
    let cancel_flag = tasks.register_cancellable(task.task_id.clone());

    let file = match File::open(&spec.csv_path) {
        Ok(f) => f,
        Err(err) => {
            return finish_import_failed(
                store,
                tasks,
                &task,
                spec,
                apply_sess,
                0,
                0,
                1,
                1,
                1,
                precheck.total_data_rows,
                started,
                EngineError::new(
                    ErrorCategory::Internal,
                    ExecutionPhase::Execute,
                    KnownEffect::None,
                    false,
                    format!("无法打开 CSV 文件 '{}': {err}", spec.csv_path),
                    "请确认文件未被移动或删除。",
                ),
            )
            .await;
        }
    };
    let mut reader = StreamingCsvReader::new(BufReader::new(file), &spec.format);
    if spec.format.has_header
        && let Err(err) = reader.next_record()
    {
        return finish_import_failed(
            store,
            tasks,
            &task,
            spec,
            apply_sess,
            0,
            0,
            1,
            1,
            1,
            precheck.total_data_rows,
            started,
            err,
        )
        .await;
    }

    let mut committed_batches = 0u64;
    let mut committed_rows = 0u64;
    let mut batch_index = 0u64;

    loop {
        if cancel_flag.load(std::sync::atomic::Ordering::SeqCst) {
            let _ = apply_sess.close().await;
            tasks.unregister(&task.task_id);
            let remaining = precheck.total_data_rows.saturating_sub(committed_rows);
            let detail = ImportReceiptDetail {
                csv_path: spec.csv_path.clone(),
                format: spec.format.clone(),
                committed_batches,
                committed_rows,
                failed_batch_index: None,
                failed_csv_start_line: None,
                failed_csv_end_line: None,
                remaining_unimported_rows: remaining,
                resume_from_data_row_index: committed_rows,
            };
            let detail_json = serde_json::to_string(&detail).unwrap_or_default();
            let _ = store.save_import_resume_metadata(task.task_id.clone(), detail_json);
            store.finish_task_job(
                &task.task_id,
                TaskStatus::Cancelled,
                TaskProgress {
                    rows_processed: committed_rows,
                    total_rows_estimate: Some(precheck.total_data_rows),
                    bytes_written: 0,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    phase_label: format!(
                        "已取消（已提交 {committed_batches} 批 / {committed_rows} 行）"
                    ),
                    output_path: None,
                },
            )?;
            let final_task = store
                .get_task_job(&task.task_id)?
                .unwrap_or_else(|| task.clone());
            let receipt = store.record_execution_receipt(
                task.task_id.clone(),
                committed_batches as u32,
                "import_cancelled".to_owned(),
                format!(
                    "已提交 {committed_batches} 批 / {committed_rows} 行，剩余 {remaining} 行未导入"
                ),
                Some(ErrorCategory::Cancelled),
                None,
                None,
                false,
                Some("可通过导入向导一键原子导出未导入剩余行 CSV 后继续导入。".to_owned()),
            )?;
            return Ok(ImportOutcome::Cancelled {
                task: final_task,
                receipt,
                committed_batches,
                committed_rows,
                remaining_unimported_rows: remaining,
                resume_from_data_row_index: committed_rows,
            });
        }

        let mut batch_rows: Vec<Vec<TypedValue>> = Vec::with_capacity(batch_size);
        let mut batch_start_line = 0u64;
        let mut batch_end_line = 0u64;

        while batch_rows.len() < batch_size {
            let rec = match reader.next_record() {
                Ok(Some(r)) => r,
                Ok(None) => break,
                Err(err) => {
                    return finish_import_failed(
                        store,
                        tasks,
                        &task,
                        spec,
                        apply_sess,
                        committed_batches,
                        committed_rows,
                        batch_index + 1,
                        batch_start_line.max(1),
                        batch_end_line.max(batch_start_line.max(1)),
                        precheck.total_data_rows,
                        started,
                        err,
                    )
                    .await;
                }
            };
            if batch_start_line == 0 {
                batch_start_line = rec.start_line;
            }
            batch_end_line = rec.end_line;

            let mut parsed_row = Vec::with_capacity(resolved_mappings.len());
            for &(csv_idx, col_info) in &resolved_mappings {
                let Some(cell) = rec.cells.get(csv_idx) else {
                    let err = EngineError::new(
                        ErrorCategory::Constraint,
                        ExecutionPhase::Execute,
                        KnownEffect::Partial,
                        false,
                        format!(
                            "第 {} 行仅包含 {} 列，缺少映射列索引 {}（文件可能在预检后被修改）。",
                            rec.start_line,
                            rec.cells.len(),
                            csv_idx + 1
                        ),
                        "请核对原 CSV 文件是否发生变动，或导出剩余行后重新预检。",
                    );
                    return finish_import_failed(
                        store,
                        tasks,
                        &task,
                        spec,
                        apply_sess,
                        committed_batches,
                        committed_rows,
                        batch_index + 1,
                        batch_start_line,
                        batch_end_line,
                        precheck.total_data_rows,
                        started,
                        err,
                    )
                    .await;
                };
                match parse_csv_cell_to_typed_value(cell, col_info, &spec.format) {
                    Ok(val) => parsed_row.push(val),
                    Err(msg) => {
                        let err = EngineError::new(
                            ErrorCategory::Constraint,
                            ExecutionPhase::Execute,
                            KnownEffect::Partial,
                            false,
                            format!("第 {} 行解析失败: {msg}", rec.start_line),
                            "请检查 CSV 文件内容是否在预检后被修改。",
                        );
                        return finish_import_failed(
                            store,
                            tasks,
                            &task,
                            spec,
                            apply_sess,
                            committed_batches,
                            committed_rows,
                            batch_index + 1,
                            batch_start_line,
                            batch_end_line,
                            precheck.total_data_rows,
                            started,
                            err,
                        )
                        .await;
                    }
                }
            }
            batch_rows.push(parsed_row);
        }

        if batch_rows.is_empty() {
            break;
        }

        batch_index += 1;
        let batch_len = batch_rows.len() as u64;

        if let Err(err) = apply_sess.begin_apply_tx().await {
            return finish_import_failed(
                store,
                tasks,
                &task,
                spec,
                apply_sess,
                committed_batches,
                committed_rows,
                batch_index,
                batch_start_line,
                batch_end_line,
                precheck.total_data_rows,
                started,
                err,
            )
            .await;
        }

        if let Err(err) = apply_sess
            .execute_batch_insert(
                &spec.target,
                &target_column_names,
                &batch_rows,
                spec.conflict_strategy,
            )
            .await
        {
            let _ = apply_sess.rollback_apply_tx().await;
            return finish_import_failed(
                store,
                tasks,
                &task,
                spec,
                apply_sess,
                committed_batches,
                committed_rows,
                batch_index,
                batch_start_line,
                batch_end_line,
                precheck.total_data_rows,
                started,
                err,
            )
            .await;
        }

        match apply_sess.commit_apply_tx().await {
            Ok(()) => {
                committed_batches += 1;
                committed_rows += batch_len;
                let _ = store.update_task_progress(
                    &task.task_id,
                    TaskProgress {
                        rows_processed: committed_rows,
                        total_rows_estimate: Some(precheck.total_data_rows),
                        bytes_written: 0,
                        elapsed_ms: started.elapsed().as_millis() as u64,
                        phase_label: format!(
                            "已提交第 {committed_batches} 批（{committed_rows} / {} 行）",
                            precheck.total_data_rows
                        ),
                        output_path: None,
                    },
                );
            }
            Err(err) if err.category == ErrorCategory::UnknownCommit => {
                let _ = apply_sess.close().await;
                tasks.unregister(&task.task_id);
                let expected = VerificationExpectedSummary {
                    schema_v: 1,
                    target: Some(spec.target.clone()),
                    sql_preview: Some(format!(
                        "CSV 导入第 {batch_index} 批（CSV 行 {batch_start_line}–{batch_end_line}，共 {batch_len} 行）提交应答前断线；此前已确认提交 {committed_batches} 批（{committed_rows} 行）。"
                    )),
                    rows: Vec::new(),
                };
                let expected_json = serde_json::to_string(&expected).unwrap_or_default();
                let verif = store.create_verification_item(
                    VerificationSourceKind::TaskJob,
                    task.task_id.clone(),
                    VerificationScope::Object {
                        target: spec.target.clone(),
                    },
                    expected_json,
                )?;
                store.finish_task_job(
                    &task.task_id,
                    TaskStatus::PendingVerification,
                    TaskProgress {
                        rows_processed: committed_rows,
                        total_rows_estimate: Some(precheck.total_data_rows),
                        bytes_written: 0,
                        elapsed_ms: started.elapsed().as_millis() as u64,
                        phase_label: format!("第 {batch_index} 批提交状态未知，待核实"),
                        output_path: None,
                    },
                )?;
                let final_task = store
                    .get_task_job(&task.task_id)?
                    .unwrap_or_else(|| task.clone());
                let _ = store.record_execution_receipt(
                    task.task_id.clone(),
                    batch_index as u32,
                    "import_pending_verification".to_owned(),
                    format!("第 {batch_index} 批提交应答前断线，已确认提交 {committed_rows} 行"),
                    Some(ErrorCategory::UnknownCommit),
                    err.server_code,
                    err.sqlstate.clone(),
                    false,
                    Some(err.ui_detail.clone()),
                );
                return Ok(ImportOutcome::PendingVerification {
                    task: final_task,
                    verification: verif,
                    committed_batches,
                    committed_rows,
                    uncertain_batch_index: batch_index,
                });
            }
            Err(err) => {
                let _ = apply_sess.rollback_apply_tx().await;
                return finish_import_failed(
                    store,
                    tasks,
                    &task,
                    spec,
                    apply_sess,
                    committed_batches,
                    committed_rows,
                    batch_index,
                    batch_start_line,
                    batch_end_line,
                    precheck.total_data_rows,
                    started,
                    err,
                )
                .await;
            }
        }
    }

    let _ = apply_sess.close().await;
    tasks.unregister(&task.task_id);

    let detail = ImportReceiptDetail {
        csv_path: spec.csv_path.clone(),
        format: spec.format.clone(),
        committed_batches,
        committed_rows,
        failed_batch_index: None,
        failed_csv_start_line: None,
        failed_csv_end_line: None,
        remaining_unimported_rows: 0,
        resume_from_data_row_index: committed_rows,
    };
    let detail_json = serde_json::to_string(&detail).unwrap_or_default();
    let _ = store.save_import_resume_metadata(task.task_id.clone(), detail_json);
    store.finish_task_job(
        &task.task_id,
        TaskStatus::Succeeded,
        TaskProgress {
            rows_processed: committed_rows,
            total_rows_estimate: Some(precheck.total_data_rows),
            bytes_written: 0,
            elapsed_ms: started.elapsed().as_millis() as u64,
            phase_label: format!("导入完成（共 {committed_batches} 批 / {committed_rows} 行）"),
            output_path: None,
        },
    )?;
    let final_task = store
        .get_task_job(&task.task_id)?
        .unwrap_or_else(|| task.clone());
    let receipt = store.record_execution_receipt(
        task.task_id.clone(),
        committed_batches as u32,
        "import_completed".to_owned(),
        format!("导入完成（共 {committed_batches} 批 / {committed_rows} 行）"),
        None,
        None,
        None,
        false,
        None,
    )?;

    Ok(ImportOutcome::Succeeded {
        task: final_task,
        receipt,
        committed_batches,
        committed_rows,
    })
}

#[allow(clippy::too_many_arguments)]
async fn finish_import_failed(
    store: &LocalStore,
    tasks: &TaskManager,
    task: &tableray_domain::TaskJobRecord,
    spec: &ImportSpec,
    apply_sess: Box<dyn tableray_domain::DriverSession>,
    committed_batches: u64,
    committed_rows: u64,
    failed_batch_index: u64,
    failed_csv_start_line: u64,
    failed_csv_end_line: u64,
    total_data_rows: u64,
    started: Instant,
    error: EngineError,
) -> Result<ImportOutcome, EngineError> {
    let _ = apply_sess.close().await;
    tasks.unregister(&task.task_id);

    let remaining = total_data_rows.saturating_sub(committed_rows);
    let detail = ImportReceiptDetail {
        csv_path: spec.csv_path.clone(),
        format: spec.format.clone(),
        committed_batches,
        committed_rows,
        failed_batch_index: Some(failed_batch_index),
        failed_csv_start_line: Some(failed_csv_start_line),
        failed_csv_end_line: Some(failed_csv_end_line),
        remaining_unimported_rows: remaining,
        resume_from_data_row_index: committed_rows,
    };
    let detail_json = serde_json::to_string(&detail).unwrap_or_default();
    let _ = store.save_import_resume_metadata(task.task_id.clone(), detail_json);
    store.finish_task_job(
        &task.task_id,
        TaskStatus::Failed,
        TaskProgress {
            rows_processed: committed_rows,
            total_rows_estimate: Some(total_data_rows),
            bytes_written: 0,
            elapsed_ms: started.elapsed().as_millis() as u64,
            phase_label: format!(
                "第 {failed_batch_index} 批（CSV 行 {failed_csv_start_line}–{failed_csv_end_line}）失败已回滚，已停续导入"
            ),
            output_path: None,
        },
    )?;
    let final_task = store
        .get_task_job(&task.task_id)?
        .unwrap_or_else(|| task.clone());
    let receipt = store.record_execution_receipt(
        task.task_id.clone(),
        failed_batch_index as u32,
        "import_failed_partial".to_owned(),
        format!(
            "已提交 {committed_batches} 批（{committed_rows} 行），第 {failed_batch_index} 批失败已回滚，剩余 {remaining} 行未导入"
        ),
        Some(error.category),
        error.server_code,
        error.sqlstate.clone(),
        false,
        Some(format!(
            "失败原因：{}。请导出失败批及剩余行 CSV 修复后继续导入，已提交的 {committed_batches} 批请勿重复导入。",
            error.ui_detail
        )),
    )?;

    Ok(ImportOutcome::FailedPartial {
        task: final_task,
        receipt,
        committed_batches,
        committed_rows,
        failed_batch_index,
        failed_csv_start_line,
        failed_csv_end_line,
        remaining_unimported_rows: remaining,
        resume_from_data_row_index: committed_rows,
        error,
    })
}

/// Atomically exports the failed batch and all unread remaining CSV rows to `output_path`
/// using a same-directory `0600` `.tmp` file + `sync_all()` + atomic `rename` (`blueprint.md §8.2`).
pub fn export_remaining_csv_rows(
    source_csv_path: &str,
    format: &CsvFormatOptions,
    resume_from_data_row_index: u64,
    output_path: &str,
) -> Result<RemainingCsvExportOutcome, EngineError> {
    let src = Path::new(source_csv_path);
    let dst = Path::new(output_path);
    if let (Ok(c_src), Ok(c_dst)) = (std::fs::canonicalize(src), std::fs::canonicalize(dst))
        && c_src == c_dst
    {
        return Err(EngineError::new(
            ErrorCategory::Conflict,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "剩余行导出路径不能与原 CSV 文件相同。",
            "请选择一个新的输出文件名以保护原始 CSV。",
        ));
    }

    let parent = dst
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let tmp_path: PathBuf = parent.join(format!(".tableray-import-rem-{}.tmp", Ulid::new()));

    let src_file = File::open(src).map_err(|err| {
        EngineError::new(
            ErrorCategory::Internal,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!("无法打开原 CSV 文件 '{source_csv_path}': {err}"),
            "请确认原文件仍然存在。",
        )
    })?;
    let mut reader = StreamingCsvReader::new(BufReader::new(src_file), format);

    let tmp_file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&tmp_path)
        .map_err(|err| {
            EngineError::new(
                ErrorCategory::Internal,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!("无法创建临时导出文件: {err}"),
                "请检查目标目录写权限与磁盘空间。",
            )
        })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = tmp_file.set_permissions(std::fs::Permissions::from_mode(0o600));
    }

    let mut writer = BufWriter::new(tmp_file);
    let mut bytes_written = 0u64;
    let mut exported_data_rows = 0u64;

    let write_res: Result<(), EngineError> = (|| {
        if format.has_header
            && let Some(header_rec) = reader.next_record()?
        {
            writer
                .write_all(&header_rec.raw_bytes)
                .map_err(io_write_err)?;
            bytes_written += header_rec.raw_bytes.len() as u64;
        }

        let mut data_idx = 0u64;
        while let Some(rec) = reader.next_record()? {
            if data_idx >= resume_from_data_row_index {
                writer.write_all(&rec.raw_bytes).map_err(io_write_err)?;
                bytes_written += rec.raw_bytes.len() as u64;
                exported_data_rows += 1;
            }
            data_idx += 1;
        }

        writer.flush().map_err(io_write_err)?;
        writer.get_ref().sync_all().map_err(io_write_err)?;
        Ok(())
    })();

    if let Err(err) = write_res {
        drop(writer);
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }

    drop(writer);
    std::fs::rename(&tmp_path, dst).map_err(|err| {
        let _ = std::fs::remove_file(&tmp_path);
        EngineError::new(
            ErrorCategory::Internal,
            ExecutionPhase::Commit,
            KnownEffect::None,
            false,
            format!("原子落盘剩余 CSV 失败: {err}"),
            "原目标文件未被修改，请检查权限后重试。",
        )
    })?;

    Ok(RemainingCsvExportOutcome {
        output_path: output_path.to_owned(),
        exported_data_rows,
        bytes_written,
    })
}

fn io_write_err(err: std::io::Error) -> EngineError {
    EngineError::new(
        ErrorCategory::Internal,
        ExecutionPhase::Execute,
        KnownEffect::None,
        false,
        format!("写入剩余行 CSV 失败: {err}"),
        "请检查磁盘剩余空间后重试。",
    )
}

/// Helper to load `ImportReceiptDetail` for a past failed/cancelled import task and export remaining rows.
pub fn export_remaining_csv_for_task(
    store: &LocalStore,
    task_id: &str,
    output_path: &str,
) -> Result<RemainingCsvExportOutcome, EngineError> {
    let detail_from_table = store
        .get_import_resume_metadata(task_id)?
        .and_then(|json| serde_json::from_str::<ImportReceiptDetail>(&json).ok());
    let detail = match detail_from_table {
        Some(d) => d,
        None => {
            let receipts = store.list_task_receipts(task_id)?;
            receipts
                .iter()
                .rev()
                .find_map(|r| {
                    r.verification_guide
                        .as_deref()
                        .and_then(|json| serde_json::from_str::<ImportReceiptDetail>(json).ok())
                })
                .ok_or_else(|| {
                    EngineError::new(
                        ErrorCategory::Protocol,
                        ExecutionPhase::Prepare,
                        KnownEffect::None,
                        false,
                        format!("未找到导入任务 {task_id} 的续传元数据。"),
                        "仅支持对本机记录的失败或取消导入任务导出剩余行。",
                    )
                })?
        }
    };
    export_remaining_csv_rows(
        &detail.csv_path,
        &detail.format,
        detail.resume_from_data_row_index,
        output_path,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tableray_domain::{
        ColumnEditMode, ColumnMeta, ConnectionId, ImportColumnMapping, ImportConflictStrategy,
        ObjectIdentity, ObjectType,
    };

    fn sample_table_cap() -> TableEditCapability {
        TableEditCapability {
            target: ObjectIdentity {
                connection_id: ConnectionId("conn_test".to_owned()),
                config_revision: 1,
                account_context: "dev@127.0.0.1".to_owned(),
                database: "sales".to_owned(),
                schema: None,
                object_type: ObjectType::Table,
                object_name: "orders".to_owned(),
            },
            schema_digest: "digest".to_owned(),
            editable: true,
            read_only_reason: None,
            primary_key_columns: vec!["id".to_owned()],
            columns: vec![
                ColumnEditInfo {
                    meta: ColumnMeta {
                        ordinal: 0,
                        name: "id".to_owned(),
                        dialect_type: "bigint".to_owned(),
                        nullable: false,
                    },
                    is_primary_key: true,
                    is_generated: false,
                    is_auto_increment_or_identity: false,
                    has_default: false,
                    edit_mode: ColumnEditMode::Editable,
                },
                ColumnEditInfo {
                    meta: ColumnMeta {
                        ordinal: 1,
                        name: "note".to_owned(),
                        dialect_type: "varchar(255)".to_owned(),
                        nullable: true,
                    },
                    is_primary_key: false,
                    is_generated: false,
                    is_auto_increment_or_identity: false,
                    has_default: false,
                    edit_mode: ColumnEditMode::Editable,
                },
                ColumnEditInfo {
                    meta: ColumnMeta {
                        ordinal: 2,
                        name: "amount".to_owned(),
                        dialect_type: "decimal(10,2)".to_owned(),
                        nullable: false,
                    },
                    is_primary_key: false,
                    is_generated: false,
                    is_auto_increment_or_identity: false,
                    has_default: false,
                    edit_mode: ColumnEditMode::Editable,
                },
            ],
        }
    }

    #[test]
    fn csv_precheck_distinguishes_null_empty_quotes_chinese_and_embedded_newlines() {
        let dir = tempfile::tempdir().unwrap();
        let csv_path = dir.path().join("roundtrip.csv");
        // Row 1: unquoted empty -> NULL; Row 2: "" -> EmptyString; Row 3: Chinese + quotes + embedded newline
        let content = "\u{FEFF}id,note,amount\n\
            1,,10.50\n\
            2,\"\",0.00\n\
            3,\"中文\"\"引号\"\"\n第二行,带逗号\",99.95\n";
        std::fs::write(&csv_path, content).unwrap();

        let cap = sample_table_cap();
        let spec = ImportSpec {
            target: cap.target.clone(),
            csv_path: csv_path.to_string_lossy().into_owned(),
            format: CsvFormatOptions::default(),
            mappings: vec![
                ImportColumnMapping {
                    csv_column_index: 0,
                    csv_header_name: "id".to_owned(),
                    target_column_name: "id".to_owned(),
                },
                ImportColumnMapping {
                    csv_column_index: 1,
                    csv_header_name: "note".to_owned(),
                    target_column_name: "note".to_owned(),
                },
                ImportColumnMapping {
                    csv_column_index: 2,
                    csv_header_name: "amount".to_owned(),
                    target_column_name: "amount".to_owned(),
                },
            ],
            conflict_strategy: ImportConflictStrategy::InsertOnly,
            batch_size: 500,
        };

        let report = precheck_csv_file(&spec, &cap, SafetyProfile::Standard).unwrap();
        assert!(report.can_proceed);
        assert_eq!(report.total_data_rows, 3);
        assert_eq!(report.valid_rows, 3);
        assert_eq!(report.issue_count, 0);
        assert_eq!(report.preview_rows[0][1], TypedValue::Null);
        assert_eq!(report.preview_rows[1][1], TypedValue::EmptyString);
        assert_eq!(
            report.preview_rows[2][1],
            TypedValue::Text("中文\"引号\"\n第二行,带逗号".to_owned())
        );
    }

    #[test]
    fn csv_precheck_reports_exact_line_numbers_and_remaining_export_is_atomic() {
        let dir = tempfile::tempdir().unwrap();
        let csv_path = dir.path().join("errors.csv");
        let content = "id,note,amount\n\
            1,ok,10.00\n\
            bad_int,ok,20.00\n\
            3,ok,\n";
        std::fs::write(&csv_path, content).unwrap();

        let cap = sample_table_cap();
        let spec = ImportSpec {
            target: cap.target.clone(),
            csv_path: csv_path.to_string_lossy().into_owned(),
            format: CsvFormatOptions::default(),
            mappings: vec![
                ImportColumnMapping {
                    csv_column_index: 0,
                    csv_header_name: "id".to_owned(),
                    target_column_name: "id".to_owned(),
                },
                ImportColumnMapping {
                    csv_column_index: 1,
                    csv_header_name: "note".to_owned(),
                    target_column_name: "note".to_owned(),
                },
                ImportColumnMapping {
                    csv_column_index: 2,
                    csv_header_name: "amount".to_owned(),
                    target_column_name: "amount".to_owned(),
                },
            ],
            conflict_strategy: ImportConflictStrategy::InsertOnly,
            batch_size: 2,
        };

        let report = precheck_csv_file(&spec, &cap, SafetyProfile::Standard).unwrap();
        assert!(!report.can_proceed);
        assert_eq!(report.issue_count, 2);
        assert_eq!(report.sample_issues[0].csv_line_number, 3);
        assert_eq!(
            report.sample_issues[0].kind,
            ImportIssueKind::TypeParseError
        );
        assert_eq!(report.sample_issues[1].csv_line_number, 4);
        assert_eq!(
            report.sample_issues[1].kind,
            ImportIssueKind::NullInNotNullColumn
        );

        // Verify remaining rows export skips row 0 (committed) and preserves header + rows 1..=2.
        let out_path = dir.path().join("remaining.csv");
        let exported =
            export_remaining_csv_rows(&spec.csv_path, &spec.format, 1, &out_path.to_string_lossy())
                .unwrap();
        assert_eq!(exported.exported_data_rows, 2);
        let written = std::fs::read_to_string(&out_path).unwrap();
        assert_eq!(written, "id,note,amount\nbad_int,ok,20.00\n3,ok,\n");

        // Refusing to overwrite source CSV in place.
        assert!(
            export_remaining_csv_rows(&spec.csv_path, &spec.format, 1, &spec.csv_path).is_err()
        );
    }
}
