use serde::{Deserialize, Serialize};

/// Default byte threshold above which a cell payload is sent as `TypedValue::Unloaded`.
pub const DEFAULT_PREVIEW_THRESHOLD_BYTES: usize = 4 * 1024;

/// Lossless strongly-typed cell value exchanged between the core engine and UI/clients.
///
/// Never reconstruct write SQL from formatted display text; all concurrency checks
/// and writes operate directly on `TypedValue`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TypedValue {
    /// SQL `NULL`.
    Null,
    /// Explicit empty string `""`, distinct from `Null`.
    EmptyString,
    /// Large cell omitted from batch payload and loaded on demand via `RowIdentity`.
    Unloaded {
        byte_len: u64,
        preview: Option<String>,
    },
    /// Explicit database column default marker (used only for newly inserted rows).
    DbDefault,
    /// Lossless signed 64-bit integer.
    Int64(i64),
    /// Lossless unsigned 64-bit integer (e.g. MySQL `BIGINT UNSIGNED`).
    UInt64(u64),
    /// Exact decimal/numeric representation preserving trailing fractional zeroes.
    Decimal { raw: String, scale: u8 },
    /// Non-empty UTF-8 text.
    Text(String),
    /// Exact temporal literal preserving microsecond precision and timezone context.
    Temporal {
        raw: String,
        precision: u8,
        tz_context: String,
    },
    /// Exact binary sequence (may contain arbitrary non-UTF-8 bytes).
    Blob { bytes: Vec<u8>, total_len: u64 },
    /// Unknown dialect OID or invalid UTF-8 bytes preserved verbatim.
    Unknown {
        raw_bytes: Vec<u8>,
        dialect_type: String,
    },
}

impl TypedValue {
    /// Constructs a text value, normalizing `""` into `TypedValue::EmptyString`
    /// and payloads exceeding `preview_threshold` into `TypedValue::Unloaded`.
    #[must_use]
    pub fn from_text_with_threshold(text: String, preview_threshold: usize) -> Self {
        if text.is_empty() {
            return Self::EmptyString;
        }
        let byte_len = text.len();
        if byte_len > preview_threshold {
            let preview_slice: String = text.chars().take(128).collect();
            return Self::Unloaded {
                byte_len: byte_len as u64,
                preview: Some(preview_slice),
            };
        }
        Self::Text(text)
    }

    #[must_use]
    pub fn from_text(text: String) -> Self {
        Self::from_text_with_threshold(text, DEFAULT_PREVIEW_THRESHOLD_BYTES)
    }

    #[must_use]
    pub const fn is_unloaded(&self) -> bool {
        matches!(self, Self::Unloaded { .. })
    }

    /// Approximate in-memory payload size in bytes used for `1 MiB` batch budgeting.
    #[must_use]
    pub fn approx_byte_len(&self) -> usize {
        match self {
            Self::Null | Self::EmptyString | Self::DbDefault => 4,
            Self::Int64(_) | Self::UInt64(_) => 8,
            Self::Unloaded { preview, .. } => 16 + preview.as_ref().map_or(0, String::len),
            Self::Decimal { raw, .. } => 8 + raw.len(),
            Self::Text(s) => 8 + s.len(),
            Self::Temporal {
                raw, tz_context, ..
            } => 8 + raw.len() + tz_context.len(),
            Self::Blob { bytes, .. } => 16 + bytes.len(),
            Self::Unknown {
                raw_bytes,
                dialect_type,
            } => 16 + raw_bytes.len() + dialect_type.len(),
        }
    }
}

/// Column metadata keyed by positional index (naturally supports duplicate column names).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnMeta {
    pub ordinal: u32,
    pub name: String,
    pub dialect_type: String,
    pub nullable: bool,
}

/// Single result row storing positional `TypedValue` cells.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypedRow {
    pub values: Vec<TypedValue>,
}

impl TypedRow {
    #[must_use]
    pub fn approx_byte_len(&self) -> usize {
        self.values.iter().map(TypedValue::approx_byte_len).sum()
    }
}

/// Bounded result batch transferred across engine/FFI boundary (`<= 512 rows` or `<= 1 MiB`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypedBatch {
    pub batch_seq: u64,
    pub columns: Vec<ColumnMeta>,
    pub rows: Vec<TypedRow>,
    pub approx_bytes: u64,
    pub is_last: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_null_empty_string_unloaded_and_db_default() {
        let null_val = TypedValue::Null;
        let empty_val = TypedValue::from_text(String::new());
        let unloaded_val = TypedValue::Unloaded {
            byte_len: 8 * 1024 * 1024,
            preview: Some("{\"preview\":true}".to_owned()),
        };
        let default_val = TypedValue::DbDefault;

        assert_eq!(empty_val, TypedValue::EmptyString);
        assert_ne!(null_val, empty_val);
        assert_ne!(null_val, unloaded_val);
        assert_ne!(null_val, default_val);
        assert_ne!(empty_val, unloaded_val);
        assert!(unloaded_val.is_unloaded());
    }

    #[test]
    fn preserves_precision_and_raw_bytes() {
        let max_u64 = TypedValue::UInt64(u64::MAX);
        let min_i64 = TypedValue::Int64(i64::MIN);
        let dec_a = TypedValue::Decimal {
            raw: "12345678901234567890.000100".to_owned(),
            scale: 6,
        };
        let dec_b = TypedValue::Decimal {
            raw: "12345678901234567890.0001".to_owned(),
            scale: 4,
        };
        let unknown = TypedValue::Unknown {
            raw_bytes: vec![0xFF, 0x00, 0xFE, 0x80],
            dialect_type: "oid:99999".to_owned(),
        };

        assert_eq!(max_u64, TypedValue::UInt64(18_446_744_073_709_551_615));
        assert_eq!(min_i64, TypedValue::Int64(-9_223_372_036_854_775_808));
        assert_ne!(dec_a, dec_b);
        if let TypedValue::Unknown { raw_bytes, .. } = unknown {
            assert_eq!(raw_bytes, vec![0xFF, 0x00, 0xFE, 0x80]);
        } else {
            panic!("expected TypedValue::Unknown");
        }
    }

    #[test]
    fn large_text_becomes_unloaded_preserving_utf8_char_boundary() {
        let text = "中文JSON测试".repeat(1000);
        let val = TypedValue::from_text(text.clone());
        match val {
            TypedValue::Unloaded { byte_len, preview } => {
                assert_eq!(byte_len, text.len() as u64);
                let preview = preview.expect("preview should be present");
                assert_eq!(preview.chars().count(), 128);
            }
            other => panic!("expected Unloaded, got {other:?}"),
        }
    }
}
