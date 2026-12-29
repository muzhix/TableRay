use std::error::Error;

use tableray_domain::{
    EngineError, ErrorCategory, ExecutionPhase, ImportConflictStrategy, KnownEffect,
    NamedTypedValue, ObjectIdentity, RowIdentity, TypedValue, validate_sql_identifier,
};
use tokio_postgres::Client;
use tokio_postgres::types::private::BytesMut;
use tokio_postgres::types::{Format, IsNull, ToSql, Type};

use crate::decode::decode_row_with_threshold;
use crate::session::{map_pg_error, quote_pg_ident};

/// PostgreSQL Extended Query parameter utilizing PostgreSQL wire `Format::Text` for
/// lossless server-side input parsing across every scalar/composite/array/numeric/uuid/jsonb/temporal
/// type, and `Format::Binary` for `BYTEA` / raw byte buffers.
#[derive(Debug)]
enum PgApplyParam {
    TextFormat(String),
    BinaryBytes(Vec<u8>),
}

impl ToSql for PgApplyParam {
    fn to_sql(
        &self,
        _ty: &Type,
        out: &mut BytesMut,
    ) -> Result<IsNull, Box<dyn Error + Sync + Send>> {
        match self {
            Self::TextFormat(s) => out.extend_from_slice(s.as_bytes()),
            Self::BinaryBytes(b) => out.extend_from_slice(b),
        }
        Ok(IsNull::No)
    }

    fn accepts(_ty: &Type) -> bool {
        true
    }

    fn encode_format(&self, _ty: &Type) -> Format {
        match self {
            Self::TextFormat(_) => Format::Text,
            Self::BinaryBytes(_) => Format::Binary,
        }
    }

    tokio_postgres::types::to_sql_checked!();
}

pub(crate) async fn begin_apply_tx(client: &Client) -> Result<(), EngineError> {
    client
        .batch_execute("BEGIN; SET LOCAL lock_timeout = '10s'")
        .await
        .map_err(|err| map_apply_pg_error(&err, ExecutionPhase::Prepare, KnownEffect::None))
}

pub(crate) async fn read_row_by_pk(
    client: &Client,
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
    let schema = target.schema.as_deref().unwrap_or("public");
    validate_sql_identifier(schema, "schema")?;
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
        quoted_cols.push(quote_pg_ident(col));
    }

    let (where_sql, owned_params) = build_pk_where_pg(row_identity, 1)?;
    let lock_suffix = if for_update { " FOR UPDATE" } else { "" };
    let sql = format!(
        "SELECT {} FROM {}.{} WHERE {} LIMIT 1{}",
        quoted_cols.join(", "),
        quote_pg_ident(schema),
        quote_pg_ident(&target.object_name),
        where_sql,
        lock_suffix
    );

    let phase = if for_update {
        ExecutionPhase::Execute
    } else {
        ExecutionPhase::Readback
    };
    let param_refs: Vec<&(dyn ToSql + Sync)> = owned_params
        .iter()
        .map(|p| p as &(dyn ToSql + Sync))
        .collect();

    let stmt = client
        .prepare(&sql)
        .await
        .map_err(|err| map_apply_pg_error(&err, phase, KnownEffect::None))?;
    let row_opt = client
        .query_opt(&stmt, &param_refs)
        .await
        .map_err(|err| map_apply_pg_error(&err, phase, KnownEffect::None))?;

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
    client: &Client,
    target: &ObjectIdentity,
    row_identity: &RowIdentity,
    changed_cells: &[NamedTypedValue],
) -> Result<u64, EngineError> {
    if changed_cells.is_empty() {
        return Ok(0);
    }
    let schema = target.schema.as_deref().unwrap_or("public");
    validate_sql_identifier(schema, "schema")?;
    validate_sql_identifier(&target.object_name, "table")?;

    let mut set_parts = Vec::with_capacity(changed_cells.len());
    let mut owned_params: Vec<PgApplyParam> = Vec::new();
    let mut next_idx = 1_usize;

    for cell in changed_cells {
        validate_sql_identifier(&cell.column_name, "column")?;
        let col_q = quote_pg_ident(&cell.column_name);
        if matches!(cell.value, TypedValue::Null) {
            set_parts.push(format!("{col_q} = NULL"));
        } else {
            set_parts.push(format!("{col_q} = ${next_idx}"));
            owned_params.push(typed_value_to_pg_apply_param(&cell.value)?);
            next_idx += 1;
        }
    }

    let (where_sql, pk_params) = build_pk_where_pg(row_identity, next_idx)?;
    owned_params.extend(pk_params);

    let sql = format!(
        "UPDATE {}.{} SET {} WHERE {}",
        quote_pg_ident(schema),
        quote_pg_ident(&target.object_name),
        set_parts.join(", "),
        where_sql
    );

    let param_refs: Vec<&(dyn ToSql + Sync)> = owned_params
        .iter()
        .map(|p| p as &(dyn ToSql + Sync))
        .collect();
    let stmt = client
        .prepare(&sql)
        .await
        .map_err(|err| map_apply_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;
    client
        .execute(&stmt, &param_refs)
        .await
        .map_err(|err| map_apply_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))
}

pub(crate) async fn execute_row_delete(
    client: &Client,
    target: &ObjectIdentity,
    row_identity: &RowIdentity,
) -> Result<u64, EngineError> {
    let schema = target.schema.as_deref().unwrap_or("public");
    validate_sql_identifier(schema, "schema")?;
    validate_sql_identifier(&target.object_name, "table")?;

    let (where_sql, owned_params) = build_pk_where_pg(row_identity, 1)?;
    let sql = format!(
        "DELETE FROM {}.{} WHERE {}",
        quote_pg_ident(schema),
        quote_pg_ident(&target.object_name),
        where_sql
    );
    let param_refs: Vec<&(dyn ToSql + Sync)> = owned_params
        .iter()
        .map(|p| p as &(dyn ToSql + Sync))
        .collect();

    let stmt = client
        .prepare(&sql)
        .await
        .map_err(|err| map_apply_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;
    client
        .execute(&stmt, &param_refs)
        .await
        .map_err(|err| map_apply_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))
}

pub(crate) async fn execute_row_insert(
    client: &Client,
    target: &ObjectIdentity,
    cells: &[NamedTypedValue],
) -> Result<u64, EngineError> {
    let schema = target.schema.as_deref().unwrap_or("public");
    validate_sql_identifier(schema, "schema")?;
    validate_sql_identifier(&target.object_name, "table")?;

    let mut cols = Vec::new();
    let mut exprs = Vec::new();
    let mut owned_params = Vec::new();
    let mut next_idx = 1_usize;

    for cell in cells {
        if matches!(cell.value, TypedValue::DbDefault) {
            continue;
        }
        validate_sql_identifier(&cell.column_name, "column")?;
        cols.push(quote_pg_ident(&cell.column_name));
        if matches!(cell.value, TypedValue::Null) {
            exprs.push("NULL".to_owned());
        } else {
            exprs.push(format!("${next_idx}"));
            owned_params.push(typed_value_to_pg_apply_param(&cell.value)?);
            next_idx += 1;
        }
    }

    let sql = if cols.is_empty() {
        format!(
            "INSERT INTO {}.{} DEFAULT VALUES",
            quote_pg_ident(schema),
            quote_pg_ident(&target.object_name)
        )
    } else {
        format!(
            "INSERT INTO {}.{} ({}) VALUES ({})",
            quote_pg_ident(schema),
            quote_pg_ident(&target.object_name),
            cols.join(", "),
            exprs.join(", ")
        )
    };

    let param_refs: Vec<&(dyn ToSql + Sync)> = owned_params
        .iter()
        .map(|p| p as &(dyn ToSql + Sync))
        .collect();
    let stmt = client
        .prepare(&sql)
        .await
        .map_err(|err| map_apply_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;
    client
        .execute(&stmt, &param_refs)
        .await
        .map_err(|err| map_apply_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))
}

pub(crate) async fn commit_apply_tx(client: &Client) -> Result<(), EngineError> {
    client.batch_execute("COMMIT").await.map_err(|err| {
        if err.as_db_error().is_some() {
            map_apply_pg_error(&err, ExecutionPhase::Commit, KnownEffect::None)
        } else {
            EngineError::new(
                ErrorCategory::UnknownCommit,
                ExecutionPhase::Commit,
                KnownEffect::Unknown,
                false,
                format!("发送 COMMIT 后连接断开，提交结果待核实：{err}"),
                "请勿重复提交，立即使用「一键只读核验」检查目标表当前状态。",
            )
        }
    })
}

pub(crate) async fn rollback_apply_tx(client: &Client) -> Result<(), EngineError> {
    client
        .batch_execute("ROLLBACK")
        .await
        .map_err(|err| map_apply_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))
}

fn build_pk_where_pg(
    row_identity: &RowIdentity,
    start_idx: usize,
) -> Result<(String, Vec<PgApplyParam>), EngineError> {
    let mut clauses = Vec::with_capacity(row_identity.pk_values.len());
    let mut params = Vec::with_capacity(row_identity.pk_values.len());
    for (offset, pk) in row_identity.pk_values.iter().enumerate() {
        validate_sql_identifier(&pk.column_name, "primary key column")?;
        let idx = start_idx + offset;
        clauses.push(format!("{} = ${idx}", quote_pg_ident(&pk.column_name)));
        params.push(typed_value_to_pg_apply_param(&pk.value)?);
    }
    Ok((clauses.join(" AND "), params))
}

fn typed_value_to_pg_apply_param(val: &TypedValue) -> Result<PgApplyParam, EngineError> {
    match val {
        TypedValue::EmptyString => Ok(PgApplyParam::TextFormat(String::new())),
        TypedValue::Int64(v) => Ok(PgApplyParam::TextFormat(v.to_string())),
        TypedValue::UInt64(v) => Ok(PgApplyParam::TextFormat(v.to_string())),
        TypedValue::Decimal { raw, .. } => Ok(PgApplyParam::TextFormat(raw.clone())),
        TypedValue::Text(s) => Ok(PgApplyParam::TextFormat(s.clone())),
        TypedValue::Temporal { raw, .. } => Ok(PgApplyParam::TextFormat(raw.clone())),
        TypedValue::Blob { bytes, .. } => Ok(PgApplyParam::BinaryBytes(bytes.clone())),
        TypedValue::Unknown { raw_bytes, .. } => Ok(PgApplyParam::BinaryBytes(raw_bytes.clone())),
        TypedValue::Null => Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "Unexpected NULL in non-null PostgreSQL parameter slot.",
            "Internal error: NULL values should be emitted inline.",
        )),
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

fn map_apply_pg_error(
    err: &tokio_postgres::Error,
    phase: ExecutionPhase,
    known_effect: KnownEffect,
) -> EngineError {
    if let Some(db_err) = err.as_db_error() {
        let code = db_err.code().code();
        if matches!(code, "55P03" | "40P01") {
            return EngineError::new(
                ErrorCategory::Conflict,
                phase,
                known_effect,
                false,
                format!(
                    "目标记录正被其他会话锁定或发生死锁（PostgreSQL {code}），整批变更已回滚。"
                ),
                "本地暂存草稿已保留，请稍后刷新并重新提交。",
            )
            .with_server_meta(None, Some(code.to_owned()), err.to_string());
        }
    }
    map_pg_error(err, phase, known_effect)
}

/// Parameterized multi-row `INSERT ... [ON CONFLICT DO NOTHING]` for CSV import (`M4-04`).
/// Never uses server-side `COPY ... FROM`; chunks statements under PostgreSQL's 65,535 param cap.
pub(crate) async fn execute_batch_insert(
    client: &Client,
    target: &ObjectIdentity,
    column_names: &[String],
    rows: &[Vec<TypedValue>],
    conflict_strategy: ImportConflictStrategy,
) -> Result<u64, EngineError> {
    if rows.is_empty() || column_names.is_empty() {
        return Ok(0);
    }
    let schema = target.schema.as_deref().unwrap_or("public");
    validate_sql_identifier(schema, "schema")?;
    validate_sql_identifier(&target.object_name, "table")?;
    let mut quoted_cols = Vec::with_capacity(column_names.len());
    for col in column_names {
        validate_sql_identifier(col, "column")?;
        quoted_cols.push(quote_pg_ident(col));
    }

    let conflict_suffix = match conflict_strategy {
        ImportConflictStrategy::InsertOnly => "",
        ImportConflictStrategy::InsertIgnore => " ON CONFLICT DO NOTHING",
    };
    let col_count = column_names.len();
    let max_rows_per_stmt = (60_000 / col_count.max(1)).clamp(1, 500);
    let mut total_affected = 0u64;

    for chunk in rows.chunks(max_rows_per_stmt) {
        let mut row_placeholders = Vec::with_capacity(chunk.len());
        let mut owned_params: Vec<PgApplyParam> = Vec::with_capacity(chunk.len() * col_count);
        let mut param_idx = 1usize;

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
                match val {
                    TypedValue::Null => placeholders.push("NULL".to_owned()),
                    TypedValue::DbDefault => placeholders.push("DEFAULT".to_owned()),
                    other => {
                        placeholders.push(format!("${param_idx}"));
                        owned_params.push(typed_value_to_pg_apply_param(other)?);
                        param_idx += 1;
                    }
                }
            }
            row_placeholders.push(format!("({})", placeholders.join(", ")));
        }

        let sql = format!(
            "INSERT INTO {}.{} ({}) VALUES {}{conflict_suffix}",
            quote_pg_ident(schema),
            quote_pg_ident(&target.object_name),
            quoted_cols.join(", "),
            row_placeholders.join(", ")
        );
        let param_refs: Vec<&(dyn ToSql + Sync)> = owned_params
            .iter()
            .map(|p| p as &(dyn ToSql + Sync))
            .collect();
        let stmt = client
            .prepare(&sql)
            .await
            .map_err(|err| map_apply_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;
        let affected = client
            .execute(&stmt, &param_refs)
            .await
            .map_err(|err| map_apply_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;
        total_affected += affected;
    }

    Ok(total_affected)
}
