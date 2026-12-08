//! RimWorld 版本號解析與支援度比對（對齊 `backend/utils/versioning.py`）。

use regex::Regex;
use std::collections::BTreeSet;
use std::sync::LazyLock;

static VERSION_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d+)(?:\.(\d+))?").expect("valid version regex"));

/// 提取主版本號（例如 `"1.5.4069 rev95"` -> `"1.5"`，`"1"` -> `"1"`）。
pub fn extract_major_game_version(version: &str) -> String {
    let text = version.trim();
    if text.is_empty() {
        return String::new();
    }
    let Some(caps) = VERSION_RE.captures(text) else {
        return String::new();
    };
    let major = caps.get(1).map(|m| m.as_str()).unwrap_or("");
    match caps.get(2) {
        Some(minor) => format!("{major}.{}", minor.as_str()),
        None => major.to_string(),
    }
}

/// 判斷候選版本與目前遊戲主版本是否相符。
pub fn matches_major_game_version(current_version: &str, candidate_version: &str) -> bool {
    let current_major = extract_major_game_version(current_version);
    let candidate_major = extract_major_game_version(candidate_version);
    !current_major.is_empty() && !candidate_major.is_empty() && current_major == candidate_major
}

fn version_tuple(version: &str) -> (i32, i32) {
    let major = extract_major_game_version(version);
    if major.is_empty() {
        return (-1, -1);
    }
    let mut parts = major.split('.');
    let head = parts
        .next()
        .and_then(|p| p.parse::<i32>().ok())
        .unwrap_or(-1);
    let tail = parts
        .next()
        .and_then(|p| p.parse::<i32>().ok())
        .unwrap_or(0);
    (head, tail)
}

/// 版本優先級排序鍵：`(tier, max_major, max_minor, unique_count)`。
pub fn version_preference_key(
    current_version: &str,
    candidate_versions: &[String],
) -> (i32, i32, i32, usize) {
    let unique_values: BTreeSet<(i32, i32)> = candidate_versions
        .iter()
        .map(|v| extract_major_game_version(v.trim()))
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
        .map(|v| v.trim())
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
}
