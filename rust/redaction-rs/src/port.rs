//! `backend/utils/redaction.py` 的 Rust 移植。
//!
//! 只改 `src/port.rs`；改簽名後執行 `rust-anything refresh`，再以 `rust-anything diff` 對照錄製結果。

#![forbid(unsafe_code)]

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};

#[rustfmt::skip]
const SENSITIVE_EXACT_KEYS: [&str; 5] = ["api_key", "authorization", "password", "secret", "steam_web_api_key"];
const SENSITIVE_SUFFIXES: [&str; 4] = ["_api_key", "_token", "_password", "_secret"];
const SENSITIVE_KEY_PARTS: [&str; 2] = ["access_token", "refresh_token"];

/// Python `str.strip()`：空白比 Rust 的 White_Space 多出 U+001C..U+001F。
fn py_strip(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

/// Python `str.isprintable`（單一非 ASCII 字元）。
fn py_isprintable(c: char) -> bool {
    use GeneralCategory as G;
    #[rustfmt::skip]
    const HIDDEN: [G; 8] = [G::Control, G::Format, G::Surrogate, G::PrivateUse, G::Unassigned,
        G::LineSeparator, G::ParagraphSeparator, G::SpaceSeparator];
    !HIDDEN.contains(&c.general_category())
}

/// Python `repr(str)`。
fn py_repr_str(s: &str) -> String {
    let quote = ['\'', '"'][usize::from(s.contains('\'') && !s.contains('"'))];
    let mut out = quote.to_string();
    for c in s.chars() {
        let n = c as u32;
        match c {
            '\\' | '\t' | '\n' | '\r' => out.extend(c.escape_default()),
            _ if c == quote => out.extend(['\\', c]),
            _ if n >= 0x20 && n != 0x7f && (c.is_ascii() || py_isprintable(c)) => out.push(c),
            _ if n <= 0xff => out.push_str(&format!("\\x{n:02x}")),
            _ if n <= 0xffff => out.push_str(&format!("\\u{n:04x}")),
            _ => out.push_str(&format!("\\U{n:08x}")),
        }
    }
    out.push(quote);
    out
}

/// Python `repr(float)`：最短往返位數，指數小於 -4 或大於等於 16 時用科學記號。
fn py_repr_float(f: f64) -> String {
    let sci = format!("{:e}", f.abs());
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let digits = mantissa.replace('.', "");
    let body = if !(-4..16).contains(&exp) {
        let exp_sign = if exp < 0 { '-' } else { '+' };
        format!("{mantissa}e{exp_sign}{:02}", exp.abs())
    } else if exp < 0 {
        format!("0.{}{digits}", "0".repeat((-exp - 1) as usize))
    } else {
        let int_len = (exp + 1) as usize;
        let padded = format!("{digits:0<int_len$}");
        let (int_part, frac) = padded.split_at(int_len);
        format!("{int_part}.{}", if frac.is_empty() { "0" } else { frac })
    };
    format!("{}{body}", if f.is_sign_negative() { "-" } else { "" })
}

fn py_repr_value(v: &Value) -> String {
    match v {
        Value::String(s) => py_repr_str(s),
        _ => py_str_value(v),
    }
}

/// Python `str()` 套用在 `json.loads` 產生的值上。
fn py_str_value(v: &Value) -> String {
    match v {
        Value::Null => "None".to_string(),
        Value::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        Value::Number(n) if !n.is_f64() => n.to_string(),
        Value::Number(n) => py_repr_float(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => s.clone(),
        Value::Array(items) => {
            let inner: Vec<String> = items.iter().map(py_repr_value).collect();
            format!("[{}]", inner.join(", "))
        }
        Value::Object(map) if big_int(v).is_some() => {
            map["$int"].as_str().unwrap_or_default().into()
        }
        Value::Object(map) => {
            let inner: Vec<String> = map
                .iter()
                .map(|(k, x)| format!("{}: {}", py_repr_str(k), py_repr_value(x)))
                .collect();
            format!("{{{}}}", inner.join(", "))
        }
    }
}

/// 超出 i64 的 Python `int` 由 bridge 包成 `{"$int": "<十進位>"}`，視為整數純量。
fn big_int(v: &Value) -> Option<&str> {
    match v {
        Value::Object(map) if map.len() == 1 => map.get("$int")?.as_str(),
        _ => None,
    }
}

/// `str(value or "")`：假值（None、False、0、空字串、空容器）得空字串。
fn py_str_or_empty(v: &Value) -> String {
    let falsy = match v {
        Value::Null => true,
        Value::Bool(b) => !b,
        Value::Number(n) => n.as_f64() == Some(0.0),
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
    };
    if falsy {
        String::new()
    } else {
        py_str_value(v)
    }
}

fn sensitive(key: &str) -> bool {
    let lowered = py_strip(key).to_lowercase();
    SENSITIVE_EXACT_KEYS.contains(&lowered.as_str())
        || SENSITIVE_SUFFIXES.iter().any(|s| lowered.ends_with(s))
        || SENSITIVE_KEY_PARTS.iter().any(|p| lowered.contains(p))
}

fn mask(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    match chars.len() {
        0 => String::new(),
        n if n > 8 => format!(
            "{}...{}",
            chars[..4].iter().collect::<String>(),
            chars[n - 4..].iter().collect::<String>()
        ),
        _ => "***".into(),
    }
}

/// Port of `is_sensitive_key` (`backend/utils/redaction.py:34`).
pub fn is_sensitive_key(key: Value) -> Result<bool, String> {
    Ok(sensitive(&py_str_or_empty(&key)))
}

/// Port of `mask_secret` (`backend/utils/redaction.py:43`).
pub fn mask_secret(value: Value) -> Result<String, String> {
    Ok(mask(&py_str_or_empty(&value)))
}

/// Port of `fingerprint_secret` (`backend/utils/redaction.py:50`)：`hexdigest()[:length]`，含負數切片。
pub fn fingerprint_secret(value: Value, length: i64) -> Result<String, String> {
    let text = py_str_or_empty(&value);
    if text.is_empty() {
        return Ok(String::new());
    }
    let digest = hex::encode(Sha256::digest(text.as_bytes()));
    let len = digest.len() as i64;
    let end = (if length < 0 { len + length } else { length }).clamp(0, len);
    Ok(digest[..end as usize].to_string())
}

/// Port of `redact_sensitive_data` (`backend/utils/redaction.py:57`).
pub fn redact_sensitive_data(value: Value, max_depth: i64) -> Result<Value, String> {
    if max_depth <= 0 {
        return Ok(Value::String("<max-depth>".into()));
    }
    if big_int(&value).is_some() {
        return Ok(value);
    }
    Ok(match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(key, item)| {
                    let redacted = match sensitive(&key) {
                        true => Value::String(mask(&py_str_or_empty(&item))),
                        false => redact_sensitive_data(item, max_depth - 1)?,
                    };
                    Ok((key, redacted))
                })
                .collect::<Result<Map<_, _>, String>>()?,
        ),
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|item| redact_sensitive_data(item, max_depth - 1))
                .collect::<Result<_, _>>()?,
        ),
        other => other,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keys_and_masks_like_python() {
        assert!(is_sensitive_key(json!(" Steam_Web_API_Key ")).unwrap());
        assert!(is_sensitive_key(json!("x_ACCESS_TOKEN_y")).unwrap());
        assert!(!is_sensitive_key(json!(0)).unwrap());
        assert_eq!(
            mask_secret(json!("sk-1234567890abcdef")).unwrap(),
            "sk-1...cdef"
        );
        assert_eq!(mask_secret(json!("短密碼")).unwrap(), "***");
        assert_eq!(mask_secret(json!(true)).unwrap(), "***");
        assert_eq!(mask_secret(json!(false)).unwrap(), "");
        assert_eq!(mask_secret(json!(["abcdef", 1])).unwrap(), "['ab..., 1]");
    }

    #[test]
    fn fingerprint_slices_like_python() {
        let full = fingerprint_secret(json!("abc"), 100).unwrap();
        assert_eq!(full.len(), 64);
        assert_eq!(fingerprint_secret(json!("abc"), 16).unwrap(), full[..16]);
        assert_eq!(fingerprint_secret(json!("abc"), -60).unwrap(), full[..4]);
        assert_eq!(fingerprint_secret(json!("abc"), -100).unwrap(), "");
        assert_eq!(fingerprint_secret(json!(""), 16).unwrap(), "");
    }

    #[test]
    fn redact_recurses_and_stops_at_depth() {
        let input = json!({"api_key": "sk-1234567890abcdef", "n": {"proxy_password": 12}, "l": [1, {"t": 2}]});
        let out = redact_sensitive_data(input, 8).unwrap();
        assert_eq!(
            out,
            json!({"api_key": "sk-1...cdef", "n": {"proxy_password": "***"}, "l": [1, {"t": 2}]})
        );
        assert_eq!(
            redact_sensitive_data(json!({"a": {"b": 1}}), 1).unwrap(),
            json!({"a": "<max-depth>"})
        );
        assert_eq!(
            redact_sensitive_data(json!(5), 0).unwrap(),
            json!("<max-depth>")
        );
    }
}
