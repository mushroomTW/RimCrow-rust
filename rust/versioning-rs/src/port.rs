//! `backend/utils/versioning.py` 的 Rust 移植。
//!
//! 只改 `src/port.rs`；改簽名後執行 `rust-anything refresh`，再以 `rust-anything diff` 對照錄製結果。

#![forbid(unsafe_code)]

use serde_json::{Value, json};
use std::collections::BTreeSet;

/// Python `str.isspace`：比 Rust 的 White_Space 多出 U+001C..U+001F。
fn py_isspace(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

fn py_strip(s: &str) -> &str {
    s.trim_matches(py_isspace)
}

/// Python 3.11（Unicode 14）每組十進位數字（Nd）的 0；每組為 10 個連續字元。
const DECIMAL_ZEROS: [u32; 66] = [
    0x30, 0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66,
    0xde6, 0xe50, 0xed0, 0xf20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946, 0x19d0, 0x1a80, 0x1a90,
    0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0, 0xff10,
    0x104a0, 0x10d30, 0x11066, 0x110f0, 0x11136, 0x111d0, 0x112f0, 0x11450, 0x114d0, 0x11650,
    0x116c0, 0x11730, 0x118e0, 0x11950, 0x11c50, 0x11d50, 0x11da0, 0x16a60, 0x16ac0, 0x16b50,
    0x1d7ce, 0x1d7d8, 0x1d7e2, 0x1d7ec, 0x1d7f6, 0x1e140, 0x1e2f0, 0x1e950, 0x1fbf0,
];

fn decimal_value(c: char) -> Option<u32> {
    let n = c as u32;
    let i = DECIMAL_ZEROS.partition_point(|z| *z <= n).checked_sub(1)?;
    let value = n - DECIMAL_ZEROS[i];
    (value < 10).then_some(value)
}

/// Python `re` 的 `\d`（Unicode Nd）。
fn is_py_digit(c: char) -> bool {
    decimal_value(c).is_some()
}

/// 移植自 `extract_major_game_version`（`backend/utils/versioning.py:5`）：
/// 等同 `re.search(r"(\d+)(?:\.(\d+))?", text)` 取出的 `major[.minor]`（保留原字元）。
pub fn extract_major_game_version(version: String) -> Result<String, String> {
    let text = py_strip(&version);
    let Some(start) = text.find(is_py_digit) else {
        return Ok(String::new());
    };
    let rest = &text[start..];
    let major_end = rest.find(|c| !is_py_digit(c)).unwrap_or(rest.len());
    let after = &rest[major_end..];
    let minor_len = after
        .strip_prefix('.')
        .map_or(0, |m| m.find(|c| !is_py_digit(c)).unwrap_or(m.len()));
    let end = if minor_len > 0 {
        major_end + 1 + minor_len
    } else {
        major_end
    };
    Ok(rest[..end].to_string())
}

/// 移植自 `matches_major_game_version`（`backend/utils/versioning.py:23`）。
pub fn matches_major_game_version(
    current_version: String,
    candidate_version: String,
) -> Result<bool, String> {
    let current = extract_major_game_version(current_version)?;
    let candidate = extract_major_game_version(candidate_version)?;
    Ok(!current.is_empty() && current == candidate)
}

/// Python 任意精度的非負整數：以（去除前導零的位數, ASCII 數字字串）比較大小。
type BigNat = (usize, String);

fn int_value(digits: &str) -> BigNat {
    let ascii: String = digits
        .chars()
        .filter_map(decimal_value)
        .map(|d| char::from(b'0' + d as u8))
        .collect();
    let trimmed = ascii.trim_start_matches('0').to_string();
    (trimmed.len(), trimmed)
}

fn int_json((_, digits): &BigNat) -> Value {
    match digits.parse::<i64>() {
        Ok(n) => json!(n),
        Err(_) if digits.is_empty() => json!(0),
        Err(_) => json!({"$int": digits}),
    }
}

/// `_version_tuple`；`None` 代表原版的 `(-1, -1)`。主版本號只含 `\d`，`isdigit()` 必為真。
fn version_tuple(version: &str) -> Option<(BigNat, BigNat)> {
    let major = extract_major_game_version(version.to_string()).ok()?;
    let mut parts = major.split('.');
    let head = int_value(parts.next().filter(|p| !p.is_empty())?);
    Some((head, parts.next().map_or((0, String::new()), int_value)))
}

/// 移植自 `version_preference_key`（`backend/utils/versioning.py:39`）。
pub fn version_preference_key(
    current_version: String,
    candidate_versions: Option<Vec<String>>,
) -> Result<Value, String> {
    let unique: BTreeSet<_> = candidate_versions
        .unwrap_or_default()
        .iter()
        .filter_map(|v| version_tuple(py_strip(v)))
        .collect();
    let Some(max) = unique.last() else {
        return Ok(json!({"$tuple": [1, -1, -1, 0]}));
    };
    let current = version_tuple(&current_version);
    let tier = match &current {
        Some(c) if unique.contains(c) => 3,
        Some(c) if max > c => 2,
        _ => 0,
    };
    Ok(json!({"$tuple": [tier, int_json(&max.0), int_json(&max.1), unique.len()]}))
}

/// 移植自 `score_version_support`（`backend/utils/versioning.py:62`）。
pub fn score_version_support(
    current_version: String,
    candidate_versions: Option<Vec<String>>,
) -> Result<i64, String> {
    let values: Vec<String> = candidate_versions
        .unwrap_or_default()
        .iter()
        .map(|v| py_strip(v).to_string())
        .filter(|v| !v.is_empty())
        .collect();
    if values.is_empty() {
        return Ok(1);
    }
    for value in values {
        if matches_major_game_version(current_version.clone(), value)? {
            return Ok(2);
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_major_like_python_regex() {
        let ex = |s: &str| extract_major_game_version(s.into()).unwrap();
        assert_eq!(ex("1.5.4069 rev95"), "1.5");
        assert_eq!(ex("v1."), "1");
        assert_eq!(ex(".5"), "5");
        assert_eq!(ex("\u{661}.\u{665}x"), "\u{661}.\u{665}");
        assert_eq!(ex("\u{b2}"), "");
    }

    #[test]
    fn preference_key_orders_big_numbers() {
        let key = |c: &str, v: &[&str]| {
            version_preference_key(c.into(), Some(v.iter().map(|s| s.to_string()).collect()))
                .unwrap()
        };
        assert_eq!(key("1.5", &["1.4", "1.5"]), json!({"$tuple": [3, 1, 5, 2]}));
        assert_eq!(
            key("1.5", &["1.10", "1.9"]),
            json!({"$tuple": [2, 1, 10, 2]})
        );
        assert_eq!(key("", &["2.0"]), json!({"$tuple": [0, 2, 0, 1]}));
        assert_eq!(key("1", &["", "x"]), json!({"$tuple": [1, -1, -1, 0]}));
        assert_eq!(
            key("1.5", &["99999999999999999999.1"]),
            json!({"$tuple": [2, {"$int": "99999999999999999999"}, 1, 1]})
        );
        assert_eq!(
            score_version_support("1.5".into(), Some(vec!["x".into()])).unwrap(),
            0
        );
    }
}
