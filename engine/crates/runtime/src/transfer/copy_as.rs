use tableray_domain::{
    BinaryEncoding, ColumnMeta, CopyAsFormat, CopyAsRequest, CsvNullSentinel, EngineError,
    ErrorCategory, ExecutionPhase, ExportFormat, JsonExportStyle, KnownEffect, LineEnding,
    ObjectIdentity, ObjectType, SqlDumpContent, SqlExportOptions, SqlInsertStyle, TextFileEncoding,
    TypedRow, TypedValue,
};

use crate::CoreEngineFacade;
use crate::transfer::export::encode_rows_to_writer;
use crate::transfer::sql_codec::encode_sql_data_rows_to_writer;

/// Formats selected grid rows for clipboard `Copy As` using the engine's exact `TypedValue`
/// and dialect SQL emitter rules (`ADR-0013`).
pub fn format_rows_copy_as(
    facade: &CoreEngineFacade,
    req: &CopyAsRequest,
) -> Result<String, EngineError> {
    if req.columns.is_empty() {
        return Err(EngineError::new(
            ErrorCategory::Constraint,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "当前视图没有可复制的列元数据。",
            "请先加载数据后再执行复制。",
        ));
    }

    // Refuse silent truncation if any row still contains an Unloaded placeholder.
    for row in &req.rows {
        for cell in &row.values {
            if let TypedValue::Unloaded { byte_len, .. } = cell {
                return Err(EngineError::new(
                    ErrorCategory::Constraint,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!(
                        "选区包含未加载的超长字段（{byte_len} 字节），禁止将截断预览复制到剪贴板。"
                    ),
                    "请先拉取完整字段值或改用流式文件导出。",
                ));
            }
        }
    }

    match &req.format {
        CopyAsFormat::Tsv {
            include_header,
            header_only,
        } => Ok(format_tsv(
            &req.columns,
            &req.rows,
            *include_header,
            *header_only,
        )),
        CopyAsFormat::Csv {
            include_header,
            mode,
        } => {
            let fmt = ExportFormat::Csv {
                mode: *mode,
                null_sentinel: CsvNullSentinel::EmptyUnquoted,
                include_header: *include_header,
                delimiter: b',',
                quote_char: b'"',
                line_ending: LineEnding::Lf,
                encoding: TextFileEncoding::Utf8,
                binary_encoding: BinaryEncoding::HexPrefixed,
            };
            let mut buf = Vec::new();
            encode_rows_to_writer(&mut buf, &req.columns, &req.rows, &fmt)?;
            Ok(String::from_utf8_lossy(&buf).into_owned())
        }
        CopyAsFormat::Json {
            pretty,
            preserve_big_numbers_as_string,
        } => {
            let fmt = ExportFormat::Json {
                style: JsonExportStyle::JsonArray,
                pretty_print: *pretty,
                preserve_big_numbers_as_string: *preserve_big_numbers_as_string,
                binary_encoding: BinaryEncoding::HexPrefixed,
            };
            let mut buf = Vec::new();
            encode_rows_to_writer(&mut buf, &req.columns, &req.rows, &fmt)?;
            Ok(String::from_utf8_lossy(&buf).into_owned())
        }
        CopyAsFormat::SqlInsert {
            include_column_names,
            extended,
        } => {
            let emitter = facade.sql_dump_emitter(req.engine_kind)?;
            let syntax = facade.syntax(req.engine_kind)?;
            let target = req.target.clone().unwrap_or_else(|| ObjectIdentity {
                connection_id: tableray_domain::ConnectionId("query_result".to_owned()),
                config_revision: 0,
                account_context: String::new(),
                database: "database".to_owned(),
                schema: syntax.default_schema_name().map(str::to_owned),
                object_type: ObjectType::Table,
                object_name: "query_result".to_owned(),
            });
            let opts = SqlExportOptions {
                engine_kind: req.engine_kind,
                content: SqlDumpContent::DataOnly,
                insert_style: if *extended {
                    SqlInsertStyle::Extended {
                        max_rows_per_stmt: 500,
                        max_bytes_per_stmt: 1_048_576,
                    }
                } else {
                    SqlInsertStyle::SingleRow
                },
                include_column_names: *include_column_names,
                include_drop_table: false,
                drop_cascade: false,
                wrap_in_transaction: false,
                disable_foreign_key_checks: false,
                sync_auto_increment_or_sequence: false,
                include_indexes_and_constraints: false,
                override_target_table_name: None,
                line_ending: LineEnding::Lf,
            };
            let mut buf = Vec::new();
            encode_sql_data_rows_to_writer(
                &mut buf,
                emitter.as_ref(),
                &target,
                &req.columns,
                &req.rows,
                &opts,
            )?;
            Ok(String::from_utf8_lossy(&buf).into_owned())
        }
        CopyAsFormat::SqlUpdate => {
            let emitter = facade.sql_dump_emitter(req.engine_kind)?;
            let target = req.target.as_ref().ok_or_else(|| {
                EngineError::new(
                    ErrorCategory::Constraint,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    "当前视图无绑定目标表，无法生成 SQL UPDATE 语句。",
                    "请改用「复制为 SQL INSERT」或打开具体表视图。",
                )
            })?;
            if req.primary_key_columns.is_empty() {
                return Err(EngineError::new(
                    ErrorCategory::Constraint,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    "目标表缺少主键，无法安全生成 SQL UPDATE 语句。",
                    "请改用「复制为 SQL INSERT」或其他格式。",
                ));
            }
            let mut pk_indices = Vec::with_capacity(req.primary_key_columns.len());
            let mut pk_metas = Vec::with_capacity(req.primary_key_columns.len());
            for pk_name in &req.primary_key_columns {
                let Some((idx, meta)) = req
                    .columns
                    .iter()
                    .enumerate()
                    .find(|(_, c)| c.name == *pk_name)
                else {
                    return Err(EngineError::new(
                        ErrorCategory::Constraint,
                        ExecutionPhase::Prepare,
                        KnownEffect::None,
                        false,
                        format!("当前列中缺少主键列 `{pk_name}`，无法生成 SQL UPDATE 语句。"),
                        "请确保结果包含全部主键列后再复制。",
                    ));
                };
                pk_indices.push(idx);
                pk_metas.push(meta.clone());
            }

            let mut statements = Vec::with_capacity(req.rows.len());
            for row in &req.rows {
                let mut pk_values = Vec::with_capacity(pk_indices.len());
                for &idx in &pk_indices {
                    pk_values.push(row.values.get(idx).cloned().unwrap_or(TypedValue::Null));
                }
                let stmt = emitter.emit_copy_update_statement(
                    target,
                    &pk_metas,
                    &pk_values,
                    &req.columns,
                    &row.values,
                )?;
                statements.push(stmt);
            }
            Ok(statements.join("\n"))
        }
        CopyAsFormat::MarkdownTable => Ok(format_markdown_table(&req.columns, &req.rows)),
    }
}

fn format_tsv(
    columns: &[ColumnMeta],
    rows: &[TypedRow],
    include_header: bool,
    header_only: bool,
) -> String {
    let mut lines = Vec::new();
    if include_header || header_only {
        let header: Vec<String> = columns.iter().map(|c| sanitize_tsv_cell(&c.name)).collect();
        lines.push(header.join("\t"));
    }
    if !header_only {
        for row in rows {
            let cells: Vec<String> = row.values.iter().map(format_tsv_value).collect();
            lines.push(cells.join("\t"));
        }
    }
    lines.join("\n")
}

fn format_tsv_value(val: &TypedValue) -> String {
    match val {
        TypedValue::Null | TypedValue::DbDefault => String::new(),
        TypedValue::EmptyString => String::new(),
        TypedValue::Int64(v) => v.to_string(),
        TypedValue::UInt64(v) => v.to_string(),
        TypedValue::Decimal { raw, .. } | TypedValue::Temporal { raw, .. } => {
            sanitize_tsv_cell(raw)
        }
        TypedValue::Text(s) => sanitize_tsv_cell(s),
        TypedValue::Unloaded { preview, .. } => preview
            .as_deref()
            .map_or_else(String::new, sanitize_tsv_cell),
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
            hex
        }
    }
}

fn sanitize_tsv_cell(s: &str) -> String {
    if !s.contains(['\t', '\r', '\n']) {
        return s.to_owned();
    }
    s.replace('\t', "\\t")
        .replace('\r', "\\r")
        .replace('\n', "\\n")
}

fn format_markdown_table(columns: &[ColumnMeta], rows: &[TypedRow]) -> String {
    let mut lines = Vec::with_capacity(rows.len() + 2);
    let header: Vec<String> = columns.iter().map(|c| escape_md(&c.name)).collect();
    lines.push(format!("| {} |", header.join(" | ")));
    let divider: Vec<&str> = columns.iter().map(|_| "---").collect();
    lines.push(format!("| {} |", divider.join(" | ")));
    for row in rows {
        let cells: Vec<String> = row.values.iter().map(format_md_value).collect();
        lines.push(format!("| {} |", cells.join(" | ")));
    }
    lines.join("\n")
}

fn format_md_value(val: &TypedValue) -> String {
    match val {
        TypedValue::Null => "*NULL*".to_owned(),
        TypedValue::DbDefault => "*DEFAULT*".to_owned(),
        TypedValue::EmptyString => "\"\"".to_owned(),
        TypedValue::Int64(v) => v.to_string(),
        TypedValue::UInt64(v) => v.to_string(),
        TypedValue::Decimal { raw, .. } | TypedValue::Temporal { raw, .. } => escape_md(raw),
        TypedValue::Text(s) => escape_md(s),
        TypedValue::Unloaded { byte_len, .. } => format!("*({byte_len} bytes)*"),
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
            hex
        }
    }
}

fn escape_md(s: &str) -> String {
    s.replace('|', "\\|")
        .replace("\r\n", "<br>")
        .replace(['\n', '\r'], "<br>")
}
