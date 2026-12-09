//! RimWorld 版本號解析與支援度比對（對齊 `backend/utils/versioning.py`）。

use crate::py_text::{decimal_value, py_strip};
use std::collections::BTreeSet;

fn is_py_digit(c: char) -> bool {
    decimal_value(c).is_some()
}

/// 提取主版本號（例如 `"1.5.4069 rev95"` -> `"1.5"`，`"1"` -> `"1"`）。
/// 等同原版 `re.search(r"(\d+)(?:\.(\d+))?", text)`；`\d` 依 Python 3.11 的 Unicode 14 數字表判斷，
/// 不用 Rust `regex` 的 `\d`（其 Unicode 版本較新，會多認新增的數字）。
pub fn extract_major_game_version(version: &str) -> String {
    let text = py_strip(version);
    let Some(start) = text.find(is_py_digit) else {
        return String::new();
    };
    let rest = &text[start..];
    let major_end = rest.find(|c| !is_py_digit(c)).unwrap_or(rest.len());
    let minor_len = rest[major_end..]
        .strip_prefix('.')
        .map_or(0, |m| m.find(|c| !is_py_digit(c)).unwrap_or(m.len()));
    let end = if minor_len > 0 {
        major_end + 1 + minor_len
    } else {
        major_end
    };
    rest[..end].to_string()
}

/// 判斷候選版本與目前遊戲主版本是否相符。
pub fn matches_major_game_version(current_version: &str, candidate_version: &str) -> bool {
    let current_major = extract_major_game_version(current_version);
    let candidate_major = extract_major_game_version(candidate_version);
    !current_major.is_empty() && !candidate_major.is_empty() && current_major == candidate_major
}

/// Python `int()` 換算一串 Unicode 十進位數字；超過 `i32` 時取 `i32::MAX`
/// （原版為任意精度整數，實際版本號不會到這個量級）。
fn py_int(digits: &str) -> Option<i32> {
    digits.chars().try_fold(0i32, |acc, c| {
        let digit = decimal_value(c)?;
        Some(acc.saturating_mul(10).saturating_add(digit as i32))
    })
}

fn version_tuple(version: &str) -> (i32, i32) {
    let major = extract_major_game_version(version);
    if major.is_empty() {
        return (-1, -1);
    }
    let mut parts = major.split('.');
    let head = parts.next().and_then(py_int).unwrap_or(-1);
    let tail = parts.next().and_then(py_int).unwrap_or(0);
    (head, tail)
}

/// 版本優先級排序鍵：`(tier, max_major, max_minor, unique_count)`。
pub fn version_preference_key(
    current_version: &str,
    candidate_versions: &[String],
) -> (i32, i32, i32, usize) {
    let unique_values: BTreeSet<(i32, i32)> = candidate_versions
        .iter()
        .map(|v| extract_major_game_version(py_strip(v)))
        .filter(|v| !v.is_empty())
        .map(|v| version_tuple(&v))
        .collect();

    if unique_values.is_empty() {
        return (1, -1, -1, 0);
    }

    let current_tuple = version_tuple(current_version);
    let supports_current = unique_values.contains(&current_tuple);
    let max_tuple = unique_values
        .iter()
        .next_back()
        .copied()
        .unwrap_or((-1, -1));
    let supports_higher = current_tuple != (-1, -1) && max_tuple > current_tuple;
    let tier = if supports_current {
        3
    } else if supports_higher {
        2
    } else {
        0
    };
    (tier, max_tuple.0, max_tuple.1, unique_values.len())
}

/// 版本支持打分：`2` = 主版本相符、`1` = 未提供版本資訊、`0` = 明確不符。
pub fn score_version_support(current_version: &str, candidate_versions: &[String]) -> i32 {
    let values: Vec<&str> = candidate_versions
        .iter()
        .map(|v| py_strip(v))
        .filter(|v| !v.is_empty())
        .collect();
    if values.is_empty() {
        return 1;
    }
    if values
        .iter()
        .any(|v| matches_major_game_version(current_version, v))
    {
        2
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_and_match_versions() {
        assert_eq!(extract_major_game_version("1.5.4069 rev95"), "1.5");
        assert_eq!(extract_major_game_version("1.6"), "1.6");
        assert_eq!(extract_major_game_version("1"), "1");
        assert!(matches_major_game_version("1.5.4104", "1.5"));
        assert!(!matches_major_game_version("1.5.4104", "1.4"));
    }

    #[test]
    fn preference_and_score() {
        assert_eq!(
            version_preference_key("1.5", &["1.4".into(), "1.5".into()]),
            (3, 1, 5, 2)
        );
        assert_eq!(score_version_support("1.5", &[]), 1);
        assert_eq!(score_version_support("1.5", &["1.5".into()]), 2);
        assert_eq!(score_version_support("1.5", &["1.4".into()]), 0);
    }

    /// 期望值取自原版 Python 的錄製結果 `rust/versioning-rs/cases.jsonl`：
    /// 全形等非 ASCII 數字同樣換算成整數。
    #[test]
    fn unicode_digits_match_python() {
        assert_eq!(
            version_preference_key("1.5", &["\u{ff11}.\u{ff15}".into()]),
            (3, 1, 5, 1)
        );
        assert_eq!(
            version_preference_key("\u{ff11}.\u{ff15}", &["1.10".into(), "1.9".into()]),
            (2, 1, 10, 2)
        );
        // Kawi 數字（Unicode 15 新增）在 Python 3.11 不是數字，原版回傳空字串。
        assert_eq!(extract_major_game_version("v\u{11f51}.\u{11f55}"), "");
        assert_eq!(extract_major_game_version("1.5.4069 rev95"), "1.5");
        assert_eq!(extract_major_game_version(".5"), "5");
    }
}
