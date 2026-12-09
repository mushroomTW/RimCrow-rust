//! `backend/load_order/package_tokens.py` 的 Rust 移植。
//!
//! 只改 `src/port.rs`；改簽名後執行 `rust-anything refresh`，再以 `rust-anything diff` 對照錄製結果。

#![forbid(unsafe_code)]

use serde_json::{Map, Value, json};
use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};

const STEAM_SUFFIX: &str = "_steam";
const LOCAL_SUFFIX: &str = "_local";

/// Python `str.isspace`：比 Rust 的 White_Space 多出 U+001C..U+001F。
fn py_isspace(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

fn py_strip(s: &str) -> &str {
    s.trim_matches(py_isspace)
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

/// 綁定層把 NaN、±Infinity、-0.0 傳成 `{"$num": "..."}`，此處還原為 Python `str(float)`。
fn special_float(v: &Value) -> Option<&'static str> {
    let Value::Object(m) = v else { return None };
    let text = m.get("$num").filter(|_| m.len() == 1)?.as_str()?;
    [
        ("NaN", "nan"),
        ("Infinity", "inf"),
        ("-Infinity", "-inf"),
        ("-0", "-0.0"),
    ]
    .into_iter()
    .find_map(|(k, py)| (k == text).then_some(py))
}

/// Python `str()` 套用在綁定層傳入的值上。
fn py_str_value(v: &Value) -> String {
    if let Some(py) = special_float(v) {
        return py.to_string();
    }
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
        Value::Object(map) => {
            let inner: Vec<String> = map
                .iter()
                .map(|(k, x)| format!("{}: {}", py_repr_str(k), py_repr_value(x)))
                .collect();
            format!("{{{}}}", inner.join(", "))
        }
    }
}

fn py_truthy(v: &Value) -> bool {
    if let Some(py) = special_float(v) {
        return py != "-0.0";
    }
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// `normalize_text`：`str(value or "").strip()`。
fn normalize_text(v: &Value) -> String {
    if !py_truthy(v) {
        return String::new();
    }
    py_strip(&py_str_value(v)).to_string()
}

/// `backend.utils.tools.normalize_package_id`（此處只會收到字串）。
fn normalize_package_id(text: &str) -> String {
    let n = py_strip(text).to_lowercase();
    let stem = n
        .strip_suffix(STEAM_SUFFIX)
        .or_else(|| n.strip_suffix(LOCAL_SUFFIX));
    stem.unwrap_or(&n).to_string()
}

/// `PackageTokenInfo` 的欄位：(raw_token, normalized_token, canonical_package_id, source_preference)。
/// 空字串時三者皆空、來源為 `any`，與原版的提前回傳結果相同。
fn parse_token(value: &Value) -> (String, String, String, &'static str) {
    let raw = normalize_text(value);
    let normalized = raw.to_lowercase();
    let (canonical, preference) = if let Some(stem) = normalized.strip_suffix(STEAM_SUFFIX) {
        (normalize_package_id(stem), "steam")
    } else if let Some(stem) = normalized.strip_suffix(LOCAL_SUFFIX) {
        (normalize_package_id(stem), "local")
    } else {
        (normalize_package_id(&normalized), "any")
    };
    (raw, normalized, canonical, preference)
}

/// 移植自 `parse_package_token`（`backend/load_order/package_tokens.py:21`）。
/// 回傳值為 dataclass 的 `repr`，與錄製格式 `{"$repr", "text"}` 相同。
pub fn parse_package_token(value: Value) -> Result<Value, String> {
    let (raw, normalized, canonical, preference) = parse_token(&value);
    let text = format!(
        "PackageTokenInfo(raw_token={}, normalized_token={}, canonical_package_id={}, source_preference={})",
        py_repr_str(&raw),
        py_repr_str(&normalized),
        py_repr_str(&canonical),
        py_repr_str(preference)
    );
    Ok(json!({"$repr": "PackageTokenInfo", "text": text}))
}

/// 移植自 `strip_package_token_suffix`（`backend/load_order/package_tokens.py:48`）。
pub fn strip_package_token_suffix(value: Value) -> Result<String, String> {
    Ok(parse_token(&value).2)
}

/// 移植自 `is_steam_package_token`（`backend/load_order/package_tokens.py:52`）。
pub fn is_steam_package_token(value: Value) -> Result<bool, String> {
    Ok(parse_token(&value).3 == "steam")
}

/// 移植自 `build_steam_package_token`（`backend/load_order/package_tokens.py:56`）。
pub fn build_steam_package_token(package_id: Value) -> Result<String, String> {
    let canonical = parse_token(&package_id).2;
    Ok(if canonical.is_empty() {
        canonical
    } else {
        format!("{canonical}{STEAM_SUFFIX}")
    })
}

/// 移植自 `select_mod_instance`（`backend/load_order/package_tokens.py:61`）。
pub fn select_mod_instance(
    mod_record: Option<Value>,
    package_token: Value,
) -> Result<Value, String> {
    let Some(Value::Object(record)) = mod_record else {
        return Ok(Value::Object(Map::new()));
    };
    let token_source = if py_truthy(&package_token) {
        package_token
    } else {
        record.get("package_id").cloned().unwrap_or(Value::Null)
    };
    let (_, normalized, canonical, preference) = parse_token(&token_source);
    if canonical.is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    let mut selected = record.clone();
    let mut is_workshop = false;
    if let (true, Some(Value::Object(variant))) = (
        preference == "steam",
        record.get("coexist_workshop_variant"),
    ) {
        is_workshop = true;
        for (key, value) in variant {
            selected.insert(key.clone(), value.clone());
        }
    }
    let active = if is_workshop {
        normalized
    } else {
        canonical.clone()
    };
    selected.insert("package_id".into(), Value::String(canonical.clone()));
    selected.insert("canonical_package_id".into(), Value::String(canonical));
    selected.insert("active_package_token".into(), Value::String(active));
    let preference = if is_workshop { "steam" } else { "local" };
    selected.insert("source_preference".into(), Value::String(preference.into()));
    selected.insert("is_coexistence".into(), Value::Bool(is_workshop));
    Ok(Value::Object(selected))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_suffixes_and_python_semantics() {
        assert_eq!(
            strip_package_token_suffix(json!(" A.B_STEAM ")).unwrap(),
            "a.b"
        );
        assert_eq!(
            strip_package_token_suffix(json!("a_steam_steam")).unwrap(),
            "a"
        );
        assert_eq!(
            strip_package_token_suffix(json!("\u{1c}x.y\u{1f}")).unwrap(),
            "x.y"
        );
        assert_eq!(strip_package_token_suffix(json!(1.0e20)).unwrap(), "1e+20");
        assert_eq!(strip_package_token_suffix(json!(0)).unwrap(), "");
        assert!(is_steam_package_token(json!("a_Steam")).unwrap());
        assert!(!is_steam_package_token(json!("a_local")).unwrap());
        assert_eq!(build_steam_package_token(json!("_steam")).unwrap(), "");
        assert_eq!(
            build_steam_package_token(json!("A.B")).unwrap(),
            "a.b_steam"
        );
    }

    #[test]
    fn select_instance_merges_workshop_variant() {
        let record =
            json!({"package_id": "a.b", "name": "L", "coexist_workshop_variant": {"name": "W"}});
        let out = select_mod_instance(Some(record.clone()), json!("A.B_steam")).unwrap();
        assert_eq!(out["name"], "W");
        assert_eq!(out["active_package_token"], "a.b_steam");
        assert_eq!(out["is_coexistence"], true);
        let out = select_mod_instance(Some(record), Value::Null).unwrap();
        assert_eq!(out["name"], "L");
        assert_eq!(out["source_preference"], "local");
        assert_eq!(select_mod_instance(None, json!("a")).unwrap(), json!({}));
    }
}
