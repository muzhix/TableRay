use mysql_async::consts::{ColumnFlags, ColumnType};
use mysql_async::{Column, Row, Value};
use tableray_domain::{ColumnMeta, DEFAULT_PREVIEW_THRESHOLD_BYTES, TypedRow, TypedValue};

/// Converts MySQL column descriptors into positional `ColumnMeta`.
#[must_use]
pub fn columns_to_meta(columns: &[Column]) -> Vec<ColumnMeta> {
    columns
        .iter()
        .enumerate()
        .map(|(idx, col)| ColumnMeta {
            ordinal: idx as u32,
            name: col.name_str().into_owned(),
            dialect_type: format!("{:?}", col.column_type()),
            nullable: !col.flags().contains(ColumnFlags::NOT_NULL_FLAG),
        })
        .collect()
}

/// Losslessly decodes a MySQL protocol row into `TypedRow` using the default 4 KiB preview threshold.
#[must_use]
pub fn decode_row(row: &Row, session_tz: &str) -> TypedRow {
    decode_row_with_threshold(row, session_tz, DEFAULT_PREVIEW_THRESHOLD_BYTES)
}

/// Losslessly decodes a MySQL protocol row into `TypedRow` with an explicit preview threshold.
#[must_use]
pub fn decode_row_with_threshold(
    row: &Row,
    session_tz: &str,
    preview_threshold: usize,
) -> TypedRow {
    let cols = row.columns_ref();
    let mut values = Vec::with_capacity(cols.len());

    for (idx, col) in cols.iter().enumerate() {
        let val = match row.as_ref(idx) {
            Some(v) => decode_cell(v, col, session_tz, preview_threshold),
            None => TypedValue::Null,
        };
        values.push(val);
    }

    TypedRow { values }
}

fn decode_cell(
    value: &Value,
    col: &Column,
    session_tz: &str,
    preview_threshold: usize,
) -> TypedValue {
    match value {
        Value::NULL => TypedValue::Null,
        Value::Int(i) => TypedValue::Int64(*i),
        Value::UInt(u) => TypedValue::UInt64(*u),
        Value::Float(f) => TypedValue::Text(f.to_string()),
        Value::Double(d) => TypedValue::Text(d.to_string()),
        Value::Date(year, month, day, hour, min, sec, micro) => {
            let raw = format_mysql_datetime(
                *year,
                *month,
                *day,
                *hour,
                *min,
                *sec,
                *micro,
                col.decimals(),
            );
            let tz_context = if matches!(
                col.column_type(),
                ColumnType::MYSQL_TYPE_TIMESTAMP | ColumnType::MYSQL_TYPE_TIMESTAMP2
            ) {
                session_tz.to_owned()
            } else {
                "none".to_owned()
            };
            TypedValue::Temporal {
                raw,
                precision: col.decimals(),
                tz_context,
            }
        }
        Value::Time(neg, days, hours, mins, secs, micro) => {
            let sign = if *neg { "-" } else { "" };
            let total_hours = u64::from(*days) * 24 + u64::from(*hours);
            let raw = if col.decimals() > 0 {
                format!(
                    "{sign}{total_hours:02}:{mins:02}:{secs:02}.{:0width$}",
                    *micro / 10_u32.pow(6_u32.saturating_sub(u32::from(col.decimals()))),
                    width = usize::from(col.decimals())
                )
            } else {
                format!("{sign}{total_hours:02}:{mins:02}:{secs:02}")
            };
            TypedValue::Temporal {
                raw,
                precision: col.decimals(),
                tz_context: "none".to_owned(),
            }
        }
        Value::Bytes(bytes) => decode_bytes_cell(bytes, col, session_tz, preview_threshold),
    }
}

fn decode_bytes_cell(
    bytes: &[u8],
    col: &Column,
    session_tz: &str,
    preview_threshold: usize,
) -> TypedValue {
    let col_type = col.column_type();
    let flags = col.flags();
    let is_unsigned = flags.contains(ColumnFlags::UNSIGNED_FLAG);

    match col_type {
        ColumnType::MYSQL_TYPE_TINY
        | ColumnType::MYSQL_TYPE_SHORT
        | ColumnType::MYSQL_TYPE_INT24
        | ColumnType::MYSQL_TYPE_LONG
        | ColumnType::MYSQL_TYPE_LONGLONG
        | ColumnType::MYSQL_TYPE_YEAR => {
            if let Ok(s) = std::str::from_utf8(bytes) {
                if is_unsigned {
                    if let Ok(u) = s.parse::<u64>() {
                        return TypedValue::UInt64(u);
                    }
                } else if let Ok(i) = s.parse::<i64>() {
                    return TypedValue::Int64(i);
                }
            }
            TypedValue::Unknown {
                raw_bytes: bytes.to_vec(),
                dialect_type: format!("{col_type:?}"),
            }
        }
        ColumnType::MYSQL_TYPE_DECIMAL | ColumnType::MYSQL_TYPE_NEWDECIMAL => {
            if let Ok(raw) = std::str::from_utf8(bytes) {
                TypedValue::Decimal {
                    raw: raw.to_owned(),
                    scale: col.decimals(),
                }
            } else {
                TypedValue::Unknown {
                    raw_bytes: bytes.to_vec(),
                    dialect_type: format!("{col_type:?}"),
                }
            }
        }
        ColumnType::MYSQL_TYPE_DATETIME
        | ColumnType::MYSQL_TYPE_DATETIME2
        | ColumnType::MYSQL_TYPE_DATE
        | ColumnType::MYSQL_TYPE_NEWDATE
        | ColumnType::MYSQL_TYPE_TIME
        | ColumnType::MYSQL_TYPE_TIME2 => {
            if let Ok(raw) = std::str::from_utf8(bytes) {
                TypedValue::Temporal {
                    raw: raw.to_owned(),
                    precision: col.decimals(),
                    tz_context: "none".to_owned(),
                }
            } else {
                TypedValue::Unknown {
                    raw_bytes: bytes.to_vec(),
                    dialect_type: format!("{col_type:?}"),
                }
            }
        }
        ColumnType::MYSQL_TYPE_TIMESTAMP | ColumnType::MYSQL_TYPE_TIMESTAMP2 => {
            if let Ok(raw) = std::str::from_utf8(bytes) {
                TypedValue::Temporal {
                    raw: raw.to_owned(),
                    precision: col.decimals(),
                    tz_context: session_tz.to_owned(),
                }
            } else {
                TypedValue::Unknown {
                    raw_bytes: bytes.to_vec(),
                    dialect_type: format!("{col_type:?}"),
                }
            }
        }
        ColumnType::MYSQL_TYPE_JSON => match std::str::from_utf8(bytes) {
            Ok(text) => TypedValue::from_text_with_threshold(text.to_owned(), preview_threshold),
            Err(_) => TypedValue::Unknown {
                raw_bytes: bytes.to_vec(),
                dialect_type: "JSON".to_owned(),
            },
        },
        _ => {
            // MySQL uses charset 63 (`binary`) for BLOB / BINARY / VARBINARY / GEOMETRY.
            if col.character_set() == 63 || col_type == ColumnType::MYSQL_TYPE_GEOMETRY {
                TypedValue::Blob {
                    bytes: bytes.to_vec(),
                    total_len: bytes.len() as u64,
                }
            } else {
                match std::str::from_utf8(bytes) {
                    Ok(text) => {
                        TypedValue::from_text_with_threshold(text.to_owned(), preview_threshold)
                    }
                    Err(_) => TypedValue::Unknown {
                        raw_bytes: bytes.to_vec(),
                        dialect_type: format!("{col_type:?}"),
                    },
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn format_mysql_datetime(
    year: u16,
    month: u8,
    day: u8,
    hour: u8,
    min: u8,
    sec: u8,
    micro: u32,
    decimals: u8,
) -> String {
    if decimals > 0 {
        let clamped = decimals.min(6);
        let scaled = micro / 10_u32.pow(u32::from(6 - clamped));
        format!(
            "{year:04}-{month:02}-{day:02} {hour:02}:{min:02}:{sec:02}.{scaled:0width$}",
            width = usize::from(clamped)
        )
    } else {
        format!("{year:04}-{month:02}-{day:02} {hour:02}:{min:02}:{sec:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_datetime_preserving_microsecond_scale() {
        assert_eq!(
            format_mysql_datetime(2026, 12, 26, 12, 34, 56, 654_321, 6),
            "2026-12-26 12:34:56.654321"
        );
        assert_eq!(
            format_mysql_datetime(2026, 12, 26, 12, 34, 56, 0, 6),
            "2026-12-26 12:34:56.000000"
        );
        assert_eq!(
            format_mysql_datetime(2026, 12, 26, 12, 34, 56, 0, 0),
            "2026-12-26 12:34:56"
        );
    }
}
