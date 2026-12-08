//! 語言註冊表與語言包字典合併工具（對齊 `backend/i18n/`）。

use regex::Regex;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

/// 專案內部統一語言定義。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageSpec {
    pub code: &'static str,
    pub english_name: &'static str,
    pub label: &'static str,
    pub aliases: &'static [&'static str],
    pub steam_elanguage: Option<i64>,
}

pub const LANGUAGE_SPECS: &[LanguageSpec] = &[
    // 中文與亞洲語言
    LanguageSpec {
        code: "zh-CN",
        english_name: "ChineseSimplified",
        label: "简体中文",
        aliases: &["Chinese", "zh", "zh-Hans", "schinese", "Simplified_Chinese"],
        steam_elanguage: Some(6),
    },
    LanguageSpec {
        code: "zh-TW",
        english_name: "ChineseTraditional",
        label: "繁體中文",
        aliases: &["zh-Hant", "tchinese", "Traditional_Chinese"],
        steam_elanguage: Some(7),
    },
    LanguageSpec {
        code: "ja",
        english_name: "Japanese",
        label: "日本語",
        aliases: &["ja-JP"],
        steam_elanguage: Some(10),
    },
    LanguageSpec {
        code: "ko",
        english_name: "Korean",
        label: "한국어",
        aliases: &["ko-KR"],
        steam_elanguage: Some(4),
    },
    LanguageSpec {
        code: "vi",
        english_name: "Vietnamese",
        label: "Tiếng Việt",
        aliases: &[],
        steam_elanguage: Some(28),
    },
    LanguageSpec {
        code: "th",
        english_name: "Thai",
        label: "ไทย",
        aliases: &[],
        steam_elanguage: Some(9),
    },
    LanguageSpec {
        code: "id",
        english_name: "Indonesian",
        label: "Bahasa Indonesia",
        aliases: &[],
        steam_elanguage: None,
    },
    // 歐洲主要語言
    LanguageSpec {
        code: "en",
        english_name: "English",
        label: "English",
        aliases: &[],
        steam_elanguage: Some(0),
    },
    LanguageSpec {
        code: "fr",
        english_name: "French",
        label: "Français",
        aliases: &[],
        steam_elanguage: Some(2),
    },
    LanguageSpec {
        code: "de",
        english_name: "German",
        label: "Deutsch",
        aliases: &[],
        steam_elanguage: Some(1),
    },
    LanguageSpec {
        code: "it",
        english_name: "Italian",
        label: "Italiano",
        aliases: &[],
        steam_elanguage: Some(3),
    },
    LanguageSpec {
        code: "ru",
        english_name: "Russian",
        label: "Русский",
        aliases: &[],
        steam_elanguage: Some(8),
    },
    LanguageSpec {
        code: "es",
        english_name: "Spanish",
        label: "Español",
        aliases: &[],
        steam_elanguage: Some(5),
    },
    LanguageSpec {
        code: "es-419",
        english_name: "SpanishLatin",
        label: "Español LATAM",
        aliases: &["es-la", "Latam_Spanish"],
        steam_elanguage: Some(27),
    },
    LanguageSpec {
        code: "pt",
        english_name: "Portuguese",
        label: "Português",
        aliases: &[],
        steam_elanguage: Some(11),
    },
    LanguageSpec {
        code: "pt-BR",
        english_name: "PortugueseBrazilian",
        label: "Português-BR",
        aliases: &["pt-br", "Brazilian"],
        steam_elanguage: Some(22),
    },
    LanguageSpec {
        code: "pl",
        english_name: "Polish",
        label: "Polski",
        aliases: &[],
        steam_elanguage: Some(12),
    },
    LanguageSpec {
        code: "sv",
        english_name: "Swedish",
        label: "Svenska",
        aliases: &[],
        steam_elanguage: Some(17),
    },
    LanguageSpec {
        code: "da",
        english_name: "Danish",
        label: "Dansk",
        aliases: &[],
        steam_elanguage: Some(13),
    },
    LanguageSpec {
        code: "no",
        english_name: "Norwegian",
        label: "Norsk",
        aliases: &[],
        steam_elanguage: Some(16),
    },
    LanguageSpec {
        code: "fi",
        english_name: "Finnish",
        label: "Suomi",
        aliases: &[],
        steam_elanguage: Some(15),
    },
    LanguageSpec {
        code: "cs",
        english_name: "Czech",
        label: "Čeština",
        aliases: &[],
        steam_elanguage: Some(19),
    },
    LanguageSpec {
        code: "uk",
        english_name: "Ukrainian",
        label: "Українська",
        aliases: &["ua"],
        steam_elanguage: Some(26),
    },
    LanguageSpec {
        code: "hu",
        english_name: "Hungarian",
        label: "Magyar",
        aliases: &[],
        steam_elanguage: Some(18),
    },
    LanguageSpec {
        code: "ro",
        english_name: "Romanian",
        label: "Română",
        aliases: &[],
        steam_elanguage: Some(20),
    },
    LanguageSpec {
        code: "sk",
        english_name: "Slovak",
        label: "Slovenčina",
        aliases: &[],
        steam_elanguage: None,
    },
    LanguageSpec {
        code: "et",
        english_name: "Estonian",
        label: "Eesti",
        aliases: &[],
        steam_elanguage: None,
    },
    LanguageSpec {
        code: "tr",
        english_name: "Turkish",
        label: "Türkçe",
        aliases: &[],
        steam_elanguage: Some(21),
    },
    LanguageSpec {
        code: "nl",
        english_name: "Dutch",
        label: "Nederlands",
        aliases: &[],
        steam_elanguage: Some(14),
    },
    LanguageSpec {
        code: "el",
        english_name: "Greek",
        label: "Ελληνικά",
        aliases: &[],
        steam_elanguage: Some(24),
    },
    LanguageSpec {
        code: "ca",
        english_name: "Catalan",
        label: "Català",
        aliases: &[],
        steam_elanguage: None,
    },
    // 中東與其它語言
    LanguageSpec {
        code: "ar",
        english_name: "Arabic",
        label: "العربية",
        aliases: &[],
        steam_elanguage: Some(25),
    },
    LanguageSpec {
        code: "he",
        english_name: "Hebrew",
        label: "עברית",
        aliases: &[],
        steam_elanguage: None,
    },
    LanguageSpec {
        code: "bg",
        english_name: "Bulgarian",
        label: "Български",
        aliases: &[],
        steam_elanguage: Some(23),
    },
];

static PAREN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s*\(.*?\)\s*").expect("valid paren regex"));
static SEP_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\s/]+").expect("valid sep regex"));
static MULTI_DASH_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"-{2,}").expect("valid dash regex"));

static LOOKUP_INDEX: LazyLock<HashMap<String, &'static LanguageSpec>> = LazyLock::new(|| {
    let mut map = HashMap::new();
    for spec in LANGUAGE_SPECS {
        let candidates = [spec.code, spec.english_name, spec.label]
            .into_iter()
            .chain(spec.aliases.iter().copied());
        for cand in candidates {
            let key = normalize_lookup_key(cand);
            if key.is_empty() {
                continue;
            }
            let compact = key.replace('-', "");
            map.insert(key.clone(), spec);
            if !compact.is_empty() && compact != key {
                map.insert(compact, spec);
            }
        }
    }
    map
});

static STEAM_INDEX: LazyLock<HashMap<i64, &'static LanguageSpec>> = LazyLock::new(|| {
    let mut map = HashMap::new();
    for spec in LANGUAGE_SPECS {
        if let Some(id) = spec.steam_elanguage {
            map.insert(id, spec);
        }
    }
    map
});

fn normalize_lookup_key(value: &str) -> String {
    let lowered = value.trim().to_lowercase();
    if lowered.is_empty() {
        return String::new();
    }
    let no_paren = PAREN_RE.replace_all(&lowered, "");
    let underscored = no_paren.replace('_', "-");
    let dashed = SEP_RE.replace_all(&underscored, "-");
    MULTI_DASH_RE
        .replace_all(&dashed, "-")
        .trim_matches('-')
        .to_string()
}

fn canonicalize_language_tag(normalized: &str) -> String {
    let parts: Vec<&str> = normalized.split('-').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return String::new();
    }
    let mut out = Vec::with_capacity(parts.len());
    out.push(parts[0].to_lowercase());
    for part in &parts[1..] {
        if part.chars().all(|c| c.is_ascii_digit()) {
            out.push((*part).to_string());
        } else if part.chars().count() == 2 && part.chars().all(|c| c.is_alphabetic()) {
            out.push(part.to_uppercase());
        } else if part.chars().count() == 4 && part.chars().all(|c| c.is_alphabetic()) {
            let mut chars = part.chars();
            if let Some(first) = chars.next() {
                let titled: String = first
                    .to_uppercase()
                    .chain(chars.flat_map(|c| c.to_lowercase()))
                    .collect();
                out.push(titled);
            }
        } else {
            out.push(part.to_lowercase());
        }
    }
    out.join("-")
}

/// 將任意語言輸入統一成標準語言碼。
pub fn normalize_language_code(value: &str, default: &str) -> String {
    let normalized = normalize_lookup_key(value);
    if !normalized.is_empty() {
        let compact = normalized.replace('-', "");
        if let Some(spec) = LOOKUP_INDEX
            .get(&normalized)
            .or_else(|| LOOKUP_INDEX.get(&compact))
        {
            return spec.code.to_string();
        }
        return canonicalize_language_tag(&normalized);
    }
    let fallback = normalize_lookup_key(default);
    if fallback.is_empty() {
        return String::new();
    }
    let compact = fallback.replace('-', "");
    if let Some(spec) = LOOKUP_INDEX
        .get(&fallback)
        .or_else(|| LOOKUP_INDEX.get(&compact))
    {
        spec.code.to_string()
    } else {
        canonicalize_language_tag(&fallback)
    }
}

/// 批量正規化語言碼並去重，保留原始順序。
pub fn normalize_language_codes(values: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for val in values {
        let code = normalize_language_code(val, "");
        if !code.is_empty() && seen.insert(code.clone()) {
            out.push(code);
        }
    }
    out
}

pub fn get_language_spec(value: &str) -> Option<&'static LanguageSpec> {
    let code = normalize_language_code(value, "");
    LANGUAGE_SPECS.iter().find(|s| s.code == code)
}

pub fn get_language_english_name(value: &str, default: &str) -> String {
    get_language_spec(value)
        .map(|s| s.english_name.to_string())
        .unwrap_or_else(|| default.to_string())
}

pub fn get_language_label(value: &str, default: &str) -> String {
    get_language_spec(value)
        .map(|s| s.label.to_string())
        .unwrap_or_else(|| default.to_string())
}

/// 將任意語言輸入轉換為 Steam `ELanguage` 整數。
pub fn to_steam_elanguage(value: &str, default: &str) -> i64 {
    let key = normalize_lookup_key(value);
    if matches!(key.as_str(), "none" | "default" | "steam-default") {
        return -1;
    }
    if let Ok(num) = value.trim().parse::<i64>()
        && (num == -1 || STEAM_INDEX.contains_key(&num))
    {
        return num;
    }
    if let Some(spec) = get_language_spec(value)
        && let Some(id) = spec.steam_elanguage
    {
        return id;
    }
    if let Ok(num) = default.trim().parse::<i64>() {
        return if num == -1 || STEAM_INDEX.contains_key(&num) {
            num
        } else {
            0
        };
    }
    get_language_spec(default)
        .and_then(|s| s.steam_elanguage)
        .unwrap_or(0)
}

/// 遞迴合併 JSON 語言包物件。
pub fn deep_merge(
    base: &Map<String, Value>,
    override_map: &Map<String, Value>,
) -> Map<String, Value> {
    let mut result = base.clone();
    for (k, v) in override_map {
        if let (Some(Value::Object(base_obj)), Value::Object(ovr_obj)) = (result.get(k), v) {
            result.insert(k.clone(), Value::Object(deep_merge(base_obj, ovr_obj)));
        } else {
            result.insert(k.clone(), v.clone());
        }
    }
    result
}

/// 刪除巢狀點分鍵值，若父層變空則一併清理。
pub fn delete_nested(
    payload: &mut Map<String, Value>,
    dotted_key: &str,
) -> Result<bool, &'static str> {
    let parts: Vec<&str> = dotted_key.split('.').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return Err("語言包 key 不能为空");
    }
    fn remove_rec(map: &mut Map<String, Value>, parts: &[&str]) -> bool {
        if parts.len() == 1 {
            return map.remove(parts[0]).is_some();
        }
        let Some(Value::Object(child)) = map.get_mut(parts[0]) else {
            return false;
        };
        let removed = remove_rec(child, &parts[1..]);
        if removed && child.is_empty() {
            map.remove(parts[0]);
        }
        removed
    }
    Ok(remove_rec(payload, &parts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn language_normalization_and_steam_mapping() {
        assert_eq!(normalize_language_code("ChineseTraditional", ""), "zh-TW");
        assert_eq!(normalize_language_code("schinese", ""), "zh-CN");
        assert_eq!(normalize_language_code("pt_br", ""), "pt-BR");
        assert_eq!(normalize_language_code("", "zh-Hant"), "zh-TW");
        assert_eq!(
            get_language_english_name("zh-TW", "English"),
            "ChineseTraditional"
        );
        assert_eq!(get_language_label("ja", "English"), "日本語");
        assert_eq!(to_steam_elanguage("zh-TW", "en"), 7);
        assert_eq!(to_steam_elanguage("steam-default", "en"), -1);
    }

    #[test]
    fn merge_and_delete_nested_keys() {
        let base = json!({"a": {"b": "1", "c": "2"}})
            .as_object()
            .unwrap()
            .clone();
        let ovr = json!({"a": {"b": "override"}}).as_object().unwrap().clone();
        let mut merged = deep_merge(&base, &ovr);
        assert_eq!(merged["a"]["b"], "override");
        assert_eq!(merged["a"]["c"], "2");
        assert!(delete_nested(&mut merged, "a.b").unwrap());
        assert!(delete_nested(&mut merged, "a.c").unwrap());
        assert!(!merged.contains_key("a"));
    }
}
