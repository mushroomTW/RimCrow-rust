//! 嵌入式 6 國語系載入器（直接複用原版 `frontend/src/locales/*.json`）。

use serde_json::Value;
use std::collections::HashMap;

pub const AVAILABLE_LOCALES: &[(&str, &str)] = &[
    ("zh-TW", "繁體中文"),
    ("zh-CN", "简体中文"),
    ("en", "English"),
    ("de", "Deutsch"),
    ("ko", "한국어"),
    ("ru", "Русский"),
];

/// 多語系字典管理器。
pub struct LocaleCatalog {
    bundles: HashMap<&'static str, Value>,
    pub current_lang: String,
}

impl LocaleCatalog {
    pub fn load(initial_lang: &str) -> Self {
        let mut bundles = HashMap::new();
        for &(code, raw) in &[
            (
                "zh-TW",
                include_str!("../../../../frontend/src/locales/zh-TW.json"),
            ),
            (
                "zh-CN",
                include_str!("../../../../frontend/src/locales/zh-CN.json"),
            ),
            (
                "en",
                include_str!("../../../../frontend/src/locales/en.json"),
            ),
            (
                "de",
                include_str!("../../../../frontend/src/locales/de.json"),
            ),
            (
                "ko",
                include_str!("../../../../frontend/src/locales/ko.json"),
            ),
            (
                "ru",
                include_str!("../../../../frontend/src/locales/ru.json"),
            ),
        ] {
            if let Ok(val) = serde_json::from_str::<Value>(raw) {
                bundles.insert(code, val);
            }
        }
        Self {
            bundles,
            current_lang: initial_lang.to_string(),
        }
    }

    /// 依點分鍵值查詢翻譯，找不到時回退 `zh-TW` / `default`。
    pub fn t(&self, dotted_key: &str, default: &str) -> String {
        let ptr = format!("/{}", dotted_key.replace('.', "/"));
        if let Some(s) = self
            .bundles
            .get(self.current_lang.as_str())
            .and_then(|v| v.pointer(&ptr))
            .and_then(Value::as_str)
        {
            return s.to_string();
        }
        if let Some(s) = self
            .bundles
            .get("zh-TW")
            .and_then(|v| v.pointer(&ptr))
            .and_then(Value::as_str)
        {
            return s.to_string();
        }
        default.to_string()
    }
}
