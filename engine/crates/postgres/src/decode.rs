use std::error::Error;

use tableray_domain::{ColumnMeta, DEFAULT_PREVIEW_THRESHOLD_BYTES, TypedRow, TypedValue};
use tokio_postgres::types::{FromSql, Type};
use tokio_postgres::{Column, Row};

/// Universal zero-panic raw byte extractor accepting EVERY PostgreSQL OID
/// (including custom ENUM, COMPOSITE, DOMAIN, and extension types).
struct RawPgCell(Option<Vec<u8>>);

impl<'a> FromSql<'a> for RawPgCell {
    fn from_sql(_ty: &Type, raw: &'a [u8]) -> Result<Self, Box<dyn Error + Sync + Send>> {
        Ok(Self(Some(raw.to_vec())))
    }

    fn from_sql_null(_ty: &Type) -> Result<Self, Box<dyn Error + Sync + Send>> {
        Ok(Self(None))
    }

    fn accepts(_ty: &Type) -> bool {
        true
    }
}

/// Converts PostgreSQL column descriptors into positional `ColumnMeta`.
#[must_use]
pub fn columns_to_meta(columns: &[Column]) -> Vec<ColumnMeta> {
    columns
        .iter()
        .enumerate()
        .map(|(idx, col)| ColumnMeta {
            ordinal: idx as u32,
            name: col.name().to_owned(),
            dialect_type: format!("{} (oid:{})", col.type_().name(), col.type_().oid()),
            nullable: true,
        })
        .collect()
}

/// Losslessly decodes an Extended Query PostgreSQL `Row` using the default 4 KiB preview threshold.
#[must_use]
pub fn decode_row(row: &Row, session_tz: &str) -> TypedRow {
    decode_row_with_threshold(row, session_tz, DEFAULT_PREVIEW_THRESHOLD_BYTES)
}

/// Losslessly decodes an Extended Query PostgreSQL `Row` with an explicit preview threshold.
#[must_use]
pub fn decode_row_with_threshold(
    row: &Row,
    session_tz: &str,
    preview_threshold: usize,
) -> TypedRow {
    let cols = row.columns();
    let mut values = Vec::with_capacity(cols.len());

    for (idx, col) in cols.iter().enumerate() {
        let cell = match row.try_get::<_, RawPgCell>(idx) {
            Ok(RawPgCell(None)) => TypedValue::Null,
            Ok(RawPgCell(Some(raw))) => {
                decode_binary_cell(&raw, col.type_(), session_tz, preview_threshold)
            }
            Err(_) => TypedValue::Unknown {
                raw_bytes: Vec::new(),
                dialect_type: format!("{} (oid:{})", col.type_().name(), col.type_().oid()),
            },
        };
        values.push(cell);
    }

    TypedRow { values }
}

fn decode_binary_cell(
    raw: &[u8],
    ty: &Type,
    session_tz: &str,
    preview_threshold: usize,
) -> TypedValue {
    match *ty {
        Type::BOOL if raw.len() == 1 => {
            TypedValue::Text(if raw[0] != 0 { "true" } else { "false" }.to_owned())
        }
        Type::INT2 if raw.len() == 2 => {
            TypedValue::Int64(i64::from(i16::from_be_bytes([raw[0], raw[1]])))
        }
        Type::INT4 if raw.len() == 4 => TypedValue::Int64(i64::from(i32::from_be_bytes([
            raw[0], raw[1], raw[2], raw[3],
        ]))),
        Type::INT8 if raw.len() == 8 => TypedValue::Int64(i64::from_be_bytes([
            raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
        ])),
        Type::OID if raw.len() == 4 => TypedValue::UInt64(u64::from(u32::from_be_bytes([
            raw[0], raw[1], raw[2], raw[3],
        ]))),
        Type::FLOAT4 if raw.len() == 4 => {
            let v = f32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]);
            TypedValue::Text(v.to_string())
        }
        Type::FLOAT8 if raw.len() == 8 => {
            let v = f64::from_be_bytes([
                raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
            ]);
            TypedValue::Text(v.to_string())
        }
        Type::NUMERIC => match decode_pg_numeric(raw) {
            Some((raw_str, scale)) => TypedValue::Decimal {
                raw: raw_str,
                scale,
            },
            None => unknown_value(raw, ty),
        },
        Type::TEXT | Type::VARCHAR | Type::BPCHAR | Type::NAME | Type::JSON => {
            match std::str::from_utf8(raw) {
                Ok(text) => {
                    TypedValue::from_text_with_threshold(text.to_owned(), preview_threshold)
                }
                Err(_) => unknown_value(raw, ty),
            }
        }
        Type::JSONB => {
            // PostgreSQL binary JSONB starts with a 1-byte version tag (0x01) followed by UTF-8 JSON.
            if raw.first() == Some(&1) {
                match std::str::from_utf8(&raw[1..]) {
                    Ok(text) => {
                        TypedValue::from_text_with_threshold(text.to_owned(), preview_threshold)
                    }
                    Err(_) => unknown_value(raw, ty),
                }
            } else {
                unknown_value(raw, ty)
            }
        }
        Type::BYTEA => TypedValue::Blob {
            bytes: raw.to_vec(),
            total_len: raw.len() as u64,
        },
        Type::UUID if raw.len() == 16 => TypedValue::Text(format_uuid(raw)),
        Type::TIMESTAMP if raw.len() == 8 => {
            let micros = i64::from_be_bytes([
                raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
            ]);
            TypedValue::Temporal {
                raw: format_pg_timestamp_micros(micros),
                precision: 6,
                tz_context: "none".to_owned(),
            }
        }
        Type::TIMESTAMPTZ if raw.len() == 8 => {
            let micros = i64::from_be_bytes([
                raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
            ]);
            TypedValue::Temporal {
                raw: format_pg_timestamp_micros(micros),
                precision: 6,
                tz_context: session_tz.to_owned(),
            }
        }
        _ => unknown_value(raw, ty),
    }
}

fn unknown_value(raw: &[u8], ty: &Type) -> TypedValue {
    TypedValue::Unknown {
        raw_bytes: raw.to_vec(),
        dialect_type: format!("{} (oid:{})", ty.name(), ty.oid()),
    }
}

fn format_uuid(b: &[u8]) -> String {
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0],
        b[1],
        b[2],
        b[3],
        b[4],
        b[5],
        b[6],
        b[7],
        b[8],
        b[9],
        b[10],
        b[11],
        b[12],
        b[13],
        b[14],
        b[15]
    )
}

/// Decodes PostgreSQL binary `NUMERIC` wire format into an exact decimal string preserving
/// `dscale` trailing fractional zeroes without touching floating-point math.
pub(crate) fn decode_pg_numeric(raw: &[u8]) -> Option<(String, u8)> {
    if raw.len() < 8 {
        return None;
    }
    let ndigits = usize::from(u16::from_be_bytes([raw[0], raw[1]]));
    let weight = i16::from_be_bytes([raw[2], raw[3]]);
    let sign = u16::from_be_bytes([raw[4], raw[5]]);
    let dscale = u16::from_be_bytes([raw[6], raw[7]]);

    if raw.len() != 8 + ndigits * 2 {
        return None;
    }

    match sign {
        0xC000 => return Some(("NaN".to_owned(), 0)),
        0xD000 => return Some(("Infinity".to_owned(), 0)),
        0xF000 => return Some(("-Infinity".to_owned(), 0)),
        0x0000 | 0x4000 => {}
        _ => return None,
    }

    let mut digits = Vec::with_capacity(ndigits);
    for i in 0..ndigits {
        let offset = 8 + i * 2;
        digits.push(u16::from_be_bytes([raw[offset], raw[offset + 1]]));
    }

    let mut out = String::new();
    if sign == 0x4000 {
        out.push('-');
    }

    // Integer part: base-10000 groups from index 0..=weight
    if weight < 0 || digits.is_empty() {
        out.push('0');
    } else {
        let int_groups = usize::try_from(weight).ok()? + 1;
        let mut started = false;
        for g in 0..int_groups {
            let val = digits.get(g).copied().unwrap_or(0);
            if !started {
                out.push_str(&val.to_string());
                started = true;
            } else {
                out.push_str(&format!("{val:04}"));
            }
        }
    }

    // Fractional part: exactly `dscale` decimal digits
    let dscale_usize = usize::from(dscale);
    if dscale_usize > 0 {
        out.push('.');
        let mut frac = String::new();
        let mut group_index: i32 = -1;
        while frac.len() < dscale_usize {
            let dig_idx = i32::from(weight) - group_index;
            let val = if dig_idx >= 0 {
                digits.get(dig_idx as usize).copied().unwrap_or(0)
            } else {
                0
            };
            frac.push_str(&format!("{val:04}"));
            group_index -= 1;
        }
        frac.truncate(dscale_usize);
        out.push_str(&frac);
    }

    let scale_u8 = u8::try_from(dscale).unwrap_or(u8::MAX);
    Some((out, scale_u8))
}

/// Converts PostgreSQL binary timestamp (microseconds since 2000-01-01 00:00:00) into exact ISO text.
pub(crate) fn format_pg_timestamp_micros(micros_since_2000: i64) -> String {
    if micros_since_2000 == i64::MAX {
        return "infinity".to_owned();
    }
    if micros_since_2000 == i64::MIN {
        return "-infinity".to_owned();
    }

    // PostgreSQL epoch is 2000-01-01, which is 10957 days after Unix epoch 1970-01-01.
    const PG_EPOCH_DAYS_FROM_UNIX: i64 = 10_957;
    const MICROS_PER_DAY: i64 = 86_400 * 1_000_000;

    let days_since_2000 = micros_since_2000.div_euclid(MICROS_PER_DAY);
    let rem_micros = micros_since_2000.rem_euclid(MICROS_PER_DAY);

    let unix_days = days_since_2000 + PG_EPOCH_DAYS_FROM_UNIX;
    let (year, month, day) = civil_from_days(unix_days);

    let total_secs = rem_micros / 1_000_000;
    let micros = rem_micros % 1_000_000;
    let hour = total_secs / 3600;
    let minute = (total_secs % 3600) / 60;
    let second = total_secs % 60;

    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}.{micros:06}")
}

/// Howard Hinnant's exact civil-from-days algorithm (days since 1970-01-01).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_pg_binary_numeric_preserving_scale_and_sign() {
        // 12345678901234567890.000100:
        // Base-10000 groups: [1234, 5678, 9012, 3456, 7890 | 0001, 0000], weight = 4, dscale = 6
        let mut raw = Vec::new();
        raw.extend_from_slice(&6u16.to_be_bytes()); // ndigits
        raw.extend_from_slice(&4i16.to_be_bytes()); // weight
        raw.extend_from_slice(&0x0000u16.to_be_bytes()); // positive
        raw.extend_from_slice(&6u16.to_be_bytes()); // dscale
        for d in [1234u16, 5678, 9012, 3456, 7890, 1] {
            raw.extend_from_slice(&d.to_be_bytes());
        }
        assert_eq!(
            decode_pg_numeric(&raw),
            Some(("12345678901234567890.000100".to_owned(), 6))
        );

        // 0.000000: ndigits = 0, weight = 0, sign = 0, dscale = 6
        let mut zero = Vec::new();
        zero.extend_from_slice(&0u16.to_be_bytes());
        zero.extend_from_slice(&0i16.to_be_bytes());
        zero.extend_from_slice(&0x0000u16.to_be_bytes());
        zero.extend_from_slice(&6u16.to_be_bytes());
        assert_eq!(decode_pg_numeric(&zero), Some(("0.000000".to_owned(), 6)));
    }

    #[test]
    fn formats_pg_epoch_and_microseconds() {
        assert_eq!(format_pg_timestamp_micros(0), "2000-01-01 00:00:00.000000");
        assert_eq!(
            format_pg_timestamp_micros(1_234_567),
            "2000-01-01 00:00:01.234567"
        );
    }
}
