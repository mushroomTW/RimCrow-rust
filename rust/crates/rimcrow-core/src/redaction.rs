//! 敏感資訊遮罩與日誌脫敏工具（對齊 `backend/utils/redaction.py`）。

use crate::py_text::{py_str_or_empty, py_strip};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

const SENSITIVE_EXACT_KEYS: &[&str] = &[
    "api_key",
    "authorization",
    "password",
    "secret",
    "steam_web_api_key",
];

const SENSITIVE_SUFFIXES: &[&str] = &["_api_key", "_token", "_password", "_secret"];
const SENSITIVE_KEY_PARTS: &[&str] = &["access_token", "refresh_token"];

/// 判斷欄位名稱是否屬於敏感憑證鍵值（Python `strip()` 與完整 Unicode `lower()`）。
pub fn is_sensitive_key(key: &str) -> bool {
    let lowered = py_strip(key).to_lowercase();
    SENSITIVE_EXACT_KEYS.contains(&lowered.as_str())
        || SENSITIVE_SUFFIXES.iter().any(|s| lowered.ends_with(s))
        || SENSITIVE_KEY_PARTS.iter().any(|p| lowered.contains(p))
}

/// 遮罩密文內容，保留頭尾各 4 個字元（長度 `<= 8` 時回傳 `"***"`）。
pub fn mask_secret(value: &str) -> String {
    if value.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = value.chars().collect();
    if chars.len() > 8 {
        let head: String = chars[..4].iter().collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("{head}...{tail}")
    } else {
        "***".to_string()
    }
}

/// 產生不可逆指紋（SHA-256 hex 前 `length` 碼），供快取鍵與診斷識別使用。
pub fn fingerprint_secret(value: &str, length: usize) -> String {
    if value.is_empty() {
        return String::new();
    }
    let digest = Sha256::digest(value.as_bytes());
    let hex_str = hex::encode(digest);
    hex_str.chars().take(length).collect()
}

/// 遞迴脫敏 JSON 值。
pub fn redact_sensitive_json(value: &Value, max_depth: usize) -> Value {
    if max_depth == 0 {
        return Value::String("<max-depth>".to_string());
    }
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                let redacted = if is_sensitive_key(k) {
                    // 與原版 `mask_secret(item)` 相同，先套用 `str(item or "")`。
                    Value::String(mask_secret(&py_str_or_empty(v)))
                } else {
                    redact_sensitive_json(v, max_depth - 1)
                };
                out.insert(k.clone(), redacted);
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(
            arr.iter()
                .map(|item| redact_sensitive_json(item, max_depth - 1))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn redact_masks_keys() {
        let input = json!({
            "api_key": "sk-1234567890abcdef",
            "nested": { "proxy_password": "secret" },
            "model": "gpt-5"
        });
        let out = redact_sensitive_json(&input, 8);
        assert_eq!(out["api_key"], "sk-1...cdef");
        assert_eq!(out["nested"]["proxy_password"], "***");
        assert_eq!(out["model"], "gpt-5");
        assert_eq!(fingerprint_secret("abc", 16).len(), 16);
    }

    #[test]
    fn matches_original_key_and_value_rules() {
        // 原版用 Python strip()（含 U+001C..U+001F）與完整 Unicode lower()。
        assert!(is_sensitive_key("\u{1c}API_KEY\u{1f}"));
        // 克耳文符號 U+212A 在完整 lower() 下為 `k`。
        assert!(is_sensitive_key("API_\u{212a}EY"));
        let out = redact_sensitive_json(
            &json!({"secret": true, "x_token": false, "y_secret": [1, 2, 3, 4, 5]}),
            8,
        );
        assert_eq!(
            out,
            json!({"secret": "***", "x_token": "", "y_secret": "[1, ..., 5]"})
        );
    }
}
