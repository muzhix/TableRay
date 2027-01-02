use serde_json::Value as JsonValue;
use tableray_domain::{
    ColumnMeta, EngineError, ErrorCategory, ExecutionPhase, KnownEffect, TypedRow, TypedValue,
};

/// Parses the 2 header lines of ClickHouse `FORMAT JSONCompactEachRowWithNamesAndTypes`:
/// line 1 = JSON array of column names, line 2 = JSON array of ClickHouse type strings.
pub(crate) fn parse_names_and_types(
    names_line: &str,
    types_line: &str,
) -> Result<Vec<ColumnMeta>, EngineError> {
    let names: Vec<String> = serde_json::from_str(names_line).map_err(|e| {
        EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Stream,
            KnownEffect::None,
            false,
            format!("解析 ClickHouse 列名行失败：{e}"),
            "请确认服务端支持 FORMAT JSONCompactEachRowWithNamesAndTypes。",
        )
    })?;
    let types: Vec<String> = serde_json::from_str(types_line).map_err(|e| {
        EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Stream,
            KnownEffect::None,
            false,
            format!("解析 ClickHouse 列类型行失败：{e}"),
            "请确认服务端支持 FORMAT JSONCompactEachRowWithNamesAndTypes。",
        )
    })?;

    Ok(names
        .into_iter()
        .enumerate()
        .map(|(idx, name)| {
            let dialect_type = types
                .get(idx)
                .cloned()
                .unwrap_or_else(|| "String".to_owned());
            let nullable = dialect_type.starts_with("Nullable(");
            ColumnMeta {
                ordinal: u32::try_from(idx).unwrap_or(u32::MAX),
                name,
                dialect_type,
                nullable,
            }
        })
        .collect())
}

/// Decodes a single JSON array row from `JSONCompactEachRowWithNamesAndTypes` into a lossless `TypedRow`.
pub(crate) fn decode_json_compact_row(
    line: &str,
    columns: &[ColumnMeta],
    preview_threshold: usize,
) -> Result<TypedRow, EngineError> {
    let arr: Vec<JsonValue> = serde_json::from_str(line).map_err(|e| {
        EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Stream,
            KnownEffect::None,
            false,
            format!("解析 ClickHouse 数据行 JSON 失败：{e}"),
            "请检查返回结果格式。",
        )
    })?;
    let mut values = Vec::with_capacity(columns.len().max(arr.len()));
    for (idx, cell) in arr.into_iter().enumerate() {
        let ch_type = columns
            .get(idx)
            .map(|c| c.dialect_type.as_str())
            .unwrap_or("String");
        values.push(decode_cell(cell, ch_type, preview_threshold));
    }
    Ok(TypedRow { values })
}

fn unwrap_nullable_lowcard(ty: &str) -> &str {
    let mut cur = ty.trim();
    loop {
        if let Some(inner) = cur
            .strip_prefix("Nullable(")
            .and_then(|s| s.strip_suffix(')'))
        {
            cur = inner.trim();
        } else if let Some(inner) = cur
            .strip_prefix("LowCardinality(")
            .and_then(|s| s.strip_suffix(')'))
        {
            cur = inner.trim();
        } else {
            return cur;
        }
    }
}

fn decode_cell(cell: JsonValue, ch_type: &str, preview_threshold: usize) -> TypedValue {
    let base_type = unwrap_nullable_lowcard(ch_type);
    match cell {
        JsonValue::Null => TypedValue::Null,
        JsonValue::Bool(b) => TypedValue::Text(if b { "true" } else { "false" }.to_owned()),
        JsonValue::Number(num) => {
            if base_type.starts_with("UInt")
                && let Some(u) = num.as_u64()
            {
                return TypedValue::UInt64(u);
            }
            if base_type.starts_with("Int")
                && let Some(i) = num.as_i64()
            {
                return TypedValue::Int64(i);
            }
            if base_type.starts_with("Decimal") || base_type.starts_with("Float") {
                let raw = num.to_string();
                let scale = raw
                    .split_once('.')
                    .map_or(0, |(_, f)| u8::try_from(f.len()).unwrap_or(u8::MAX));
                return TypedValue::Decimal { raw, scale };
            }
            if let Some(i) = num.as_i64() {
                TypedValue::Int64(i)
            } else if let Some(u) = num.as_u64() {
                TypedValue::UInt64(u)
            } else {
                let raw = num.to_string();
                let scale = raw
                    .split_once('.')
                    .map_or(0, |(_, f)| u8::try_from(f.len()).unwrap_or(u8::MAX));
                TypedValue::Decimal { raw, scale }
            }
        }
        JsonValue::String(s) => {
            // ClickHouse encodes 64-bit / 128-bit / 256-bit integers & Decimals as JSON strings to prevent JS float loss.
            if base_type == "UInt64"
                && let Ok(u) = s.parse::<u64>()
            {
                return TypedValue::UInt64(u);
            }
            if base_type == "Int64"
                && let Ok(i) = s.parse::<i64>()
            {
                return TypedValue::Int64(i);
            }
            if base_type.starts_with("Int128")
                || base_type.starts_with("Int256")
                || base_type.starts_with("UInt128")
                || base_type.starts_with("UInt256")
                || base_type.starts_with("Decimal")
            {
                let scale = s
                    .split_once('.')
                    .map_or(0, |(_, f)| u8::try_from(f.len()).unwrap_or(u8::MAX));
                return TypedValue::Decimal { raw: s, scale };
            }
            if base_type.starts_with("DateTime") || base_type.starts_with("Date") {
                let precision = s
                    .split_once('.')
                    .map_or(0, |(_, f)| u8::try_from(f.len().min(9)).unwrap_or(0));
                return TypedValue::Temporal {
                    raw: s,
                    precision,
                    tz_context: "UTC".to_owned(),
                };
            }
            TypedValue::from_text_with_threshold(s, preview_threshold)
        }
        // Complex OLAP nested types: Array / Tuple / Map / JSON object preserved as canonical JSON text.
        other => TypedValue::from_text_with_threshold(other.to_string(), preview_threshold),
    }
}

/// Percent-encodes a single URL query parameter value.
#[must_use]
pub(crate) fn url_encode_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => {
                use std::fmt::Write as _;
                let _ = write!(&mut out, "%{byte:02X}");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_clickhouse_large_ints_decimals_temporals_and_arrays_losslessly() {
        let cols = parse_names_and_types(
            r#"["id","big_i128","amount","ts","tags","opt"]"#,
            r#"["UInt64","Int128","Decimal(18, 4)","DateTime64(3)","Array(String)","Nullable(String)"]"#,
        )
        .expect("parse header");
        assert_eq!(cols.len(), 6);
        assert!(cols[5].nullable);

        let row = decode_json_compact_row(
            r#"["18446744073709551615","170141183460469231731687303715884105727","99.1200","2027-01-02 10:20:30.456",["olap","fast"],null]"#,
            &cols,
            4096,
        )
        .expect("decode row");
        assert_eq!(row.values[0], TypedValue::UInt64(u64::MAX));
        assert_eq!(
            row.values[1],
            TypedValue::Decimal {
                raw: "170141183460469231731687303715884105727".to_owned(),
                scale: 0
            }
        );
        assert_eq!(
            row.values[2],
            TypedValue::Decimal {
                raw: "99.1200".to_owned(),
                scale: 4
            }
        );
        assert_eq!(
            row.values[3],
            TypedValue::Temporal {
                raw: "2027-01-02 10:20:30.456".to_owned(),
                precision: 3,
                tz_context: "UTC".to_owned()
            }
        );
        assert_eq!(
            row.values[4],
            TypedValue::Text(r#"["olap","fast"]"#.to_owned())
        );
        assert_eq!(row.values[5], TypedValue::Null);
    }
}
