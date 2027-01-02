use std::collections::HashSet;
use std::time::Instant;

use futures_util::StreamExt;
use mysql_async::prelude::*;
use mysql_async::{Conn, Params, Row, Value};
use tableray_domain::{
    BrowsePageResult, BrowseSpec, CapabilityMatrix, ColumnEditInfo, ColumnEditMode, ColumnMeta,
    ConnectionId, DatabaseEntry, EngineError, EngineKind, ErrorCategory, ExecutionPhase,
    FilterOperator, KnownEffect, MultiResultExecutionReport, ObjectIdentity, ObjectSummary,
    ObjectType, PaginationStability, ResultSetSummary, SafetyProfile, ServerVersion, ServerWarning,
    SqlStatementSpan, SupportTier, TableEditCapability, TableKeyInfo, TransactionState,
    compute_table_schema_digest, parse_server_version, validate_sql_identifier,
};

use crate::decode::{columns_to_meta, decode_row_with_threshold};
use crate::session::{
    map_mysql_error, quote_mysql_ident, read_only_var_name, typed_value_to_mysql_param,
};

pub(crate) async fn inspect_capabilities(
    conn: &mut Conn,
    engine_kind: EngineKind,
    safety_profile: SafetyProfile,
    cached_raw_version: &str,
    cached_parsed: Option<&ServerVersion>,
) -> Result<CapabilityMatrix, EngineError> {
    let ro_var = read_only_var_name(cached_parsed);
    let sql = format!("SELECT VERSION(), CURRENT_USER(), COALESCE(@@SESSION.{ro_var}, 0)");
    let row: Option<(String, String, u8)> = conn
        .query_first(sql)
        .await
        .map_err(|err| map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;
    let (server_version, account_context, ro_flag) =
        row.unwrap_or_else(|| (cached_raw_version.to_owned(), String::new(), 0));
    let parsed_version = cached_parsed
        .cloned()
        .or_else(|| parse_server_version(engine_kind, &server_version));
    let server_read_only = ro_flag == 1;

    Ok(CapabilityMatrix::derive_from_probe(
        engine_kind,
        server_version,
        parsed_version,
        account_context,
        safety_profile,
        server_read_only,
        Vec::new(),
    ))
}

pub(crate) async fn list_databases(conn: &mut Conn) -> Result<Vec<DatabaseEntry>, EngineError> {
    let names: Vec<String> = conn
        .query("SHOW DATABASES")
        .await
        .map_err(|err| map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;
    Ok(names
        .into_iter()
        .map(|name| {
            let is_system = matches!(
                name.as_str(),
                "mysql" | "information_schema" | "performance_schema" | "sys"
            );
            DatabaseEntry {
                name,
                is_system,
                accessible: true,
            }
        })
        .collect())
}

pub(crate) async fn list_objects(
    conn: &mut Conn,
    connection_id: &ConnectionId,
    config_revision: u64,
    account_context: &str,
    database: &str,
) -> Result<Vec<ObjectSummary>, EngineError> {
    validate_sql_identifier(database, "database")?;
    let rows: Vec<(String, String, Option<u64>, Option<String>)> = conn
        .exec(
            "SELECT TABLE_NAME, TABLE_TYPE, TABLE_ROWS, TABLE_COMMENT
             FROM information_schema.TABLES
             WHERE TABLE_SCHEMA = ?
             ORDER BY TABLE_TYPE ASC, TABLE_NAME ASC",
            Params::Positional(vec![Value::Bytes(database.as_bytes().to_vec())]),
        )
        .await
        .map_err(|err| map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    Ok(rows
        .into_iter()
        .map(|(name, table_type, est_rows, comment)| {
            let object_type = if table_type.eq_ignore_ascii_case("VIEW") {
                ObjectType::View
            } else {
                ObjectType::Table
            };
            ObjectSummary {
                identity: ObjectIdentity {
                    connection_id: connection_id.clone(),
                    config_revision,
                    account_context: account_context.to_owned(),
                    database: database.to_owned(),
                    schema: None,
                    object_type,
                    object_name: name,
                },
                estimated_rows: est_rows,
                comment: comment.filter(|c| !c.is_empty()),
                is_accessible: true,
            }
        })
        .collect())
}

pub(crate) async fn describe_table_keys(
    conn: &mut Conn,
    target: &ObjectIdentity,
) -> Result<TableKeyInfo, EngineError> {
    validate_sql_identifier(&target.database, "database")?;
    validate_sql_identifier(&target.object_name, "table")?;

    let col_rows: Vec<(u32, String, String, String)> = conn
        .exec(
            "SELECT ORDINAL_POSITION, COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE
             FROM information_schema.COLUMNS
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?
             ORDER BY ORDINAL_POSITION ASC",
            Params::Positional(vec![
                Value::Bytes(target.database.as_bytes().to_vec()),
                Value::Bytes(target.object_name.as_bytes().to_vec()),
            ]),
        )
        .await
        .map_err(|err| map_mysql_error(&err, ExecutionPhase::Prepare, KnownEffect::None))?;

    let columns: Vec<ColumnMeta> = col_rows
        .into_iter()
        .enumerate()
        .map(|(idx, (_, name, dialect_type, is_null))| ColumnMeta {
            ordinal: idx as u32,
            name,
            dialect_type,
            nullable: is_null.eq_ignore_ascii_case("YES"),
        })
        .collect();

    let pk_columns: Vec<String> = conn
        .exec(
            "SELECT COLUMN_NAME
             FROM information_schema.KEY_COLUMN_USAGE
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? AND CONSTRAINT_NAME = 'PRIMARY'
             ORDER BY ORDINAL_POSITION ASC",
            Params::Positional(vec![
                Value::Bytes(target.database.as_bytes().to_vec()),
                Value::Bytes(target.object_name.as_bytes().to_vec()),
            ]),
        )
        .await
        .map_err(|err| map_mysql_error(&err, ExecutionPhase::Prepare, KnownEffect::None))?;

    Ok(TableKeyInfo {
        primary_key_columns: pk_columns,
        columns,
        is_partitioned_parent: false,
        is_foreign_table: false,
    })
}

pub(crate) async fn describe_table_edit_capability(
    conn: &mut Conn,
    target: &ObjectIdentity,
    safety_profile: SafetyProfile,
    parsed_version: Option<&ServerVersion>,
    support_tier: SupportTier,
) -> Result<TableEditCapability, EngineError> {
    validate_sql_identifier(&target.database, "database")?;
    validate_sql_identifier(&target.object_name, "table")?;

    let table_row: Option<(String, Option<String>)> = conn
        .exec_first(
            "SELECT TABLE_TYPE, ENGINE
             FROM information_schema.TABLES
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?",
            Params::Positional(vec![
                Value::Bytes(target.database.as_bytes().to_vec()),
                Value::Bytes(target.object_name.as_bytes().to_vec()),
            ]),
        )
        .await
        .map_err(|err| map_mysql_error(&err, ExecutionPhase::Prepare, KnownEffect::None))?;

    let Some((table_type, engine_opt)) = table_row else {
        return Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!(
                "未找到目标表 `{}`.`{}`",
                target.database, target.object_name
            ),
            "请刷新对象树后再试。",
        ));
    };

    type MySqlColumnEditRow = (u32, String, String, String, String, Option<String>, String);
    let col_rows: Vec<MySqlColumnEditRow> = conn
        .exec(
            "SELECT ORDINAL_POSITION, COLUMN_NAME, COLUMN_TYPE, DATA_TYPE, IS_NULLABLE, COLUMN_DEFAULT, EXTRA
             FROM information_schema.COLUMNS
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?
             ORDER BY ORDINAL_POSITION ASC",
            Params::Positional(vec![
                Value::Bytes(target.database.as_bytes().to_vec()),
                Value::Bytes(target.object_name.as_bytes().to_vec()),
            ]),
        )
        .await
        .map_err(|err| map_mysql_error(&err, ExecutionPhase::Prepare, KnownEffect::None))?;

    let pk_columns: Vec<String> = conn
        .exec(
            "SELECT COLUMN_NAME
             FROM information_schema.KEY_COLUMN_USAGE
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? AND CONSTRAINT_NAME = 'PRIMARY'
             ORDER BY ORDINAL_POSITION ASC",
            Params::Positional(vec![
                Value::Bytes(target.database.as_bytes().to_vec()),
                Value::Bytes(target.object_name.as_bytes().to_vec()),
            ]),
        )
        .await
        .map_err(|err| map_mysql_error(&err, ExecutionPhase::Prepare, KnownEffect::None))?;

    let pk_set: HashSet<&str> = pk_columns.iter().map(String::as_str).collect();
    let ro_var = read_only_var_name(parsed_version);
    let ro_sql = format!("SELECT COALESCE(@@SESSION.{ro_var}, 0)");
    let ro_flag: Option<u8> = conn
        .query_first(ro_sql)
        .await
        .map_err(|err| map_mysql_error(&err, ExecutionPhase::Prepare, KnownEffect::None))?;
    let server_read_only = ro_flag == Some(1);

    let read_only_reason = if safety_profile == SafetyProfile::ReadOnlyGuard {
        Some("当前连接启用了 ReadOnlyGuard 只读护栏，禁止图形编辑。".to_owned())
    } else if support_tier == SupportTier::Tier3ReadOnlyFallback {
        Some("当前服务端处于只读兜底模式（Tier 3），已禁用图形行编辑。".to_owned())
    } else if server_read_only {
        Some("当前数据库会话为只读模式，禁止图形编辑。".to_owned())
    } else if !table_type.eq_ignore_ascii_case("BASE TABLE") {
        Some("仅支持实体基表原位编辑，视图或系统对象不可图形编辑。".to_owned())
    } else if !engine_opt
        .as_deref()
        .is_some_and(|e| e.eq_ignore_ascii_case("InnoDB"))
    {
        Some(format!(
            "MySQL 图形编辑仅支持 InnoDB 事务表（当前引擎：{}）。",
            engine_opt.unwrap_or_else(|| "未知".to_owned())
        ))
    } else if pk_columns.is_empty() {
        Some("当前表缺少主键，仅允许具备完整主键的单表原位编辑。".to_owned())
    } else {
        None
    };

    let table_editable = read_only_reason.is_none();
    let columns: Vec<ColumnEditInfo> = col_rows
        .into_iter()
        .enumerate()
        .map(
            |(idx, (_, name, dialect_type, data_type, is_null, col_default, extra))| {
                let nullable = is_null.eq_ignore_ascii_case("YES");
                let is_primary_key = pk_set.contains(name.as_str());
                let extra_upper = extra.to_uppercase();
                let is_generated = extra_upper.contains("GENERATED");
                let is_auto_inc = extra_upper.contains("AUTO_INCREMENT");
                let has_default = col_default.is_some() || is_auto_inc;

                let edit_mode = if !table_editable {
                    ColumnEditMode::ReadOnly {
                        reason: read_only_reason
                            .clone()
                            .unwrap_or_else(|| "表不可编辑".to_owned()),
                    }
                } else if is_generated {
                    ColumnEditMode::ReadOnly {
                        reason: "生成列（GENERATED）不可直接编辑。".to_owned(),
                    }
                } else if is_primary_key {
                    ColumnEditMode::ReadOnly {
                        reason: "主键列不允许在已有行上原位修改。".to_owned(),
                    }
                } else if !crate::adapter::is_mariadb_special_string_type(&data_type)
                    && is_mysql_non_text_editable_type(&data_type)
                {
                    ColumnEditMode::NullOnlyWhenNullable {
                        reason: format!(
                            "类型 {data_type} 不可原位文本编辑（可查看/导出；可空列允许置为 NULL）。"
                        ),
                    }
                } else {
                    ColumnEditMode::Editable
                };

                ColumnEditInfo {
                    meta: ColumnMeta {
                        ordinal: idx as u32,
                        name,
                        dialect_type,
                        nullable,
                    },
                    is_primary_key,
                    is_generated,
                    is_auto_increment_or_identity: is_auto_inc,
                    has_default,
                    edit_mode,
                }
            },
        )
        .collect();

    let schema_digest = compute_table_schema_digest(target, &pk_columns, &columns);
    Ok(TableEditCapability {
        target: target.clone(),
        schema_digest,
        editable: table_editable,
        read_only_reason,
        primary_key_columns: pk_columns,
        columns,
    })
}

fn is_mysql_non_text_editable_type(data_type: &str) -> bool {
    matches!(
        data_type.to_ascii_lowercase().as_str(),
        "blob"
            | "tinyblob"
            | "mediumblob"
            | "longblob"
            | "binary"
            | "varbinary"
            | "geometry"
            | "point"
            | "linestring"
            | "polygon"
            | "multipoint"
            | "multilinestring"
            | "multipolygon"
            | "geomcollection"
            | "geometrycollection"
    )
}

pub(crate) async fn browse_table(
    conn: &mut Conn,
    session_tz: &str,
    spec: &BrowseSpec,
    key_info: &TableKeyInfo,
    preview_threshold: usize,
) -> Result<BrowsePageResult, EngineError> {
    validate_sql_identifier(&spec.target.database, "database")?;
    validate_sql_identifier(&spec.target.object_name, "table")?;

    let page_size = spec.page_size.clamp(1, 1000);
    let mut where_parts: Vec<String> = Vec::new();
    let mut params: Vec<Value> = Vec::new();

    for filter in &spec.filters {
        validate_sql_identifier(&filter.column_name, "filter column")?;
        let col_q = quote_mysql_ident(&filter.column_name);
        match filter.operator {
            FilterOperator::IsNull => where_parts.push(format!("{col_q} IS NULL")),
            FilterOperator::IsNotNull => where_parts.push(format!("{col_q} IS NOT NULL")),
            op => {
                let Some(val) = &filter.value else {
                    return Err(EngineError::new(
                        ErrorCategory::Protocol,
                        ExecutionPhase::Prepare,
                        KnownEffect::None,
                        false,
                        format!("筛选列 `{}` 缺少比较值。", filter.column_name),
                        "请提供筛选值或选择 IS NULL / IS NOT NULL。",
                    ));
                };
                let sql_op = match op {
                    FilterOperator::Eq => "=",
                    FilterOperator::NotEq => "<>",
                    FilterOperator::Lt => "<",
                    FilterOperator::Lte => "<=",
                    FilterOperator::Gt => ">",
                    FilterOperator::Gte => ">=",
                    FilterOperator::Like | FilterOperator::ILike => "LIKE",
                    FilterOperator::IsNull | FilterOperator::IsNotNull => unreachable!(),
                };
                where_parts.push(format!("{col_q} {sql_op} ?"));
                params.push(typed_value_to_mysql_param(val)?);
            }
        }
    }

    let use_keyset = spec.sorts.is_empty()
        && !key_info.primary_key_columns.is_empty()
        && spec
            .cursor_pk_values
            .as_ref()
            .is_some_and(|c| c.len() == key_info.primary_key_columns.len());

    if use_keyset && let Some(cursor_vals) = &spec.cursor_pk_values {
        let mut lhs_cols = Vec::with_capacity(cursor_vals.len());
        let mut placeholders = Vec::with_capacity(cursor_vals.len());
        for named in cursor_vals {
            validate_sql_identifier(&named.column_name, "cursor pk column")?;
            lhs_cols.push(quote_mysql_ident(&named.column_name));
            placeholders.push("?");
            params.push(typed_value_to_mysql_param(&named.value)?);
        }
        where_parts.push(format!(
            "({}) > ({})",
            lhs_cols.join(", "),
            placeholders.join(", ")
        ));
    }

    let mut order_parts: Vec<String> = Vec::new();
    let mut seen_sort_cols: HashSet<String> = HashSet::new();
    for sort in &spec.sorts {
        validate_sql_identifier(&sort.column_name, "sort column")?;
        let dir = if sort.ascending { "ASC" } else { "DESC" };
        order_parts.push(format!("{} {dir}", quote_mysql_ident(&sort.column_name)));
        seen_sort_cols.insert(sort.column_name.clone());
    }
    // Always append primary key columns as stable tie-breakers (blueprint §6.1).
    for pk in &key_info.primary_key_columns {
        if seen_sort_cols.insert(pk.clone()) {
            validate_sql_identifier(pk, "pk sort column")?;
            order_parts.push(format!("{} ASC", quote_mysql_ident(pk)));
        }
    }

    let mut sql = format!(
        "SELECT * FROM {}.{}",
        quote_mysql_ident(&spec.target.database),
        quote_mysql_ident(&spec.target.object_name)
    );
    if !where_parts.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&where_parts.join(" AND "));
    }
    if !order_parts.is_empty() {
        sql.push_str(" ORDER BY ");
        sql.push_str(&order_parts.join(", "));
    }

    let fetch_limit = u64::from(page_size) + 1;
    if use_keyset {
        sql.push_str(&format!(" LIMIT {fetch_limit}"));
    } else {
        sql.push_str(&format!(" LIMIT {fetch_limit} OFFSET {}", spec.page_offset));
    }

    let mut result = conn
        .exec_iter(sql, Params::Positional(params))
        .await
        .map_err(|err| map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    let cols = columns_to_meta(result.columns_ref());
    let mut rows = Vec::with_capacity(page_size as usize + 1);
    if let Some(mut stream) = result
        .stream::<Row>()
        .await
        .map_err(|err| map_mysql_error(&err, ExecutionPhase::Stream, KnownEffect::None))?
    {
        while let Some(item) = stream.next().await {
            let raw = item
                .map_err(|err| map_mysql_error(&err, ExecutionPhase::Stream, KnownEffect::None))?;
            rows.push(decode_row_with_threshold(
                &raw,
                session_tz,
                preview_threshold,
            ));
        }
    }
    let _ = result.drop_result().await;

    let has_next = rows.len() > page_size as usize;
    if has_next {
        rows.truncate(page_size as usize);
    }

    let stability = if key_info.primary_key_columns.is_empty() {
        PaginationStability::UnstableNoPrimaryKey {
            notice: "当前表无主键，翻页期间如有并发写入可能导致行重复或遗漏。".to_owned(),
        }
    } else {
        PaginationStability::StablePrimaryKey {
            pk_columns: key_info.primary_key_columns.clone(),
        }
    };

    Ok(BrowsePageResult {
        columns: cols,
        rows,
        pk_columns: key_info.primary_key_columns.clone(),
        stability,
        has_next,
        has_prev: spec.page_offset > 0 || use_keyset,
        page_offset: spec.page_offset,
        session_tz: session_tz.to_owned(),
    })
}

pub(crate) async fn execute_statements_multi(
    conn: &mut Conn,
    session_tz: &str,
    statements: &[SqlStatementSpan],
    row_cap: Option<u64>,
    preview_threshold: usize,
    tx_state: &mut TransactionState,
    protocol_dirty: &mut bool,
) -> Result<MultiResultExecutionReport, EngineError> {
    let started = Instant::now();
    let mut result_sets: Vec<ResultSetSummary> = Vec::new();
    let mut next_rs_idx: u32 = 0;
    let mut failed_stmt: Option<u32> = None;
    let mut failed_line: Option<u32> = None;
    let mut failed_col: Option<u32> = None;
    let mut terminal_err: Option<EngineError> = None;
    let mut disconnected_unknown = false;

    for (stmt_idx, stmt) in statements.iter().enumerate() {
        let mut query_result = match conn.query_iter(&stmt.text).await {
            Ok(qr) => qr,
            Err(err) => {
                let mapped = map_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::Unknown);
                if mapped.category == ErrorCategory::Network {
                    *protocol_dirty = true;
                    if !stmt.is_read_only_hint {
                        disconnected_unknown = true;
                    }
                }
                failed_stmt = Some(stmt_idx as u32);
                failed_line = Some(stmt.start.line);
                failed_col = Some(stmt.start.column);
                terminal_err = Some(mapped);
                break;
            }
        };

        let mut had_result_set = false;
        while !query_result.is_empty() {
            had_result_set = true;
            let cols = columns_to_meta(query_result.columns_ref());
            let affected = query_result.affected_rows();
            let mut rows = Vec::new();
            let mut truncated = false;

            match query_result.stream::<Row>().await {
                Ok(Some(mut row_stream)) => {
                    while let Some(item) = row_stream.next().await {
                        match item {
                            Ok(raw_row) => {
                                if let Some(cap) = row_cap
                                    && rows.len() as u64 >= cap
                                {
                                    truncated = true;
                                    break;
                                }
                                rows.push(decode_row_with_threshold(
                                    &raw_row,
                                    session_tz,
                                    preview_threshold,
                                ));
                            }
                            Err(err) => {
                                let mapped = map_mysql_error(
                                    &err,
                                    ExecutionPhase::Stream,
                                    KnownEffect::Partial,
                                );
                                if mapped.category == ErrorCategory::Network {
                                    *protocol_dirty = true;
                                    if !stmt.is_read_only_hint {
                                        disconnected_unknown = true;
                                    }
                                }
                                failed_stmt = Some(stmt_idx as u32);
                                failed_line = Some(stmt.start.line);
                                failed_col = Some(stmt.start.column);
                                terminal_err = Some(mapped);
                                break;
                            }
                        }
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    let mapped =
                        map_mysql_error(&err, ExecutionPhase::Stream, KnownEffect::Partial);
                    if mapped.category == ErrorCategory::Network {
                        *protocol_dirty = true;
                    }
                    failed_stmt = Some(stmt_idx as u32);
                    failed_line = Some(stmt.start.line);
                    failed_col = Some(stmt.start.column);
                    terminal_err = Some(mapped);
                }
            }

            if !cols.is_empty() || !rows.is_empty() || terminal_err.is_none() {
                result_sets.push(ResultSetSummary {
                    result_set_index: next_rs_idx,
                    statement_index: stmt_idx as u32,
                    statement_start_line: stmt.start.line,
                    statement_start_col: stmt.start.column,
                    columns: cols,
                    rows,
                    rows_affected: if affected > 0 { Some(affected) } else { None },
                    truncated,
                    warnings: Vec::new(),
                });
                next_rs_idx += 1;
            }

            if terminal_err.is_some() {
                break;
            }
        }

        if terminal_err.is_none() {
            if let Err(err) = query_result.drop_result().await {
                let mapped = map_mysql_error(&err, ExecutionPhase::Stream, KnownEffect::Partial);
                if mapped.category == ErrorCategory::Network {
                    *protocol_dirty = true;
                    if !stmt.is_read_only_hint {
                        disconnected_unknown = true;
                    }
                }
                failed_stmt = Some(stmt_idx as u32);
                failed_line = Some(stmt.start.line);
                failed_col = Some(stmt.start.column);
                terminal_err = Some(mapped);
                break;
            }
            if !had_result_set {
                result_sets.push(ResultSetSummary {
                    result_set_index: next_rs_idx,
                    statement_index: stmt_idx as u32,
                    statement_start_line: stmt.start.line,
                    statement_start_col: stmt.start.column,
                    columns: Vec::new(),
                    rows: Vec::new(),
                    rows_affected: Some(conn.affected_rows()),
                    truncated: false,
                    warnings: Vec::new(),
                });
                next_rs_idx += 1;
            }
            // Collect MySQL warnings only after protocol stream is completely drained.
            if conn.get_warnings() > 0
                && let Ok(warn_rows) = conn
                    .query::<(String, u32, String), _>("SHOW WARNINGS")
                    .await
                && let Some(last_rs) = result_sets.last_mut()
            {
                last_rs.warnings = warn_rows
                    .into_iter()
                    .map(|(level, code, message)| ServerWarning {
                        level,
                        code: Some(code),
                        message,
                    })
                    .collect();
            }
            update_mysql_tx_state_on_success(tx_state, stmt);
        } else {
            let _ = query_result.drop_result().await;
            break;
        }
    }

    let current_db = if *protocol_dirty {
        *tx_state = TransactionState::Unknown;
        None
    } else {
        query_mysql_current_database(conn).await
    };

    Ok(MultiResultExecutionReport {
        result_sets,
        failed_statement_index: failed_stmt,
        failed_line,
        failed_column: failed_col,
        error: terminal_err,
        transaction_state: *tx_state,
        current_database: current_db,
        current_search_path: None,
        duration_ms: started.elapsed().as_millis() as u64,
        disconnected_unknown,
        created_verification_id: None,
    })
}

pub(crate) async fn query_mysql_current_database(conn: &mut Conn) -> Option<String> {
    conn.query_first::<Option<String>, _>("SELECT DATABASE()")
        .await
        .ok()
        .flatten()
        .flatten()
}

pub(crate) fn update_mysql_tx_state_on_success(
    tx_state: &mut TransactionState,
    stmt: &SqlStatementSpan,
) {
    match stmt.leading_keyword.as_deref() {
        Some("BEGIN") => *tx_state = TransactionState::InTransaction,
        Some("START") => {
            if stmt.text.to_ascii_uppercase().contains("TRANSACTION") {
                *tx_state = TransactionState::InTransaction;
            }
        }
        Some("COMMIT") => *tx_state = TransactionState::AutoCommit,
        Some("ROLLBACK") => {
            let upper = stmt.text.to_ascii_uppercase();
            if !upper.contains("TO SAVEPOINT") && !upper.contains("TO ") {
                *tx_state = TransactionState::AutoCommit;
            }
        }
        // MySQL DDL statements cause an implicit commit (blueprint §5.2).
        Some("CREATE" | "ALTER" | "DROP" | "TRUNCATE" | "RENAME")
            if *tx_state == TransactionState::InTransaction =>
        {
            *tx_state = TransactionState::AutoCommit;
        }
        _ => {}
    }
}
