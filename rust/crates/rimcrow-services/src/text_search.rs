//! 基於 `ignore::WalkBuilder` 與 `regex` 的高速全文搜尋。

use crate::ServiceError;
use ignore::WalkBuilder;
use regex::RegexBuilder;
use rimcrow_core::text_decode::decode_text_bytes;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// 搜尋查詢參數。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextSearchQuery {
    pub pattern: String,
    pub case_sensitive: bool,
    pub use_regex: bool,
    pub extensions: Vec<String>,
    pub max_results: usize,
}

impl Default for TextSearchQuery {
    fn default() -> Self {
        Self {
            pattern: String::new(),
            case_sensitive: false,
            use_regex: false,
            extensions: vec!["xml".into(), "cs".into(), "txt".into(), "json".into()],
            max_results: 500,
        }
    }
}

/// 單筆搜尋命中結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextSearchHit {
    pub file_path: PathBuf,
    pub line_number: usize,
    pub line_text: String,
}

/// 在指定根目錄下執行高速全文搜尋。
pub fn search_in_directory(
    root: &Path,
    query: &TextSearchQuery,
) -> Result<Vec<TextSearchHit>, ServiceError> {
    if query.pattern.trim().is_empty() || !root.is_dir() {
        return Ok(Vec::new());
    }
    let pat = if query.use_regex {
        query.pattern.clone()
    } else {
        regex::escape(&query.pattern)
    };
    let re = RegexBuilder::new(&pat)
        .case_insensitive(!query.case_sensitive)
        .build()
        .map_err(|e| ServiceError::Other(format!("正則表達式無效: {e}")))?;

    let exts: Vec<String> = query
        .extensions
        .iter()
        .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();

    let mut hits = Vec::new();
    let walker = WalkBuilder::new(root)
        .hidden(false)
        .git_ignore(false)
        .build();

    for entry in walker.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if !exts.is_empty() {
            let matches_ext = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| exts.iter().any(|x| x.eq_ignore_ascii_case(e)));
            if !matches_ext {
                continue;
            }
        }
        let Ok(bytes) = fs::read(path) else {
            continue;
        };
        let (text, _) = decode_text_bytes(&bytes);
        for (idx, line) in text.lines().enumerate() {
            if re.is_match(line) {
                hits.push(TextSearchHit {
                    file_path: path.to_path_buf(),
                    line_number: idx + 1,
                    line_text: line.chars().take(300).collect(),
                });
                if hits.len() >= query.max_results {
                    return Ok(hits);
                }
            }
        }
    }
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn search_finds_xml_matches() {
        let dir = tempdir().unwrap();
        fs::write(
            dir.path().join("Defs.xml"),
            "<Defs>\n  <ThingDef><defName>CrowBar</defName></ThingDef>\n</Defs>",
        )
        .unwrap();
        let hits = search_in_directory(
            dir.path(),
            &TextSearchQuery {
                pattern: "CrowBar".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].line_number, 2);
    }
}
