use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use tableray_domain::{
    BatchLimits, BinaryEncoding, BrowseSpec, ColumnMeta, ConnectionId, CsvExportMode,
    CsvNullSentinel, Dialect, EngineError, EphemeralCredential, ErrorCategory, ExecScope,
    ExecutionPhase, ExportFormat, ExportOutcome, ExportPreviewSample, ExportScope, ExportSpec,
    FilterOperator, JsonExportStyle, KnownEffect, ObjectIdentity, ObjectType, RunState,
    SessionPurpose, SqlDumpContent, SqlExportOptions, TableExportItem, TaskKind, TaskProgress,
    TaskStatus, TextFileEncoding, TypedRow, TypedValue, UnloadedCellLocator,
    validate_sql_identifier,
};

use crate::CoreEngineFacade;
use crate::connection::connect_request_from_profile_with_ssh;
use crate::transfer::sql_codec::{
    encode_sql_data_rows_to_writer, stream_tables_to_sql_writer, write_in_memory_sql_rows,
};

const JS_MAX_SAFE_INT: i64 = 9_007_199_254_740_991;
const JS_MAX_SAFE_UINT: u64 = 9_007_199_254_740_991;

/// Produces a live encoding preview showing `NULL`, `""`, formula text, negative decimal,
/// `UInt64::MAX`, binary bytes, and UTF-8 text so users see exact output semantics before exporting.
#[must_use]
pub fn preview_export_sample(
    facade: &CoreEngineFacade,
    format: &ExportFormat,
) -> ExportPreviewSample {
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

    let mut warnings = Vec::new();
    let preview_text = match format {
        ExportFormat::SqlScript { options } => {
            render_sql_preview_sample(facade, &columns, &rows, options, &mut warnings)
        }
        _ => {
            let mut buf = Vec::new();
            let _ = encode_rows_to_writer(&mut buf, &columns, &rows, format);
            // Strip BOM in display preview so UI text box does not show invisible leading char.
            let slice = buf.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&buf);
            String::from_utf8_lossy(slice).into_owned()
        }
    };

    match format {
        ExportFormat::Csv {
            mode: CsvExportMode::SpreadsheetSafe,
            encoding,
            ..
        } => {
            warnings.push(
                "已启用电子表格安全转义模式：以 = + - @ 制表符开头的文本将加前缀单引号，不可无损往返导入；纯数值负数保持数值语义。"
                    .to_owned(),
            );
            if *encoding == TextFileEncoding::Utf8Bom {
                warnings.push(
                    "已启用 UTF-8 BOM（文件头写入 EF BB BF），方便 Excel 直接识别中文编码。"
                        .to_owned(),
                );
            }
        }
        ExportFormat::Csv {
            mode: CsvExportMode::Rfc4180Lossless,
            null_sentinel,
            encoding,
            ..
        } => {
            let null_desc = match null_sentinel {
                CsvNullSentinel::EmptyUnquoted => "未加引号空字段",
                CsvNullSentinel::Custom { token } => token.as_str(),
            };
            let bom_note = if *encoding == TextFileEncoding::Utf8Bom {
                "；含 UTF-8 BOM"
            } else {
                ""
            };
            warnings.push(format!(
                "RFC 4180 原始无损交换模式：NULL 输出为 {null_desc}，空字符串输出为 \"\"{bom_note}。"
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
        ExportFormat::Json { .. } | ExportFormat::SqlScript { .. } => {}
    }

    ExportPreviewSample {
        preview_text,
        warnings,
    }
}

fn render_sql_preview_sample(
    facade: &CoreEngineFacade,
    columns: &[ColumnMeta],
    rows: &[TypedRow],
    options: &SqlExportOptions,
    warnings: &mut Vec<String>,
) -> String {
    let target = ObjectIdentity {
        connection_id: ConnectionId("preview".to_owned()),
        config_revision: 0,
        account_context: String::new(),
        database: "sales".to_owned(),
        schema: (options.dialect == Dialect::Postgres17).then(|| "public".to_owned()),
        object_type: ObjectType::Table,
        object_name: "orders".to_owned(),
    };
    let nl = options.line_ending.as_str();
    let mut out = String::new();
    match facade.sql_dump_emitter(options.dialect) {
        Ok(emitter) => {
            out.push_str(&emitter.emit_session_prologue(options));
            if options.content != SqlDumpContent::DataOnly {
                if options.include_drop_table {
                    let drop_stmt = match options.dialect {
                        Dialect::MySql84 => "DROP TABLE IF EXISTS `orders`;",
                        Dialect::Postgres17 if options.drop_cascade => {
                            "DROP TABLE IF EXISTS \"public\".\"orders\" CASCADE;"
                        }
                        Dialect::Postgres17 => "DROP TABLE IF EXISTS \"public\".\"orders\";",
                    };
                    out.push_str(drop_stmt);
                    out.push_str(nl);
                }
                let sample_create = match options.dialect {
                    Dialect::MySql84 => {
                        "CREATE TABLE `orders` (`id` bigint unsigned NOT NULL, `note` text, `amount` decimal(18,2) NOT NULL, PRIMARY KEY (`id`));"
                    }
                    Dialect::Postgres17 => {
                        "CREATE TABLE \"public\".\"orders\" (\"id\" bigint NOT NULL, \"note\" text, \"amount\" numeric(18,2) NOT NULL, PRIMARY KEY (\"id\"));"
                    }
                };
                out.push_str(sample_create);
                out.push_str(nl);
                out.push_str(nl);
            }
            if options.content != SqlDumpContent::StructureOnly {
                let mut buf = Vec::new();
                if encode_sql_data_rows_to_writer(
                    &mut buf,
                    emitter.as_ref(),
                    &target,
                    columns,
                    rows,
                    options,
                )
                .is_ok()
                {
                    out.push_str(&String::from_utf8_lossy(&buf));
                }
            }
            out.push_str(&emitter.emit_session_epilogue(options));
        }
        Err(_) => {
            out.push_str("-- 当前运行时未注入该方言的 SQL 转储发射器。\n");
        }
    }

    if options.include_drop_table && options.drop_cascade && options.dialect == Dialect::Postgres17
    {
        warnings.push(
            "高风险提示：已勾选 DROP TABLE ... CASCADE，目标库执行该脚本时将级联删除依赖视图、外键或子对象。"
                .to_owned(),
        );
    } else if options.include_drop_table {
        warnings.push(
            "注意：脚本包含 DROP TABLE IF EXISTS，导入目标库前请确认目标环境，避免覆盖线上数据。"
                .to_owned(),
        );
    }
    if options.content != SqlDumpContent::DataOnly {
        warnings.push(
            "触发器、RLS 策略与部分分区定义如存在，将在脚本顶部注释区与任务回执中如实列为未覆盖项。"
                .to_owned(),
        );
    }
    out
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
            output_path: None,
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
        Ok((rows_written, bytes_written, cancelled, uncovered_summary)) => {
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
                        output_path: None,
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
                    uncovered_summary: Vec::new(),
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

            let output_path_str = target_path.display().to_string();
            let uncovered_note = if uncovered_summary.is_empty() {
                String::new()
            } else {
                format!("（含 {} 项未覆盖结构说明）", uncovered_summary.len())
            };
            let summary =
                format!("已导出 {rows_written} 行（{bytes_written} 字节）{uncovered_note}");
            let _ = facade.store().finish_task_job(
                &task.task_id,
                TaskStatus::Succeeded,
                TaskProgress {
                    rows_processed: rows_written,
                    total_rows_estimate: Some(rows_written),
                    bytes_written,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    phase_label: summary.clone(),
                    output_path: Some(output_path_str.clone()),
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
                if uncovered_summary.is_empty() {
                    None
                } else {
                    Some(uncovered_summary.join("；"))
                },
            );

            Ok(ExportOutcome {
                task_id: task.task_id,
                rows_written,
                bytes_written,
                output_path: output_path_str,
                cancelled: false,
                uncovered_summary,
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
) -> Result<(u64, u64, bool, Vec<String>), EngineError> {
    let file = create_private_temp_file(tmp_path)?;
    let mut writer = CountingBufWriter::new(file);

    match &spec.scope {
        ExportScope::Selection {
            connection_id,
            config_revision,
            source_identity,
            columns,
            rows,
            unloaded_locators,
            selected_columns,
        } => {
            let mut hydrated_rows = rows.clone();
            if !unloaded_locators.is_empty() {
                hydrate_unloaded_selection_cells(
                    facade,
                    task_id,
                    connection_id.as_ref(),
                    *config_revision,
                    unloaded_locators,
                    &mut hydrated_rows,
                    credential,
                    ssh_credential,
                    started,
                )
                .await?;
            }
            if let ExportFormat::SqlScript { options } = &spec.format {
                return write_in_memory_sql_rows(
                    facade,
                    task_id,
                    source_identity.as_ref(),
                    columns,
                    &hydrated_rows,
                    selected_columns.as_deref(),
                    options,
                    &spec.target_label,
                    &cancel_flag,
                    started,
                    writer,
                );
            }
            write_in_memory_tabular_rows(
                facade,
                task_id,
                columns,
                &hydrated_rows,
                selected_columns.as_deref(),
                &spec.format,
                &cancel_flag,
                started,
                &mut writer,
            )
            .map(|(r, c)| (r, if c { 0 } else { writer.bytes_written() }, c))
            .and_then(|(r, _, cancelled)| {
                if cancelled {
                    Ok((r, 0, true, Vec::new()))
                } else {
                    let bytes = writer.finish_and_sync()?;
                    Ok((r, bytes, false, Vec::new()))
                }
            })
        }
        ExportScope::LoadedBuffer {
            source_identity,
            columns,
            rows,
            selected_columns,
            ..
        } => {
            if let ExportFormat::SqlScript { options } = &spec.format {
                return write_in_memory_sql_rows(
                    facade,
                    task_id,
                    source_identity.as_ref(),
                    columns,
                    rows,
                    selected_columns.as_deref(),
                    options,
                    &spec.target_label,
                    &cancel_flag,
                    started,
                    writer,
                );
            }
            write_in_memory_tabular_rows(
                facade,
                task_id,
                columns,
                rows,
                selected_columns.as_deref(),
                &spec.format,
                &cancel_flag,
                started,
                &mut writer,
            )
            .and_then(|(r, cancelled)| {
                if cancelled {
                    Ok((r, 0, true, Vec::new()))
                } else {
                    let bytes = writer.finish_and_sync()?;
                    Ok((r, bytes, false, Vec::new()))
                }
            })
        }
        ExportScope::FullTableBrowse {
            connection_id,
            config_revision,
            browse_spec,
            selected_columns,
            consistent_snapshot,
        } => {
            if let ExportFormat::SqlScript { options } = &spec.format {
                let item = TableExportItem {
                    target: browse_spec.target.clone(),
                    selected_columns: selected_columns.clone(),
                    browse_spec: Some(browse_spec.clone()),
                };
                return stream_tables_to_sql_writer(
                    facade,
                    task_id,
                    connection_id,
                    *config_revision,
                    &[item],
                    *consistent_snapshot,
                    false,
                    options,
                    &spec.target_label,
                    credential,
                    ssh_credential,
                    cancel_flag,
                    started,
                    writer,
                )
                .await;
            }
            let profile = load_checked_profile(facade, connection_id, *config_revision)?;
            let sql = build_unpaginated_browse_sql(
                profile.dialect,
                browse_spec,
                selected_columns.as_deref(),
            )?;
            let cred = credential.ok_or_else(missing_cred_err)?;
            let (rows_written, bytes_written, cancelled) = stream_sql_into_writer(
                facade,
                task_id,
                &profile,
                browse_spec.target.database.clone(),
                browse_spec.target.schema.clone(),
                sql,
                None,
                *consistent_snapshot,
                &spec.format,
                cred,
                ssh_credential,
                cancel_flag,
                started,
                writer,
            )
            .await?;
            Ok((rows_written, bytes_written, cancelled, Vec::new()))
        }
        ExportScope::FullConfirmedQuery {
            connection_id,
            config_revision,
            database,
            schema,
            confirmed_sql,
            selected_columns,
        } => {
            let profile = load_checked_profile(facade, connection_id, *config_revision)?;
            let cred = credential.ok_or_else(missing_cred_err)?;
            if let ExportFormat::SqlScript { options } = &spec.format {
                if options.content != SqlDumpContent::DataOnly {
                    return Err(EngineError::new(
                        ErrorCategory::Constraint,
                        ExecutionPhase::Prepare,
                        KnownEffect::None,
                        false,
                        "任意 SQL 查询结果导出仅支持「仅数据（INSERT）」模式，不包含建表 DDL。",
                        "请将 SQL 导出内容切换为「仅数据」后再试。",
                    ));
                }
                let (rows_written, bytes_written, cancelled) = stream_query_into_sql_writer(
                    facade,
                    task_id,
                    &profile,
                    database.clone(),
                    schema.clone(),
                    confirmed_sql.clone(),
                    selected_columns.as_deref(),
                    options,
                    &spec.target_label,
                    cred,
                    ssh_credential,
                    cancel_flag,
                    started,
                    writer,
                )
                .await?;
                return Ok((rows_written, bytes_written, cancelled, Vec::new()));
            }
            let (rows_written, bytes_written, cancelled) = stream_sql_into_writer(
                facade,
                task_id,
                &profile,
                database.clone(),
                schema.clone(),
                confirmed_sql.clone(),
                selected_columns.as_deref(),
                false,
                &spec.format,
                cred,
                ssh_credential,
                cancel_flag,
                started,
                writer,
            )
            .await?;
            Ok((rows_written, bytes_written, cancelled, Vec::new()))
        }
        ExportScope::MultiTable {
            connection_id,
            config_revision,
            tables,
            consistent_snapshot,
            continue_on_table_error,
        } => match &spec.format {
            ExportFormat::SqlScript { options } => {
                stream_tables_to_sql_writer(
                    facade,
                    task_id,
                    connection_id,
                    *config_revision,
                    tables,
                    *consistent_snapshot,
                    *continue_on_table_error,
                    options,
                    &spec.target_label,
                    credential,
                    ssh_credential,
                    cancel_flag,
                    started,
                    writer,
                )
                .await
            }
            _ => Err(EngineError::new(
                ErrorCategory::Constraint,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                "当前阶段多表合并单文件导出仅支持 SQL 脚本格式。",
                "请选择 SQL 脚本格式进行多表转储，或打开单表执行 CSV / JSON 导出。",
            )),
        },
    }
}

/// Reloads every `TypedValue::Unloaded` cell in a selection export via a dedicated `Browse`
/// session so exported files never silently contain truncated previews (`ADR-0013`).
#[allow(clippy::too_many_arguments)]
async fn hydrate_unloaded_selection_cells(
    facade: &CoreEngineFacade,
    task_id: &str,
    connection_id: Option<&ConnectionId>,
    config_revision: Option<u64>,
    locators: &[UnloadedCellLocator],
    rows: &mut [TypedRow],
    credential: Option<EphemeralCredential>,
    ssh_credential: Option<EphemeralCredential>,
    started: Instant,
) -> Result<(), EngineError> {
    let (Some(conn_id), Some(expected_rev)) = (connection_id, config_revision) else {
        return Err(EngineError::new(
            ErrorCategory::Constraint,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "选区包含未加载的超长字段，但缺少连接身份信息，无法回读完整原始值。",
            "请改用「全表流式导出」或重新打开表标签后再导出选区。",
        ));
    };
    let profile = load_checked_profile(facade, conn_id, expected_rev)?;
    let cred = credential.ok_or_else(missing_cred_err)?;
    let first_target = &locators[0].row_identity.target;
    let connect_req = connect_request_from_profile_with_ssh(
        &profile,
        cred,
        ssh_credential,
        Some(first_target.database.clone()),
        first_target.schema.clone(),
        SessionPurpose::Browse,
    );
    let sess = facade.open_session(connect_req).await?;

    let _ = facade.store().update_task_progress(
        task_id,
        TaskProgress {
            rows_processed: 0,
            total_rows_estimate: Some(rows.len() as u64),
            bytes_written: 0,
            elapsed_ms: started.elapsed().as_millis() as u64,
            phase_label: format!("正在回读 {} 个超长字段原始值", locators.len()),
            output_path: None,
        },
    );

    let mut reload_err: Option<EngineError> = None;
    for loc in locators {
        let row_idx = loc.row_index as usize;
        let col_idx = loc.column_ordinal as usize;
        if row_idx >= rows.len() || col_idx >= rows[row_idx].values.len() {
            continue;
        }
        match facade
            .fetch_cell_full_value(
                sess.session_id,
                loc.row_identity.clone(),
                loc.column_name.clone(),
            )
            .await
        {
            Ok(full_val) => {
                rows[row_idx].values[col_idx] = full_val;
            }
            Err(err) => {
                reload_err = Some(EngineError::new(
                    ErrorCategory::Conflict,
                    ExecutionPhase::Stream,
                    KnownEffect::None,
                    false,
                    format!(
                        "回读选区超长字段 `{}` 失败（记录可能已被其他会话删除或修改）：{}",
                        loc.column_name, err.ui_detail
                    ),
                    "请刷新表数据后重新选择并导出。",
                ));
                break;
            }
        }
    }

    let _ = facade.close_session(sess.session_id).await;
    if let Some(err) = reload_err {
        return Err(err);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn write_in_memory_tabular_rows(
    facade: &CoreEngineFacade,
    task_id: &str,
    columns: &[ColumnMeta],
    rows: &[TypedRow],
    selected_columns: Option<&[String]>,
    format: &ExportFormat,
    cancel_flag: &AtomicBool,
    started: Instant,
    writer: &mut CountingBufWriter<File>,
) -> Result<(u64, bool), EngineError> {
    let indices = build_projected_column_indices(columns, selected_columns)?;
    let proj_cols = project_columns(columns, &indices);
    let mut encoder = StreamRowEncoder::new(format, &proj_cols);
    encoder.write_start(writer)?;
    let mut count = 0_u64;
    for row in rows {
        if cancel_flag.load(Ordering::SeqCst) {
            return Ok((count, true));
        }
        let proj = project_row(row, &indices);
        encoder.write_row(writer, &proj)?;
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
                    output_path: None,
                },
            );
        }
    }
    encoder.write_end(writer)?;
    Ok((count, false))
}

#[allow(clippy::too_many_arguments)]
async fn stream_query_into_sql_writer(
    facade: &CoreEngineFacade,
    task_id: &str,
    profile: &tableray_domain::ConnectionProfile,
    database: String,
    schema: Option<String>,
    sql: String,
    selected_columns: Option<&[String]>,
    opts: &SqlExportOptions,
    source_summary: &str,
    credential: EphemeralCredential,
    ssh_credential: Option<EphemeralCredential>,
    cancel_flag: Arc<AtomicBool>,
    started: Instant,
    mut writer: CountingBufWriter<File>,
) -> Result<(u64, u64, bool), EngineError> {
    let emitter = Arc::clone(facade.sql_dump_emitter(profile.dialect)?);
    let connect_req = connect_request_from_profile_with_ssh(
        profile,
        credential,
        ssh_credential,
        Some(database.clone()),
        schema.clone(),
        SessionPurpose::Browse,
    );
    let sess = facade.open_session(connect_req).await?;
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

    let target = ObjectIdentity {
        connection_id: profile.connection_id.clone(),
        config_revision: profile.config_revision,
        account_context: String::new(),
        database,
        schema,
        object_type: ObjectType::Table,
        object_name: opts
            .override_target_table_name
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "query_result".to_owned()),
    };

    let mut encoder: Option<(
        crate::transfer::sql_codec::SqlDataRowEncoder<'_>,
        Vec<usize>,
    )> = None;
    let mut rows_written = 0_u64;
    let mut cancelled = false;
    let mut write_err: Option<EngineError> = None;

    let header_ctx = tableray_domain::SqlDumpHeaderContext {
        dialect_label: match profile.dialect {
            Dialect::MySql84 => "MySQL 8.4".to_owned(),
            Dialect::Postgres17 => "PostgreSQL 17".to_owned(),
        },
        source_summary: source_summary.to_owned(),
        generated_at_utc: String::from("live"),
        consistent_snapshot: false,
        uncovered_items: Vec::new(),
    };
    write_io(writer.write_all(emitter.emit_file_header(&header_ctx, opts).as_bytes()))?;
    write_io(writer.write_all(emitter.emit_session_prologue(opts).as_bytes()))?;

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
            match build_projected_column_indices(&batch.columns, selected_columns).and_then(
                |indices| {
                    let proj_cols = project_columns(&batch.columns, &indices);
                    crate::transfer::sql_codec::SqlDataRowEncoder::new(
                        emitter.as_ref(),
                        &target,
                        &proj_cols,
                        opts,
                    )
                    .map(|enc| (enc, indices))
                },
            ) {
                Ok(pair) => encoder = Some(pair),
                Err(err) => {
                    write_err = Some(err);
                    let _ = facade.cancel_run(run.run_id).await;
                    break;
                }
            }
        }
        if let Some((enc, indices)) = encoder.as_mut() {
            for row in &batch.rows {
                let proj = project_row(row, indices);
                if let Err(err) = enc.write_row(&mut writer, &proj) {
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
                            phase_label: format!("SQL 流式导出中：已写 {rows_written} 行"),
                            output_path: None,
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
                "全量 SQL 导出在读取阶段中断，已清理临时文件并保留既有目标文件。",
                "请检查网络连接后重新导出。",
            )
        }));
    }

    if let Some((mut enc, _)) = encoder {
        enc.finish(&mut writer)?;
    }
    write_io(writer.write_all(emitter.emit_session_epilogue(opts).as_bytes()))?;
    let bytes = writer.finish_and_sync()?;
    Ok((rows_written, bytes, false))
}

#[allow(clippy::too_many_arguments)]
async fn stream_sql_into_writer(
    facade: &CoreEngineFacade,
    task_id: &str,
    profile: &tableray_domain::ConnectionProfile,
    database: String,
    schema: Option<String>,
    sql: String,
    selected_columns: Option<&[String]>,
    consistent_snapshot: bool,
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

    let mut in_snapshot_tx = false;
    if consistent_snapshot && let Ok(emitter) = facade.sql_dump_emitter(profile.dialect) {
        for stmt in emitter.consistent_snapshot_begin_sql() {
            if let Err(err) = facade
                .execute_sql_multi(
                    sess.session_id,
                    profile.dialect,
                    stmt,
                    ExecScope::AllStatements,
                    Some(1),
                )
                .await
            {
                let _ = facade.close_session(sess.session_id).await;
                return Err(err);
            }
        }
        in_snapshot_tx = true;
    }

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

    let mut encoder: Option<(StreamRowEncoder, Vec<usize>)> = None;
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
            match build_projected_column_indices(&batch.columns, selected_columns) {
                Ok(indices) => {
                    let proj_cols = project_columns(&batch.columns, &indices);
                    let mut enc = StreamRowEncoder::new(format, &proj_cols);
                    if let Err(err) = enc.write_start(&mut writer) {
                        write_err = Some(err);
                        let _ = facade.cancel_run(run.run_id).await;
                        break;
                    }
                    encoder = Some((enc, indices));
                }
                Err(err) => {
                    write_err = Some(err);
                    let _ = facade.cancel_run(run.run_id).await;
                    break;
                }
            }
        }

        if let Some((enc, indices)) = encoder.as_mut() {
            for row in &batch.rows {
                let proj = project_row(row, indices);
                if let Err(err) = enc.write_row(&mut writer, &proj) {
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
                            output_path: None,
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
    if in_snapshot_tx && let Ok(emitter) = facade.sql_dump_emitter(profile.dialect) {
        let _ = facade
            .execute_sql_multi(
                sess.session_id,
                profile.dialect,
                emitter.consistent_snapshot_end_sql(),
                ExecScope::AllStatements,
                Some(1),
            )
            .await;
    }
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

    if let Some((mut enc, _)) = encoder {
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
                include_header,
                delimiter,
                quote_char,
                line_ending,
                encoding,
                ..
            } => {
                if *encoding == TextFileEncoding::Utf8Bom {
                    write_io(out.write_all(&[0xEF, 0xBB, 0xBF]))?;
                }
                if *include_header {
                    for (i, col) in self.columns.iter().enumerate() {
                        if i > 0 {
                            write_io(out.write_all(&[*delimiter]))?;
                        }
                        write_io(write_csv_escaped_str(
                            out,
                            &col.name,
                            *delimiter,
                            *quote_char,
                        ))?;
                    }
                    write_io(out.write_all(line_ending.as_bytes()))?;
                }
            }
            ExportFormat::Json {
                style: JsonExportStyle::JsonArray,
                ..
            } => {
                write_io(out.write_all(b"[\n"))?;
            }
            ExportFormat::Json {
                style: JsonExportStyle::Ndjson,
                ..
            }
            | ExportFormat::SqlScript { .. } => {}
        }
        Ok(())
    }

    pub fn write_row<W: Write>(&mut self, out: &mut W, row: &TypedRow) -> Result<(), EngineError> {
        match &self.format {
            ExportFormat::Csv {
                mode,
                null_sentinel,
                delimiter,
                quote_char,
                line_ending,
                binary_encoding,
                ..
            } => {
                for (i, cell) in row.values.iter().enumerate() {
                    if i > 0 {
                        write_io(out.write_all(&[*delimiter]))?;
                    }
                    write_io(write_csv_cell(
                        out,
                        cell,
                        *mode,
                        null_sentinel,
                        *delimiter,
                        *quote_char,
                        *binary_encoding,
                    ))?;
                }
                write_io(out.write_all(line_ending.as_bytes()))?;
            }
            ExportFormat::Json {
                style,
                pretty_print,
                preserve_big_numbers_as_string,
                binary_encoding,
            } => {
                if *style == JsonExportStyle::JsonArray {
                    if self.row_index > 0 {
                        write_io(out.write_all(b",\n"))?;
                    }
                    write_io(out.write_all(b"  "))?;
                }
                let pretty = *style == JsonExportStyle::JsonArray && *pretty_print;
                write_io(write_json_row(
                    out,
                    &self.json_keys,
                    row,
                    pretty,
                    *preserve_big_numbers_as_string,
                    *binary_encoding,
                ))?;
                if *style == JsonExportStyle::Ndjson {
                    write_io(out.write_all(b"\n"))?;
                }
            }
            ExportFormat::SqlScript { .. } => {}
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
    quote_char: u8,
    binary_encoding: BinaryEncoding,
) -> std::io::Result<()> {
    match value {
        TypedValue::Null | TypedValue::DbDefault => match null_sentinel {
            CsvNullSentinel::EmptyUnquoted => Ok(()),
            CsvNullSentinel::Custom { token } => {
                write_csv_escaped_str(out, token, delimiter, quote_char)
            }
        },
        TypedValue::EmptyString => {
            if quote_char == 0 {
                Ok(())
            } else {
                out.write_all(&[quote_char, quote_char])
            }
        }
        // Pure database numbers keep numeric representation even in SpreadsheetSafe mode.
        TypedValue::Int64(v) => write!(out, "{v}"),
        TypedValue::UInt64(v) => write!(out, "{v}"),
        TypedValue::Decimal { raw, .. } => write_csv_escaped_str(out, raw, delimiter, quote_char),
        TypedValue::Temporal { raw, .. } => write_csv_escaped_str(out, raw, delimiter, quote_char),
        TypedValue::Text(s) => write_csv_text_cell(out, s, mode, delimiter, quote_char),
        TypedValue::Unloaded { preview, .. } => {
            if let Some(p) = preview {
                write_csv_text_cell(out, p, mode, delimiter, quote_char)
            } else {
                Ok(())
            }
        }
        TypedValue::Blob { bytes, .. }
        | TypedValue::Unknown {
            raw_bytes: bytes, ..
        } => {
            let encoded = format_binary_bytes(bytes, binary_encoding);
            write_csv_escaped_str(out, &encoded, delimiter, quote_char)
        }
    }
}

fn write_csv_text_cell<W: Write>(
    out: &mut W,
    s: &str,
    mode: CsvExportMode,
    delimiter: u8,
    quote_char: u8,
) -> std::io::Result<()> {
    if mode == CsvExportMode::SpreadsheetSafe && needs_spreadsheet_formula_escape(s) {
        let mut prefixed = String::with_capacity(s.len() + 1);
        prefixed.push('\'');
        prefixed.push_str(s);
        return write_csv_escaped_str(out, &prefixed, delimiter, quote_char);
    }
    write_csv_escaped_str(out, s, delimiter, quote_char)
}

fn needs_spreadsheet_formula_escape(s: &str) -> bool {
    let trimmed = s.trim_start_matches(' ');
    matches!(
        trimmed.as_bytes().first(),
        Some(b'=' | b'+' | b'-' | b'@' | b'\t' | b'\r')
    )
}

fn write_csv_escaped_str<W: Write>(
    out: &mut W,
    s: &str,
    delimiter: u8,
    quote_char: u8,
) -> std::io::Result<()> {
    if quote_char == 0 {
        return out.write_all(s.as_bytes());
    }
    let needs_quote = s
        .as_bytes()
        .iter()
        .any(|&b| b == delimiter || b == quote_char || matches!(b, b'\n' | b'\r'));
    if !needs_quote {
        return out.write_all(s.as_bytes());
    }
    out.write_all(&[quote_char])?;
    for &byte in s.as_bytes() {
        if byte == quote_char {
            out.write_all(&[quote_char, quote_char])?;
        } else {
            out.write_all(&[byte])?;
        }
    }
    out.write_all(&[quote_char])
}

fn write_json_row<W: Write>(
    out: &mut W,
    keys: &[String],
    row: &TypedRow,
    pretty: bool,
    preserve_big_numbers_as_string: bool,
    binary_encoding: BinaryEncoding,
) -> std::io::Result<()> {
    if !pretty {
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
            write_json_value(out, cell, preserve_big_numbers_as_string, binary_encoding)?;
        }
        return out.write_all(b"}");
    }

    if row.values.is_empty() {
        return out.write_all(b"{}");
    }
    out.write_all(b"{\n")?;
    for (idx, cell) in row.values.iter().enumerate() {
        if idx > 0 {
            out.write_all(b",\n")?;
        }
        out.write_all(b"    ")?;
        let fallback;
        let key = if let Some(k) = keys.get(idx) {
            k.as_str()
        } else {
            fallback = format!("col_{idx}");
            fallback.as_str()
        };
        serde_json::to_writer(&mut *out, key).map_err(std::io::Error::other)?;
        out.write_all(b": ")?;
        write_json_value(out, cell, preserve_big_numbers_as_string, binary_encoding)?;
    }
    out.write_all(b"\n  }")
}

fn write_json_value<W: Write>(
    out: &mut W,
    value: &TypedValue,
    preserve_big_numbers_as_string: bool,
    binary_encoding: BinaryEncoding,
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
            let encoded = format_binary_bytes(bytes, binary_encoding);
            serde_json::to_writer(out, &encoded).map_err(std::io::Error::other)
        }
    }
}

pub(crate) fn format_binary_bytes(bytes: &[u8], encoding: BinaryEncoding) -> String {
    match encoding {
        BinaryEncoding::HexPrefixed => {
            let mut hex = String::with_capacity(2 + bytes.len() * 2);
            hex.push_str("0x");
            for b in bytes {
                use std::fmt::Write as _;
                let _ = write!(&mut hex, "{b:02x}");
            }
            hex
        }
        BinaryEncoding::Base64 => encode_base64(bytes),
    }
}

/// Pure RFC 4648 Base64 encoder (zero extra dependencies).
fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        let n = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub(crate) fn build_projected_column_indices(
    columns: &[ColumnMeta],
    selected_columns: Option<&[String]>,
) -> Result<Vec<usize>, EngineError> {
    let Some(selected) = selected_columns else {
        return Ok((0..columns.len()).collect());
    };
    if selected.is_empty() {
        return Err(EngineError::new(
            ErrorCategory::Constraint,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "列子集不能为空，请至少勾选一列进行导出。",
            "请在导出选项中至少保留一个列。",
        ));
    }
    let mut indices = Vec::with_capacity(selected.len());
    for name in selected {
        let idx = columns
            .iter()
            .position(|c| c.name == *name)
            .ok_or_else(|| {
                EngineError::new(
                    ErrorCategory::Constraint,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    format!("导出列子集中找不到列 `{name}`。"),
                    "请刷新表结构后重新选择导出列。",
                )
            })?;
        indices.push(idx);
    }
    Ok(indices)
}

pub(crate) fn project_columns(columns: &[ColumnMeta], indices: &[usize]) -> Vec<ColumnMeta> {
    indices
        .iter()
        .enumerate()
        .map(|(new_ord, &orig_idx)| {
            let mut meta = columns[orig_idx].clone();
            meta.ordinal = new_ord as u32;
            meta
        })
        .collect()
}

pub(crate) fn project_row(row: &TypedRow, indices: &[usize]) -> TypedRow {
    TypedRow {
        values: indices
            .iter()
            .map(|&idx| row.values.get(idx).cloned().unwrap_or(TypedValue::Null))
            .collect(),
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

pub(crate) fn build_unpaginated_browse_sql(
    dialect: Dialect,
    spec: &BrowseSpec,
    selected_columns: Option<&[String]>,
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

    let projection = if let Some(cols) = selected_columns {
        if cols.is_empty() {
            return Err(EngineError::new(
                ErrorCategory::Constraint,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                "导出列子集不能为空。",
                "请至少勾选一列。",
            ));
        }
        let mut quoted = Vec::with_capacity(cols.len());
        for col in cols {
            validate_sql_identifier(col, "column")?;
            quoted.push(q(col));
        }
        quoted.join(", ")
    } else {
        "*".to_owned()
    };

    let mut sql = format!("SELECT {projection} FROM {table_ref}");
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
            delimiter,
            ..
        } if *delimiter == b'\t' => "TSV (RFC 4180)",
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
        ExportFormat::SqlScript { options } => match options.content {
            SqlDumpContent::StructureOnly => "SQL（仅结构）",
            SqlDumpContent::DataOnly => "SQL（仅数据）",
            SqlDumpContent::StructureAndData => "SQL（结构与数据）",
        },
    };

    match &spec.scope {
        ExportScope::Selection {
            connection_id,
            rows,
            ..
        } => (
            connection_id
                .clone()
                .unwrap_or_else(|| ConnectionId("local_export".to_owned())),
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
        ExportScope::MultiTable {
            connection_id,
            tables,
            ..
        } => (
            connection_id.clone(),
            format!(
                "多表批量导出（{} 张表）→ {fmt_label} ({})",
                tables.len(),
                spec.target_label
            ),
        ),
    }
}

pub(crate) fn load_checked_profile(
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

pub(crate) fn missing_cred_err() -> EngineError {
    EngineError::new(
        ErrorCategory::Auth,
        ExecutionPhase::Connect,
        KnownEffect::None,
        false,
        "全量流式导出或超长字段回读需要连接凭据。",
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
            output_path: None,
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

pub(crate) fn write_io(res: std::io::Result<()>) -> Result<(), EngineError> {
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

pub(crate) struct CountingBufWriter<W: Write> {
    inner: BufWriter<W>,
    bytes: u64,
}

impl<W: Write> CountingBufWriter<W> {
    pub(crate) fn new(w: W) -> Self {
        Self {
            inner: BufWriter::with_capacity(64 * 1024, w),
            bytes: 0,
        }
    }

    pub(crate) const fn bytes_written(&self) -> u64 {
        self.bytes
    }
}

impl CountingBufWriter<File> {
    pub(crate) fn finish_and_sync(mut self) -> Result<u64, EngineError> {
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
    use crate::CoreEngineConfig;
    use tableray_domain::LineEnding;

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
        let dir = tempfile::tempdir().expect("tempdir");
        let engine =
            CoreEngineFacade::initialize(CoreEngineConfig::with_data_dir(dir.path()), vec![])
                .expect("init");
        let fmt = ExportFormat::Csv {
            mode: CsvExportMode::SpreadsheetSafe,
            null_sentinel: CsvNullSentinel::Custom {
                token: "\\N".to_owned(),
            },
            include_header: true,
            delimiter: b',',
            quote_char: b'"',
            line_ending: LineEnding::Crlf,
            encoding: TextFileEncoding::Utf8,
            binary_encoding: BinaryEncoding::HexPrefixed,
        };
        let preview = preview_export_sample(&engine, &fmt);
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
    fn csv_utf8_bom_custom_delimiter_lf_and_base64_binary() {
        let cols = vec![
            ColumnMeta {
                ordinal: 0,
                name: "k".to_owned(),
                dialect_type: "text".to_owned(),
                nullable: false,
            },
            ColumnMeta {
                ordinal: 1,
                name: "raw".to_owned(),
                dialect_type: "blob".to_owned(),
                nullable: true,
            },
        ];
        let rows = vec![TypedRow {
            values: vec![
                TypedValue::Text("中文".to_owned()),
                TypedValue::Blob {
                    bytes: b"hello".to_vec(),
                    total_len: 5,
                },
            ],
        }];
        let mut buf = Vec::new();
        encode_rows_to_writer(
            &mut buf,
            &cols,
            &rows,
            &ExportFormat::Csv {
                mode: CsvExportMode::Rfc4180Lossless,
                null_sentinel: CsvNullSentinel::EmptyUnquoted,
                include_header: true,
                delimiter: b'\t',
                quote_char: b'"',
                line_ending: LineEnding::Lf,
                encoding: TextFileEncoding::Utf8Bom,
                binary_encoding: BinaryEncoding::Base64,
            },
        )
        .expect("encode tsv bom");
        assert!(buf.starts_with(&[0xEF, 0xBB, 0xBF]));
        let text = std::str::from_utf8(&buf[3..]).expect("utf8");
        assert_eq!(text, "k\traw\n中文\taGVsbG8=\n");
    }

    #[test]
    fn json_preserves_big_integers_and_decimals_and_supports_pretty_print() {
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
                pretty_print: false,
                preserve_big_numbers_as_string: true,
                binary_encoding: BinaryEncoding::HexPrefixed,
            },
        )
        .expect("encode ndjson");
        let text = String::from_utf8(buf).expect("utf8");
        assert_eq!(
            text.trim(),
            "{\"v\":\"18446744073709551615\",\"v_2\":\"12.3400\"}"
        );

        let mut pretty_buf = Vec::new();
        encode_rows_to_writer(
            &mut pretty_buf,
            &cols,
            &rows,
            &ExportFormat::Json {
                style: JsonExportStyle::JsonArray,
                pretty_print: true,
                preserve_big_numbers_as_string: true,
                binary_encoding: BinaryEncoding::HexPrefixed,
            },
        )
        .expect("encode pretty json");
        let pretty_text = String::from_utf8(pretty_buf).expect("utf8");
        assert!(pretty_text.contains("    \"v\": \"18446744073709551615\",\n"));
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
                quote_char: b'"',
                line_ending: LineEnding::Crlf,
                encoding: TextFileEncoding::Utf8,
                binary_encoding: BinaryEncoding::HexPrefixed,
            },
        );
        assert!(res.is_err());
        assert_eq!(
            fs::read(&target).expect("read existing"),
            b"ORIGINAL_SAFE_CONTENT\n"
        );
    }

    #[test]
    fn base64_encoder_matches_rfc4648_vectors() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");
    }
}
