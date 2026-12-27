use tableray_domain::TypedValue;

/// Engine-side exact `TypedValue` comparison used by ADR-0001 whole-row verification
/// and ADR-0002 readback probing.
///
/// Rules:
/// - `Null` vs `EmptyString` are strictly unequal.
/// - `Int64` and `UInt64` compare losslessly by exact integer value.
/// - `Decimal` compares by exact decimal string normalization (zero floating-point math).
/// - `Text`, `Temporal`, `Blob`, `Unknown` compare verbatim.
/// - `Unloaded` should be skipped before reaching comparison; if passed, only matches `Unloaded` of identical length.
#[must_use]
pub fn typed_values_match_for_conflict(lhs: &TypedValue, rhs: &TypedValue) -> bool {
    match (lhs, rhs) {
        (TypedValue::Null, TypedValue::Null) => true,
        (TypedValue::EmptyString, TypedValue::EmptyString) => true,
        (TypedValue::DbDefault, TypedValue::DbDefault) => true,
        (TypedValue::Int64(a), TypedValue::Int64(b)) => a == b,
        (TypedValue::UInt64(a), TypedValue::UInt64(b)) => a == b,
        (TypedValue::Int64(a), TypedValue::UInt64(b)) => {
            *a >= 0 && u64::try_from(*a).is_ok_and(|u| u == *b)
        }
        (TypedValue::UInt64(a), TypedValue::Int64(b)) => {
            *b >= 0 && u64::try_from(*b).is_ok_and(|u| u == *a)
        }
        (TypedValue::Decimal { raw: a, .. }, TypedValue::Decimal { raw: b, .. }) => {
            normalize_decimal_exact(a) == normalize_decimal_exact(b)
        }
        (TypedValue::Decimal { raw, .. }, TypedValue::Text(t))
        | (TypedValue::Text(t), TypedValue::Decimal { raw, .. }) => {
            normalize_decimal_exact(raw) == normalize_decimal_exact(t)
        }
        (TypedValue::Int64(i), TypedValue::Decimal { raw, .. })
        | (TypedValue::Decimal { raw, .. }, TypedValue::Int64(i)) => {
            normalize_decimal_exact(&i.to_string()) == normalize_decimal_exact(raw)
        }
        (TypedValue::UInt64(u), TypedValue::Decimal { raw, .. })
        | (TypedValue::Decimal { raw, .. }, TypedValue::UInt64(u)) => {
            normalize_decimal_exact(&u.to_string()) == normalize_decimal_exact(raw)
        }
        (TypedValue::Text(a), TypedValue::Text(b)) => a == b,
        (
            TypedValue::Temporal {
                raw: a,
                tz_context: tza,
                ..
            },
            TypedValue::Temporal {
                raw: b,
                tz_context: tzb,
                ..
            },
        ) => a == b && tza == tzb,
        (TypedValue::Temporal { raw, .. }, TypedValue::Text(t))
        | (TypedValue::Text(t), TypedValue::Temporal { raw, .. }) => raw == t,
        (TypedValue::Blob { bytes: a, .. }, TypedValue::Blob { bytes: b, .. }) => a == b,
        (
            TypedValue::Unknown {
                raw_bytes: a,
                dialect_type: da,
            },
            TypedValue::Unknown {
                raw_bytes: b,
                dialect_type: db,
            },
        ) => a == b && da == db,
        (
            TypedValue::Unloaded {
                byte_len: a,
                preview: pa,
            },
            TypedValue::Unloaded {
                byte_len: b,
                preview: pb,
            },
        ) => a == b && pa == pb,
        _ => false,
    }
}

/// Lossless canonical decimal string representation (no `f64` precision loss).
fn normalize_decimal_exact(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if matches!(
        trimmed.to_ascii_lowercase().as_str(),
        "nan" | "infinity" | "-infinity" | "+infinity"
    ) {
        return trimmed.to_ascii_lowercase();
    }

    let (neg, rest) = if let Some(r) = trimmed.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix('+') {
        (false, r)
    } else {
        (false, trimmed)
    };

    let (int_part, frac_part) = match rest.split_once('.') {
        Some((i, f)) => (i, f),
        None => (rest, ""),
    };

    if !int_part.bytes().all(|b| b.is_ascii_digit())
        || !frac_part.bytes().all(|b| b.is_ascii_digit())
    {
        return trimmed.to_owned();
    }

    let int_clean = int_part.trim_start_matches('0');
    let int_norm = if int_clean.is_empty() { "0" } else { int_clean };
    let frac_clean = frac_part.trim_end_matches('0');

    let is_zero = int_norm == "0" && frac_clean.is_empty();
    let sign = if neg && !is_zero { "-" } else { "" };

    if frac_clean.is_empty() {
        format!("{sign}{int_norm}")
    } else {
        format!("{sign}{int_norm}.{frac_clean}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_null_from_empty_string_and_compares_decimals_without_f64() {
        assert!(!typed_values_match_for_conflict(
            &TypedValue::Null,
            &TypedValue::EmptyString
        ));
        assert!(typed_values_match_for_conflict(
            &TypedValue::Decimal {
                raw: "12345678901234567890.000100".to_owned(),
                scale: 6
            },
            &TypedValue::Decimal {
                raw: "12345678901234567890.0001".to_owned(),
                scale: 4
            }
        ));
        assert!(!typed_values_match_for_conflict(
            &TypedValue::Decimal {
                raw: "12345678901234567890.000101".to_owned(),
                scale: 6
            },
            &TypedValue::Decimal {
                raw: "12345678901234567890.000100".to_owned(),
                scale: 6
            }
        ));
        assert!(typed_values_match_for_conflict(
            &TypedValue::Decimal {
                raw: "-0.00".to_owned(),
                scale: 2
            },
            &TypedValue::Decimal {
                raw: "0".to_owned(),
                scale: 0
            }
        ));
        assert!(typed_values_match_for_conflict(
            &TypedValue::Int64(42),
            &TypedValue::UInt64(42)
        ));
        assert!(!typed_values_match_for_conflict(
            &TypedValue::Int64(-1),
            &TypedValue::UInt64(u64::MAX)
        ));
    }
}
