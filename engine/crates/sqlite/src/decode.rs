use rusqlite::types::{Value as SqlValue, ValueRef};
use tableray_domain::{
    ColumnMeta, EngineError, ErrorCategory, ExecutionPhase, KnownEffect, TypedRow, TypedValue,
};

/// Decodes a `rusqlite::types::ValueRef` into lossless `TypedValue` (`ME2-03`).
#[must_use]
pub(crate) fn decode_value_ref(val: ValueRef<'_>, preview_threshold: usize) -> TypedValue {
    match val {
        ValueRef::Null => TypedValue::Null,
        ValueRef::Integer(i) => TypedValue::Int64(i),
        ValueRef::Real(f) => {
            if !f.is_finite() {
                return TypedValue::Text(f.to_string());
            }
            let raw = format_exact_f64(f);
            let scale = raw
                .split_once('.')
                .map_or(0, |(_, frac)| u8::try_from(frac.len()).unwrap_or(u8::MAX));
            TypedValue::Decimal { raw, scale }
        }
        ValueRef::Text(bytes) => match std::str::from_utf8(bytes) {
            Ok(s) => TypedValue::from_text_with_threshold(s.to_owned(), preview_threshold),
            Err(_) => TypedValue::Unknown {
                raw_bytes: bytes.to_vec(),
                dialect_type: "TEXT(non-utf8)".to_owned(),
            },
        },
        ValueRef::Blob(bytes) => {
            let total_len = bytes.len() as u64;
            if bytes.len() > preview_threshold {
                TypedValue::Unloaded {
                    byte_len: total_len,
                    preview: Some(format!("BLOB ({total_len} bytes)")),
                }
            } else {
                TypedValue::Blob {
                    bytes: bytes.to_vec(),
                    total_len,
                }
            }
        }
    }
}

/// Decodes all columns of a `rusqlite::Row` into a `TypedRow`.
pub(crate) fn decode_row(
    row: &rusqlite::Row<'_>,
    col_count: usize,
    preview_threshold: usize,
) -> Result<TypedRow, EngineError> {
    let mut values = Vec::with_capacity(col_count);
    for idx in 0..col_count {
        let val_ref = row.get_ref(idx).map_err(|err| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Stream,
                KnownEffect::None,
                false,
                format!("SQLite 读取列 #{idx} 失败：{err}"),
                "请检查查询结果并重试。",
            )
        })?;
        values.push(decode_value_ref(val_ref, preview_threshold));
    }
    Ok(TypedRow { values })
}

/// Extracts `ColumnMeta` vector from a prepared `rusqlite::Statement`.
#[must_use]
pub(crate) fn columns_from_stmt(stmt: &rusqlite::Statement<'_>) -> Vec<ColumnMeta> {
    let count = stmt.column_count();
    (0..count)
        .map(|idx| ColumnMeta {
            ordinal: u32::try_from(idx).unwrap_or(u32::MAX),
            name: stmt.column_name(idx).unwrap_or("column").to_owned(),
            dialect_type: "ANY".to_owned(),
            nullable: true,
        })
        .collect()
}

/// Converts a strongly-typed `TypedValue` into a bound `rusqlite::types::Value`.
pub(crate) fn typed_value_to_sql(value: &TypedValue) -> Result<SqlValue, EngineError> {
    match value {
        TypedValue::Null => Ok(SqlValue::Null),
        TypedValue::EmptyString => Ok(SqlValue::Text(String::new())),
        TypedValue::Int64(v) => Ok(SqlValue::Integer(*v)),
        TypedValue::UInt64(v) => match i64::try_from(*v) {
            Ok(i) => Ok(SqlValue::Integer(i)),
            Err(_) => Ok(SqlValue::Text(v.to_string())),
        },
        TypedValue::Decimal { raw, .. } => {
            if let Ok(i) = raw.parse::<i64>() {
                Ok(SqlValue::Integer(i))
            } else if let Ok(f) = raw.parse::<f64>() {
                Ok(SqlValue::Real(f))
            } else {
                Ok(SqlValue::Text(raw.clone()))
            }
        }
        TypedValue::Text(s) => Ok(SqlValue::Text(s.clone())),
        TypedValue::Temporal { raw, .. } => Ok(SqlValue::Text(raw.clone())),
        TypedValue::Blob { bytes, .. } => Ok(SqlValue::Blob(bytes.clone())),
        TypedValue::DbDefault => Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "DbDefault 占位符不能直接绑定为 SQLite SQL 参数。",
            "请在插入语句中省略该列以使用数据库默认值。",
        )),
        TypedValue::Unloaded { .. } => Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            "未加载完整内容的大字段（Unloaded）不能直接作为绑定参数写入。",
            "请先加载完整单元格值或保持该列未修改。",
        )),
        TypedValue::Unknown { dialect_type, .. } => Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!("未知原始字节类型 `{dialect_type}` 不能直接参与参数化写入。"),
            "仅支持将该单元格设为 NULL 或使用 SQL 编辑器处理。",
        )),
    }
}

/// Formats finite `f64` preserving shortest exact round-trip representation.
fn format_exact_f64(value: f64) -> String {
    if value == 0.0 {
        return "0".to_owned();
    }
    value.to_string()
}

/// Maps `rusqlite::Error` to structured `EngineError`.
pub(crate) fn map_sqlite_error(
    err: rusqlite::Error,
    phase: ExecutionPhase,
    known_effect: KnownEffect,
) -> EngineError {
    if let rusqlite::Error::SqliteFailure(ffi_err, ref msg) = err {
        let code = u32::try_from(ffi_err.extended_code.get()).ok();
        let detail = msg.clone().unwrap_or_else(|| err.to_string());
        match ffi_err.code {
            rusqlite::ErrorCode::OperationInterrupted => {
                return EngineError::new(
                    ErrorCategory::Cancelled,
                    phase,
                    known_effect,
                    true,
                    "SQLite 查询已由用户取消（sqlite3_interrupt）。",
                    "可重新执行查询或调整过滤条件。",
                )
                .with_server_meta(code, None, detail);
            }
            rusqlite::ErrorCode::ConstraintViolation => {
                return EngineError::new(
                    ErrorCategory::Constraint,
                    phase,
                    known_effect,
                    false,
                    format!("SQLite 约束校验失败：{detail}"),
                    "请检查主键、唯一键、非空或外键约束后重试。",
                )
                .with_server_meta(code, None, detail);
            }
            rusqlite::ErrorCode::ReadOnly => {
                return EngineError::new(
                    ErrorCategory::Permission,
                    phase,
                    known_effect,
                    false,
                    format!("SQLite 数据库处于只读模式：{detail}"),
                    "请检查文件权限、连接只读开关或只读护栏设置。",
                )
                .with_server_meta(code, None, detail);
            }
            rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked => {
                return EngineError::new(
                    ErrorCategory::Conflict,
                    phase,
                    known_effect,
                    true,
                    format!("SQLite 数据库文件当前被其他写事务锁定：{detail}"),
                    "请等待并发写入释放锁或适当增大忙等待超时（busy_timeout_ms）后重试。",
                )
                .with_server_meta(code, None, detail);
            }
            rusqlite::ErrorCode::CannotOpen | rusqlite::ErrorCode::NotADatabase => {
                return EngineError::new(
                    ErrorCategory::Network,
                    phase,
                    known_effect,
                    false,
                    format!("无法打开 SQLite 数据库文件：{detail}"),
                    "请确认文件路径存在、为有效的 SQLite 3 文件且当前账户具备访问权限。",
                )
                .with_server_meta(code, None, detail);
            }
            _ => {
                return EngineError::new(
                    ErrorCategory::Syntax,
                    phase,
                    known_effect,
                    false,
                    format!("SQLite 执行失败：{detail}"),
                    "请检查 SQL 语法、表结构或文件状态后重试。",
                )
                .with_server_meta(code, None, detail);
            }
        }
    }

    EngineError::new(
        ErrorCategory::Internal,
        phase,
        known_effect,
        false,
        format!("SQLite 操作失败：{err}"),
        "请检查 SQLite 文件状态并重试。",
    )
    .with_server_meta(None, None, err.to_string())
}
