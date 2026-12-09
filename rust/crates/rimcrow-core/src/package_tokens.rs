//! 載入順序包名 Token 解析與正規化（對齊 `backend/load_order/package_tokens.py`）。

use crate::models::PackageTokenInfo;
use crate::py_text::py_strip;

pub const STEAM_SUFFIX: &str = "_steam";
pub const LOCAL_SUFFIX: &str = "_local";

/// 正規化 `packageId`（去除前後空白、轉小寫後去掉字尾 `_steam` / `_local`）。
/// 與原版相同採 Unicode 小寫（Python `str.lower`），非 ASCII 大寫字母也會轉換。
pub fn normalize_package_id(package_id: &str) -> String {
    let trimmed = py_strip(package_id).to_lowercase();
    let stripped = trimmed
        .strip_suffix(STEAM_SUFFIX)
        .or_else(|| trimmed.strip_suffix(LOCAL_SUFFIX))
        .unwrap_or(&trimmed);
    stripped.to_string()
}

/// 解析載入順序層的包名 Token。
pub fn parse_package_token(value: &str) -> PackageTokenInfo {
    let raw_token = py_strip(value).to_string();
    let normalized_token = raw_token.to_lowercase();
    if normalized_token.is_empty() {
        return PackageTokenInfo {
            raw_token: String::new(),
            normalized_token: String::new(),
            canonical_package_id: String::new(),
            source_preference: "any".to_string(),
        };
    }

    if let Some(base) = normalized_token.strip_suffix(STEAM_SUFFIX) {
        let canonical_package_id = normalize_package_id(base);
        return PackageTokenInfo {
            raw_token,
            normalized_token,
            canonical_package_id,
            source_preference: "steam".to_string(),
        };
    }

    if let Some(base) = normalized_token.strip_suffix(LOCAL_SUFFIX) {
        let canonical_package_id = normalize_package_id(base);
        return PackageTokenInfo {
            raw_token,
            normalized_token,
            canonical_package_id,
            source_preference: "local".to_string(),
        };
    }

    let canonical = normalize_package_id(&normalized_token);
    PackageTokenInfo {
        raw_token,
        normalized_token,
        canonical_package_id: canonical,
        source_preference: "any".to_string(),
    }
}

pub fn strip_package_token_suffix(value: &str) -> String {
    parse_package_token(value).canonical_package_id
}

pub fn is_steam_package_token(value: &str) -> bool {
    parse_package_token(value).source_preference == "steam"
}

pub fn build_steam_package_token(package_id: &str) -> String {
    let canonical = strip_package_token_suffix(package_id);
    if canonical.is_empty() {
        String::new()
    } else {
        format!("{canonical}{STEAM_SUFFIX}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_parsing_roundtrip() {
        let steam = parse_package_token("  Author.Mod_STEAM ");
        assert_eq!(steam.canonical_package_id, "author.mod");
        assert_eq!(steam.source_preference, "steam");
        assert!(is_steam_package_token("author.mod_steam"));
        assert_eq!(build_steam_package_token("Author.Mod"), "author.mod_steam");
    }

    /// 期望值取自原版 Python 的錄製結果 `rust/package-tokens-rs/cases.jsonl`。
    #[test]
    fn matches_python_lower_and_strip() {
        assert_eq!(strip_package_token_suffix("\u{1c}X.Y_steam\u{1f}"), "x.y");
        assert_eq!(strip_package_token_suffix("\u{c4}.Mod_STEAM"), "\u{e4}.mod");
        assert_eq!(
            normalize_package_id("\u{130}stanbul.mod"),
            "i\u{307}stanbul.mod"
        );
        assert_eq!(strip_package_token_suffix("a_steam_steam"), "a");
    }
}
