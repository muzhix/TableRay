use mysql_async::prelude::*;
use mysql_async::{Conn, Params, Row, Value};
use tableray_domain::{
    EngineError, ErrorCategory, ExecutionPhase, ImportConflictStrategy, KnownEffect,
    NamedTypedValue, ObjectIdentity, RowIdentity, TypedValue, validate_sql_identifier,
};

use crate::decode::decode_row_with_threshold;
use crate::session::{map_mysql_error, quote_mysql_ident, typed_value_to_mysql_param};

pub(crate) async fn begin_apply_tx(conn: &mut Conn) -> Result<(), EngineError> {
    conn.query_drop("SET SESSION innodb_lock_wait_timeout = 10")
        .await
        .map_err(|err| map_apply_mysql_error(&err, ExecutionPhase::Prepare, KnownEffect::None))?;
    conn.query_drop("START TRANSACTION")
        .await
        .map_err(|err| map_apply_mysql_error(&err, ExecutionPhase::Prepare, KnownEffect::None))
}

pub(crate) async fn read_row_by_pk(
    conn: &mut Conn,
    session_tz: &str,
    target: &ObjectIdentity,
    row_identity: &RowIdentity,
    columns_to_read: &[String],
    for_update: bool,
) -> Result<Option<Vec<NamedTypedValue>>, EngineError> {
    if row_identity.pk_values.is_empty() {
        return Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "无法锁定或回读缺少主键的行。",
            "仅支持具备完整主键的单表图形编辑。",
        ));
    }
    validate_sql_identifier(&target.database, "database")?;
    validate_sql_identifier(&target.object_name, "table")?;

    let select_cols: Vec<String> = if columns_to_read.is_empty() {
        row_identity
            .pk_values
            .iter()
            .map(|pk| pk.column_name.clone())
            .collect()
    } else {
        columns_to_read.to_vec()
    };

    let mut quoted_cols = Vec::with_capacity(select_cols.len());
    for col in &select_cols {
        validate_sql_identifier(col, "column")?;
        quoted_cols.push(quote_mysql_ident(col));
    }

    let (where_sql, params) = build_pk_where_mysql(row_identity)?;
    let lock_suffix = if for_update { " FOR UPDATE" } else { "" };
    let sql = format!(
        "SELECT {} FROM {}.{} WHERE {} LIMIT 1{}",
        quoted_cols.join(", "),
        quote_mysql_ident(&target.database),
        quote_mysql_ident(&target.object_name),
        where_sql,
        lock_suffix
    );

    let phase = if for_update {
        ExecutionPhase::Execute
    } else {
        ExecutionPhase::Readback
    };
    let row_opt: Option<Row> = conn
        .exec_first(sql, Params::Positional(params))
        .await
        .map_err(|err| map_apply_mysql_error(&err, phase, KnownEffect::None))?;

    let Some(raw_row) = row_opt else {
        return Ok(None);
    };

    let decoded = decode_row_with_threshold(&raw_row, session_tz, usize::MAX);
    let cells = select_cols
        .into_iter()
        .zip(decoded.values)
        .map(|(column_name, value)| NamedTypedValue { column_name, value })
        .collect();
    Ok(Some(cells))
}

pub(crate) async fn execute_row_update(
    conn: &mut Conn,
    target: &ObjectIdentity,
    row_identity: &RowIdentity,
    changed_cells: &[NamedTypedValue],
) -> Result<u64, EngineError> {
    if changed_cells.is_empty() {
        return Ok(0);
    }
    validate_sql_identifier(&target.database, "database")?;
    validate_sql_identifier(&target.object_name, "table")?;

    let mut set_parts = Vec::with_capacity(changed_cells.len());
    let mut params = Vec::with_capacity(changed_cells.len() + row_identity.pk_values.len());
    for cell in changed_cells {
        validate_sql_identifier(&cell.column_name, "column")?;
        set_parts.push(format!("{} = ?", quote_mysql_ident(&cell.column_name)));
        params.push(typed_value_to_mysql_write_param(&cell.value)?);
    }

    let (where_sql, pk_params) = build_pk_where_mysql(row_identity)?;
    params.extend(pk_params);

    let sql = format!(
        "UPDATE {}.{} SET {} WHERE {}",
        quote_mysql_ident(&target.database),
        quote_mysql_ident(&target.object_name),
        set_parts.join(", "),
        where_sql
    );

    conn.exec_drop(sql, Params::Positional(params))
        .await
        .map_err(|err| map_apply_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    Ok(conn.affected_rows())
}

pub(crate) async fn execute_row_delete(
    conn: &mut Conn,
    target: &ObjectIdentity,
    row_identity: &RowIdentity,
) -> Result<u64, EngineError> {
    validate_sql_identifier(&target.database, "database")?;
    validate_sql_identifier(&target.object_name, "table")?;
    let (where_sql, pk_params) = build_pk_where_mysql(row_identity)?;

    let sql = format!(
        "DELETE FROM {}.{} WHERE {}",
        quote_mysql_ident(&target.database),
        quote_mysql_ident(&target.object_name),
        where_sql
    );

    conn.exec_drop(sql, Params::Positional(pk_params))
        .await
        .map_err(|err| map_apply_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    Ok(conn.affected_rows())
}

pub(crate) async fn execute_row_insert(
    conn: &mut Conn,
    target: &ObjectIdentity,
    cells: &[NamedTypedValue],
) -> Result<u64, EngineError> {
    validate_sql_identifier(&target.database, "database")?;
    validate_sql_identifier(&target.object_name, "table")?;

    let mut cols = Vec::new();
    let mut placeholders = Vec::new();
    let mut params = Vec::new();

    for cell in cells {
        if matches!(cell.value, TypedValue::DbDefault) {
            continue;
        }
        validate_sql_identifier(&cell.column_name, "column")?;
        cols.push(quote_mysql_ident(&cell.column_name));
        placeholders.push("?");
        params.push(typed_value_to_mysql_write_param(&cell.value)?);
    }

    let sql = if cols.is_empty() {
        format!(
            "INSERT INTO {}.{} () VALUES ()",
            quote_mysql_ident(&target.database),
            quote_mysql_ident(&target.object_name)
        )
    } else {
        format!(
            "INSERT INTO {}.{} ({}) VALUES ({})",
            quote_mysql_ident(&target.database),
            quote_mysql_ident(&target.object_name),
            cols.join(", "),
            placeholders.join(", ")
        )
    };

    conn.exec_drop(sql, Params::Positional(params))
        .await
        .map_err(|err| map_apply_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    Ok(conn.affected_rows())
}

pub(crate) async fn commit_apply_tx(conn: &mut Conn) -> Result<(), EngineError> {
    conn.query_drop("COMMIT").await.map_err(|err| match &err {
        mysql_async::Error::Server(_) => {
            map_apply_mysql_error(&err, ExecutionPhase::Commit, KnownEffect::None)
        }
        _ => EngineError::new(
            ErrorCategory::UnknownCommit,
            ExecutionPhase::Commit,
            KnownEffect::Unknown,
            false,
            format!("发送 COMMIT 后连接断开，提交结果待核实：{err}"),
            "请勿重复提交，立即使用「一键只读核验」检查目标表当前状态。",
        ),
    })
}

pub(crate) async fn rollback_apply_tx(conn: &mut Conn) -> Result<(), EngineError> {
    conn.query_drop("ROLLBACK")
        .await
        .map_err(|err| map_apply_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None))
}

fn build_pk_where_mysql(row_identity: &RowIdentity) -> Result<(String, Vec<Value>), EngineError> {
    let mut clauses = Vec::with_capacity(row_identity.pk_values.len());
    let mut params = Vec::with_capacity(row_identity.pk_values.len());
    for pk in &row_identity.pk_values {
        validate_sql_identifier(&pk.column_name, "primary key column")?;
        clauses.push(format!("{} = ?", quote_mysql_ident(&pk.column_name)));
        params.push(typed_value_to_mysql_param(&pk.value)?);
    }
    Ok((clauses.join(" AND "), params))
}

fn typed_value_to_mysql_write_param(val: &TypedValue) -> Result<Value, EngineError> {
    match val {
        TypedValue::Null => Ok(Value::NULL),
        TypedValue::EmptyString => Ok(Value::Bytes(Vec::new())),
        TypedValue::Int64(v) => Ok(Value::Int(*v)),
        TypedValue::UInt64(v) => Ok(Value::UInt(*v)),
        TypedValue::Decimal { raw, .. } => Ok(Value::Bytes(raw.as_bytes().to_vec())),
        TypedValue::Text(s) => Ok(Value::Bytes(s.as_bytes().to_vec())),
        TypedValue::Temporal { raw, .. } => Ok(Value::Bytes(raw.as_bytes().to_vec())),
        TypedValue::Blob { bytes, .. } => Ok(Value::Bytes(bytes.clone())),
        TypedValue::Unknown { raw_bytes, .. } => Ok(Value::Bytes(raw_bytes.clone())),
        TypedValue::Unloaded { .. } => Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "禁止将未加载（Unloaded）截断预览作为写入目标值提交。",
            "请先加载单元格完整原始值后再编辑提交。",
        )),
        TypedValue::DbDefault => Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "DbDefault 仅可用于新增行，不能用于已有行更新。",
            "请设置明确的字段值或 NULL。",
        )),
    }
}

fn map_apply_mysql_error(
    err: &mysql_async::Error,
    phase: ExecutionPhase,
    known_effect: KnownEffect,
) -> EngineError {
    if let mysql_async::Error::Server(srv) = err
        && matches!(srv.code, 1205 | 1213)
    {
        return EngineError::new(
            ErrorCategory::Conflict,
            phase,
            known_effect,
            false,
            format!(
                "目标记录正被其他会话锁定或发生死锁（MySQL {}），整批变更已回滚。",
                srv.code
            ),
            "本地暂存草稿已保留，请稍后刷新并重新提交。",
        )
        .with_server_meta(
            Some(u32::from(srv.code)),
            Some(srv.state.clone()),
            err.to_string(),
        );
    }
    map_mysql_error(err, phase, known_effect)
}

/// Parameterized multi-row `INSERT [IGNORE]` for CSV import (`M4-04`, zero `LOAD DATA LOCAL`).
/// Automatically chunks statements so placeholders stay well below MySQL's 65,535 limit.
pub(crate) async fn execute_batch_insert(
    conn: &mut Conn,
    target: &ObjectIdentity,
    column_names: &[String],
    rows: &[Vec<TypedValue>],
    conflict_strategy: ImportConflictStrategy,
) -> Result<u64, EngineError> {
    if rows.is_empty() || column_names.is_empty() {
        return Ok(0);
    }
    validate_sql_identifier(&target.database, "database")?;
    validate_sql_identifier(&target.object_name, "table")?;
    let mut quoted_cols = Vec::with_capacity(column_names.len());
    for col in column_names {
        validate_sql_identifier(col, "column")?;
        quoted_cols.push(quote_mysql_ident(col));
    }

    let insert_verb = match conflict_strategy {
        ImportConflictStrategy::InsertOnly => "INSERT INTO",
        ImportConflictStrategy::InsertIgnore => "INSERT IGNORE INTO",
    };
    let col_count = column_names.len();
    let max_rows_per_stmt = (60_000 / col_count.max(1)).clamp(1, 500);
    let mut total_affected = 0u64;

    for chunk in rows.chunks(max_rows_per_stmt) {
        let mut row_placeholders = Vec::with_capacity(chunk.len());
        let mut params = Vec::with_capacity(chunk.len() * col_count);

        for row in chunk {
            if row.len() != col_count {
                return Err(EngineError::new(
                    ErrorCategory::Protocol,
                    ExecutionPhase::Execute,
                    KnownEffect::None,
                    false,
                    "导入行字段数与映射列数不一致。",
                    "请重新执行 CSV 预检后再导入。",
                ));
            }
            let mut placeholders = Vec::with_capacity(col_count);
            for val in row {
                if matches!(val, TypedValue::DbDefault) {
                    placeholders.push("DEFAULT");
                } else {
                    placeholders.push("?");
                    params.push(typed_value_to_mysql_write_param(val)?);
                }
            }
            row_placeholders.push(format!("({})", placeholders.join(", ")));
        }

        let sql = format!(
            "{insert_verb} {}.{} ({}) VALUES {}",
            quote_mysql_ident(&target.database),
            quote_mysql_ident(&target.object_name),
            quoted_cols.join(", "),
            row_placeholders.join(", ")
        );
        conn.exec_drop(sql, Params::Positional(params))
            .await
            .map_err(|err| {
                map_apply_mysql_error(&err, ExecutionPhase::Execute, KnownEffect::None)
            })?;
        total_affected += conn.affected_rows();
    }

    Ok(total_affected)
}
