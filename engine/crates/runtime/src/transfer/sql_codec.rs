use std::fs::File;
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use tableray_domain::{
    BatchLimits, ColumnMeta, Dialect, DialectSqlDumpEmitter, EngineError, EphemeralCredential,
    ErrorCategory, ExecScope, ExecutionPhase, KnownEffect, ObjectIdentity, ObjectType, RunState,
    SessionPurpose, SqlDumpContent, SqlDumpHeaderContext, SqlExportOptions, SqlInsertStyle,
    TableExportItem, TableSchemaSnapshot, TaskProgress, TypedRow, UncoveredSchemaItem,
};

use crate::CoreEngineFacade;
use crate::connection::connect_request_from_profile_with_ssh;
use crate::transfer::export::{
    CountingBufWriter, build_projected_column_indices, build_unpaginated_browse_sql,
    load_checked_profile, missing_cred_err, project_columns, project_row, write_io,
};

/// Constant-memory streaming SQL `INSERT` row encoder (`ADR-0013`).
pub struct SqlDataRowEncoder<'a> {
    emitter: &'a dyn DialectSqlDumpEmitter,
    options: &'a SqlExportOptions,
    columns: Vec<ColumnMeta>,
    insert_prefix: String,
    insert_suffix: &'static str,
    max_rows_per_stmt: u32,
    max_bytes_per_stmt: usize,
    stmt_rows: u32,
    stmt_bytes: usize,
    in_statement: bool,
}

impl<'a> SqlDataRowEncoder<'a> {
    pub fn new(
        emitter: &'a dyn DialectSqlDumpEmitter,
        target: &ObjectIdentity,
        columns: &[ColumnMeta],
        options: &'a SqlExportOptions,
    ) -> Result<Self, EngineError> {
        let insert_prefix = emitter.emit_insert_prefix(target, columns, options)?;
        let insert_suffix = emitter.emit_insert_suffix(options);
        let (max_rows_per_stmt, max_bytes_per_stmt) = match options.insert_style {
            SqlInsertStyle::SingleRow => (1, usize::MAX),
            SqlInsertStyle::Extended {
                max_rows_per_stmt,
                max_bytes_per_stmt,
            }
            | SqlInsertStyle::InsertIgnore {
                max_rows_per_stmt,
                max_bytes_per_stmt,
            } => (
                max_rows_per_stmt.max(1),
                (max_bytes_per_stmt as usize).max(1024),
            ),
        };
        Ok(Self {
            emitter,
            options,
            columns: columns.to_vec(),
            insert_prefix,
            insert_suffix,
            max_rows_per_stmt,
            max_bytes_per_stmt,
            stmt_rows: 0,
            stmt_bytes: 0,
            in_statement: false,
        })
    }

    pub fn write_row<W: Write>(&mut self, out: &mut W, row: &TypedRow) -> Result<(), EngineError> {
        let mut tuple = String::with_capacity(self.columns.len() * 12 + 2);
        tuple.push('(');
        for (idx, col) in self.columns.iter().enumerate() {
            if idx > 0 {
                tuple.push_str(", ");
            }
            let val = row
                .values
                .get(idx)
                .unwrap_or(&tableray_domain::TypedValue::Null);
            let lit = self.emitter.format_typed_value_literal(val, col)?;
            tuple.push_str(&lit);
        }
        tuple.push(')');

        let nl = self.options.line_ending.as_bytes();
        let needs_flush = self.in_statement
            && (self.stmt_rows >= self.max_rows_per_stmt
                || self.stmt_bytes + tuple.len() + 2 > self.max_bytes_per_stmt);

        if needs_flush {
            write_io(out.write_all(self.insert_suffix.as_bytes()))?;
            write_io(out.write_all(nl))?;
            self.in_statement = false;
            self.stmt_rows = 0;
            self.stmt_bytes = 0;
        }

        if !self.in_statement {
            write_io(out.write_all(self.insert_prefix.as_bytes()))?;
            write_io(out.write_all(tuple.as_bytes()))?;
            self.in_statement = true;
            self.stmt_rows = 1;
            self.stmt_bytes = self.insert_prefix.len() + tuple.len();
        } else {
            write_io(out.write_all(b", "))?;
            write_io(out.write_all(tuple.as_bytes()))?;
            self.stmt_rows += 1;
            self.stmt_bytes += 2 + tuple.len();
        }

        if self.max_rows_per_stmt == 1 {
            write_io(out.write_all(self.insert_suffix.as_bytes()))?;
            write_io(out.write_all(nl))?;
            self.in_statement = false;
            self.stmt_rows = 0;
            self.stmt_bytes = 0;
        }
        Ok(())
    }

    pub fn finish<W: Write>(&mut self, out: &mut W) -> Result<(), EngineError> {
        if self.in_statement {
            write_io(out.write_all(self.insert_suffix.as_bytes()))?;
            write_io(out.write_all(self.options.line_ending.as_bytes()))?;
            self.in_statement = false;
            self.stmt_rows = 0;
            self.stmt_bytes = 0;
        }
        Ok(())
    }
}

/// Pure helper encoding a slice of rows into SQL `INSERT` statements (used by `Copy As`, preview, and tests).
pub fn encode_sql_data_rows_to_writer<W: Write>(
    out: &mut W,
    emitter: &dyn DialectSqlDumpEmitter,
    target: &ObjectIdentity,
    columns: &[ColumnMeta],
    rows: &[TypedRow],
    options: &SqlExportOptions,
) -> Result<(), EngineError> {
    let mut enc = SqlDataRowEncoder::new(emitter, target, columns, options)?;
    for row in rows {
        enc.write_row(out, row)?;
    }
    enc.finish(out)
}

/// Executes a streaming SQL script export for one or more tables (`FullTableBrowse` or `MultiTable`).
#[allow(clippy::too_many_arguments)]
pub async fn stream_tables_to_sql_writer(
    facade: &CoreEngineFacade,
    task_id: &str,
    connection_id: &tableray_domain::ConnectionId,
    config_revision: u64,
    tables: &[TableExportItem],
    consistent_snapshot: bool,
    continue_on_table_error: bool,
    opts: &SqlExportOptions,
    source_summary: &str,
    credential: Option<EphemeralCredential>,
    ssh_credential: Option<EphemeralCredential>,
    cancel_flag: Arc<AtomicBool>,
    started: Instant,
    mut writer: CountingBufWriter<File>,
) -> Result<(u64, u64, bool, Vec<String>), EngineError> {
    if tables.is_empty() {
        return Err(EngineError::new(
            ErrorCategory::Constraint,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "未选择任何要导出的表。",
            "请至少勾选一张表后再导出。",
        ));
    }

    let profile = load_checked_profile(facade, connection_id, config_revision)?;
    if opts.dialect != profile.dialect {
        return Err(EngineError::new(
            ErrorCategory::Constraint,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!(
                "SQL 导出方言（{:?}）与目标连接方言（{:?}）不一致。",
                opts.dialect, profile.dialect
            ),
            "请重新打开导出面板以同步目标连接方言。",
        ));
    }
    let emitter = Arc::clone(facade.sql_dump_emitter(profile.dialect)?);
    let cred = credential.ok_or_else(missing_cred_err)?;

    let first_db = tables[0].target.database.clone();
    let first_schema = tables[0].target.schema.clone();
    let connect_req = connect_request_from_profile_with_ssh(
        &profile,
        cred.clone(),
        ssh_credential.clone(),
        Some(first_db.clone()),
        first_schema.clone(),
        SessionPurpose::Browse,
    );
    let browse_sess = facade.open_session(connect_req).await?;

    // Capture schema snapshots via Metadata session when DDL or sequence sync is needed.
    let need_snapshots =
        opts.content != SqlDumpContent::DataOnly || opts.sync_auto_increment_or_sequence;
    let mut snapshots: Vec<Option<TableSchemaSnapshot>> = vec![None; tables.len()];
    let mut all_uncovered: Vec<UncoveredSchemaItem> = Vec::new();
    let mut prepared_ddls: Vec<Option<String>> = vec![None; tables.len()];

    if need_snapshots {
        let meta_req = connect_request_from_profile_with_ssh(
            &profile,
            cred,
            ssh_credential,
            Some(first_db),
            first_schema,
            SessionPurpose::Metadata,
        );
        let meta_sess = match facade.open_session(meta_req).await {
            Ok(s) => s,
            Err(err) => {
                let _ = facade.close_session(browse_sess.session_id).await;
                return Err(err);
            }
        };

        for (idx, item) in tables.iter().enumerate() {
            if cancel_flag.load(Ordering::SeqCst) {
                let _ = facade.close_session(meta_sess.session_id).await;
                let _ = facade.close_session(browse_sess.session_id).await;
                return Ok((0, 0, true, Vec::new()));
            }
            match facade
                .capture_table_schema_snapshot(meta_sess.session_id, item.target.clone())
                .await
            {
                Ok(snap) => {
                    if opts.content != SqlDumpContent::DataOnly {
                        match emitter.emit_table_ddl(&snap, opts) {
                            Ok((ddl, uncovered)) => {
                                all_uncovered.extend(uncovered);
                                prepared_ddls[idx] = Some(ddl);
                            }
                            Err(err) if continue_on_table_error => {
                                all_uncovered.push(UncoveredSchemaItem {
                                    category: "ddl_error".to_owned(),
                                    name: item.target.object_name.clone(),
                                    reason: err.ui_detail,
                                });
                            }
                            Err(err) => {
                                let _ = facade.close_session(meta_sess.session_id).await;
                                let _ = facade.close_session(browse_sess.session_id).await;
                                return Err(err);
                            }
                        }
                    }
                    snapshots[idx] = Some(snap);
                }
                Err(err) if continue_on_table_error => {
                    all_uncovered.push(UncoveredSchemaItem {
                        category: "metadata_error".to_owned(),
                        name: item.target.object_name.clone(),
                        reason: err.ui_detail,
                    });
                }
                Err(err) => {
                    let _ = facade.close_session(meta_sess.session_id).await;
                    let _ = facade.close_session(browse_sess.session_id).await;
                    return Err(err);
                }
            }
        }
        let _ = facade.close_session(meta_sess.session_id).await;
    }

    let dialect_label = match profile.dialect {
        Dialect::MySql84 => "MySQL 8.4",
        Dialect::Postgres17 => "PostgreSQL 17",
    };
    let header_ctx = SqlDumpHeaderContext {
        dialect_label: dialect_label.to_owned(),
        source_summary: source_summary.to_owned(),
        generated_at_utc: current_utc_rfc3339(),
        consistent_snapshot,
        uncovered_items: all_uncovered.clone(),
    };
    let header = emitter.emit_file_header(&header_ctx, opts);
    let prologue = emitter.emit_session_prologue(opts);
    write_io(writer.write_all(header.as_bytes()))?;
    write_io(writer.write_all(prologue.as_bytes()))?;

    let mut in_snapshot_tx = false;
    if consistent_snapshot && opts.content != SqlDumpContent::StructureOnly {
        for stmt in emitter.consistent_snapshot_begin_sql() {
            if let Err(err) = facade
                .execute_sql_multi(
                    browse_sess.session_id,
                    profile.dialect,
                    stmt,
                    ExecScope::AllStatements,
                    Some(1),
                )
                .await
            {
                let _ = facade.close_session(browse_sess.session_id).await;
                return Err(err);
            }
        }
        in_snapshot_tx = true;
    }

    let nl = opts.line_ending.as_bytes();
    let mut total_rows = 0_u64;
    let mut cancelled = false;
    let mut fatal_err: Option<EngineError> = None;

    for (idx, item) in tables.iter().enumerate() {
        if cancel_flag.load(Ordering::SeqCst) {
            cancelled = true;
            break;
        }
        let tbl_label = item.target.schema.as_ref().map_or_else(
            || format!("{}.{}", item.target.database, item.target.object_name),
            |s| format!("{}.{}.{}", item.target.database, s, item.target.object_name),
        );
        let _ = facade.store().update_task_progress(
            task_id,
            TaskProgress {
                rows_processed: total_rows,
                total_rows_estimate: None,
                bytes_written: writer.bytes_written(),
                elapsed_ms: started.elapsed().as_millis() as u64,
                phase_label: format!("导出表 {}/{}: {tbl_label}", idx + 1, tables.len()),
                output_path: None,
            },
        );

        let comment = format!("-- Table: {tbl_label}");
        write_io(writer.write_all(comment.as_bytes()))?;
        write_io(writer.write_all(nl))?;

        if let Some(ddl) = &prepared_ddls[idx] {
            write_io(writer.write_all(ddl.as_bytes()))?;
            write_io(writer.write_all(nl))?;
        }

        if opts.content != SqlDumpContent::StructureOnly {
            let browse_spec =
                item.browse_spec
                    .clone()
                    .unwrap_or_else(|| tableray_domain::BrowseSpec {
                        target: item.target.clone(),
                        filters: Vec::new(),
                        sorts: Vec::new(),
                        page_size: 500,
                        page_offset: 0,
                        cursor_pk_values: None,
                    });
            let sql = match build_unpaginated_browse_sql(
                profile.dialect,
                &browse_spec,
                item.selected_columns.as_deref(),
            ) {
                Ok(s) => s,
                Err(err) if continue_on_table_error => {
                    let msg = format!("-- [SKIPPED] {tbl_label}: {}", err.ui_detail);
                    write_io(writer.write_all(msg.as_bytes()))?;
                    write_io(writer.write_all(nl))?;
                    continue;
                }
                Err(err) => {
                    fatal_err = Some(err);
                    break;
                }
            };

            let wrap_mysql_table_data_tx = profile.dialect == Dialect::MySql84
                && opts.wrap_in_transaction
                && opts.content == SqlDumpContent::StructureAndData;
            if wrap_mysql_table_data_tx {
                write_io(writer.write_all(b"START TRANSACTION;"))?;
                write_io(writer.write_all(nl))?;
            }

            let limits = BatchLimits {
                max_rows: facade.config().batch_max_rows,
                max_bytes: facade.config().batch_max_bytes,
                max_total_rows: None,
                preview_threshold_bytes: usize::MAX,
            };

            let run = match facade.start_query_with_limits(browse_sess.session_id, sql, limits) {
                Ok(r) => r,
                Err(err) if continue_on_table_error => {
                    let msg = format!("-- [SKIPPED] {tbl_label}: {}", err.ui_detail);
                    write_io(writer.write_all(msg.as_bytes()))?;
                    write_io(writer.write_all(nl))?;
                    continue;
                }
                Err(err) => {
                    fatal_err = Some(err);
                    break;
                }
            };

            let mut row_encoder: Option<SqlDataRowEncoder<'_>> = None;
            let mut table_write_err: Option<EngineError> = None;

            loop {
                let batch = match facade.read_next_live_batch(run.run_id).await {
                    Ok(Some(b)) => b,
                    Ok(None) => break,
                    Err(err) => {
                        table_write_err = Some(err);
                        break;
                    }
                };
                if cancel_flag.load(Ordering::SeqCst) {
                    cancelled = true;
                    let _ = facade.cancel_run(run.run_id).await;
                    break;
                }
                if row_encoder.is_none() && !batch.columns.is_empty() {
                    match SqlDataRowEncoder::new(
                        emitter.as_ref(),
                        &item.target,
                        &batch.columns,
                        opts,
                    ) {
                        Ok(enc) => row_encoder = Some(enc),
                        Err(err) => {
                            table_write_err = Some(err);
                            let _ = facade.cancel_run(run.run_id).await;
                            break;
                        }
                    }
                }
                if let Some(enc) = row_encoder.as_mut() {
                    for row in &batch.rows {
                        if let Err(err) = enc.write_row(&mut writer, row) {
                            table_write_err = Some(err);
                            break;
                        }
                        total_rows += 1;
                        if total_rows.is_multiple_of(4096) {
                            let _ = facade.store().update_task_progress(
                                task_id,
                                TaskProgress {
                                    rows_processed: total_rows,
                                    total_rows_estimate: None,
                                    bytes_written: writer.bytes_written(),
                                    elapsed_ms: started.elapsed().as_millis() as u64,
                                    phase_label: format!(
                                        "SQL 导出 {}/{}: {tbl_label}（已写 {total_rows} 行）",
                                        idx + 1,
                                        tables.len()
                                    ),
                                    output_path: None,
                                },
                            );
                        }
                    }
                    if table_write_err.is_some() {
                        let _ = facade.cancel_run(run.run_id).await;
                        break;
                    }
                }
                drop(batch);
            }

            let terminal_state = drain_live_run(facade, run.run_id).await?;
            let run_err = facade.live_run_error(run.run_id);
            facade.close_result(run.run_id);

            if cancelled || terminal_state == RunState::Cancelled {
                cancelled = true;
                break;
            }
            if let Some(err) = table_write_err.or_else(|| {
                if matches!(
                    terminal_state,
                    RunState::Failed | RunState::UnknownAfterDisconnect
                ) {
                    Some(run_err.unwrap_or_else(|| {
                        EngineError::new(
                            ErrorCategory::Network,
                            ExecutionPhase::Stream,
                            KnownEffect::None,
                            true,
                            format!("导出表 {tbl_label} 时连接中断。"),
                            "请检查网络后重试。",
                        )
                    }))
                } else {
                    None
                }
            }) {
                if continue_on_table_error {
                    let msg = format!("-- [ERROR] {tbl_label}: {}", err.ui_detail);
                    write_io(writer.write_all(msg.as_bytes()))?;
                    write_io(writer.write_all(nl))?;
                    continue;
                }
                fatal_err = Some(err);
                break;
            }

            if let Some(mut enc) = row_encoder {
                enc.finish(&mut writer)?;
            }
            if wrap_mysql_table_data_tx {
                write_io(writer.write_all(b"COMMIT;"))?;
                write_io(writer.write_all(nl))?;
            }
            if let Some(snap) = &snapshots[idx] {
                let post = emitter.emit_table_post_data(snap, opts);
                if !post.is_empty() {
                    write_io(writer.write_all(post.as_bytes()))?;
                }
            }
            write_io(writer.write_all(nl))?;
        }
    }

    if in_snapshot_tx {
        let _ = facade
            .execute_sql_multi(
                browse_sess.session_id,
                profile.dialect,
                emitter.consistent_snapshot_end_sql(),
                ExecScope::AllStatements,
                Some(1),
            )
            .await;
    }
    let _ = facade.close_session(browse_sess.session_id).await;

    if let Some(err) = fatal_err {
        return Err(err);
    }
    if cancelled {
        return Ok((total_rows, 0, true, Vec::new()));
    }

    let epilogue = emitter.emit_session_epilogue(opts);
    write_io(writer.write_all(epilogue.as_bytes()))?;
    let bytes = writer.finish_and_sync()?;
    let uncovered_summary = all_uncovered
        .into_iter()
        .map(|u| format!("[{}] {}: {}", u.category, u.name, u.reason))
        .collect();
    Ok((total_rows, bytes, false, uncovered_summary))
}

/// Executes an in-memory SQL `INSERT` script export (`Selection` or `LoadedBuffer`, DataOnly).
#[allow(clippy::too_many_arguments)]
pub fn write_in_memory_sql_rows(
    facade: &CoreEngineFacade,
    task_id: &str,
    source_identity: Option<&ObjectIdentity>,
    columns: &[ColumnMeta],
    rows: &[TypedRow],
    selected_columns: Option<&[String]>,
    opts: &SqlExportOptions,
    source_summary: &str,
    cancel_flag: &AtomicBool,
    started: Instant,
    mut writer: CountingBufWriter<File>,
) -> Result<(u64, u64, bool, Vec<String>), EngineError> {
    if opts.content == SqlDumpContent::StructureOnly {
        return Err(EngineError::new(
            ErrorCategory::Constraint,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "选区/当前已读缓存不包含完整表 DDL，仅支持「仅数据」SQL 导出。",
            "如需导出表结构 DDL，请选择「全表导出」或从对象树右键转储 SQL。",
        ));
    }
    let emitter = facade.sql_dump_emitter(opts.dialect)?;
    let indices = build_projected_column_indices(columns, selected_columns)?;
    let proj_cols = project_columns(columns, &indices);
    let target = source_identity.cloned().unwrap_or_else(|| ObjectIdentity {
        connection_id: tableray_domain::ConnectionId("local_export".to_owned()),
        config_revision: 0,
        account_context: String::new(),
        database: "database".to_owned(),
        schema: (opts.dialect == Dialect::Postgres17).then(|| "public".to_owned()),
        object_type: ObjectType::Table,
        object_name: "exported_rows".to_owned(),
    });

    let dialect_label = match opts.dialect {
        Dialect::MySql84 => "MySQL 8.4",
        Dialect::Postgres17 => "PostgreSQL 17",
    };
    let header_ctx = SqlDumpHeaderContext {
        dialect_label: dialect_label.to_owned(),
        source_summary: source_summary.to_owned(),
        generated_at_utc: current_utc_rfc3339(),
        consistent_snapshot: false,
        uncovered_items: Vec::new(),
    };
    let header = emitter.emit_file_header(&header_ctx, opts);
    let prologue = emitter.emit_session_prologue(opts);
    write_io(writer.write_all(header.as_bytes()))?;
    write_io(writer.write_all(prologue.as_bytes()))?;

    let mut enc = SqlDataRowEncoder::new(emitter.as_ref(), &target, &proj_cols, opts)?;
    let mut count = 0_u64;
    for row in rows {
        if cancel_flag.load(Ordering::SeqCst) {
            return Ok((count, writer.bytes_written(), true, Vec::new()));
        }
        let proj = project_row(row, &indices);
        enc.write_row(&mut writer, &proj)?;
        count += 1;
        if count.is_multiple_of(4096) {
            let _ = facade.store().update_task_progress(
                task_id,
                TaskProgress {
                    rows_processed: count,
                    total_rows_estimate: Some(rows.len() as u64),
                    bytes_written: writer.bytes_written(),
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    phase_label: format!("正在写出 SQL 第 {count} 行"),
                    output_path: None,
                },
            );
        }
    }
    enc.finish(&mut writer)?;
    let epilogue = emitter.emit_session_epilogue(opts);
    write_io(writer.write_all(epilogue.as_bytes()))?;
    let bytes = writer.finish_and_sync()?;
    Ok((count, bytes, false, Vec::new()))
}

async fn drain_live_run(facade: &CoreEngineFacade, run_id: u64) -> Result<RunState, EngineError> {
    let mut last_seq = 0_u64;
    let mut terminal_state = RunState::Completed;
    loop {
        let events = facade.next_live_events(run_id, last_seq).await?;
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
    Ok(terminal_state)
}

fn current_utc_rfc3339() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    let ss = rem % 60;
    // Civil date from days since 1970-01-01 (Howard Hinnant algorithm).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}
