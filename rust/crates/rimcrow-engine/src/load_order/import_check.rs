//! 匯入清單檢查報告（對應原版 `backend/load_order/import_check.py`）。
//!
//! 核心邏輯取自通過 gate 的 `rust/import-check-rs`（含 `workshop_selection.build_install_source`
//! 與 `utils/tools.py` 的正規化），以 `serde_json::Value` 重現原版的 Python 語意；
//! 對外提供有型別的 [`build_import_check_report`]。

use super::parsers::ParsedLoadOrderData;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};

// ---- Python 內建行為 ----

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

fn is_dict(v: &Value) -> bool {
    v.is_object() && big_int(v).is_none()
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// `str(value or "")`：假值得空字串。
fn py_str_or_empty(v: &Value) -> String {
    if truthy(v) {
        py_str_value(v)
    } else {
        String::new()
    }
}

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_f64() => "float",
        Value::Number(_) => "int",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) if big_int(v).is_some() => "int",
        Value::Object(_) => "dict",
    }
}

/// Python `obj.get(key)`：不是 dict 時拋出 `AttributeError`。
fn get(obj: &Value, key: &str) -> Result<Value, String> {
    if is_dict(obj) {
        Ok(obj.get(key).cloned().unwrap_or(Value::Null))
    } else {
        Err(format!(
            "AttributeError: '{}' object has no attribute 'get'",
            type_name(obj)
        ))
    }
}

/// Python `a or b or ...`：回傳第一個真值，皆為假時回傳最後一個。
fn or(values: &[Value]) -> Value {
    values
        .iter()
        .find(|v| truthy(v))
        .or(values.last())
        .cloned()
        .unwrap_or(Value::Null)
}

fn or_empty_dict(v: Value) -> Value {
    if truthy(&v) { v } else { json!({}) }
}

fn s(text: &str) -> Value {
    Value::String(text.to_string())
}

/// Python `for x in value`（`json.loads` 可產生的型別）。
fn py_iter(v: &Value) -> Result<Vec<Value>, String> {
    match v {
        Value::Array(items) => Ok(items.clone()),
        Value::String(text) => Ok(text.chars().map(|c| Value::String(c.into())).collect()),
        Value::Object(map) if is_dict(v) => Ok(map.keys().map(|k| s(k)).collect()),
        _ => Err(format!(
            "TypeError: '{}' object is not iterable",
            type_name(v)
        )),
    }
}

/// Python `len(value)`。
fn py_len(v: &Value) -> Result<usize, String> {
    match v {
        Value::Array(items) => Ok(items.len()),
        Value::String(text) => Ok(text.chars().count()),
        Value::Object(map) if is_dict(v) => Ok(map.len()),
        _ => Err(format!(
            "TypeError: object of type '{}' has no len()",
            type_name(v)
        )),
    }
}

/// Python `value[index]`（呼叫端已確認 `index < len(value)`）。
fn py_index(v: &Value, index: usize) -> Result<Value, String> {
    match v {
        Value::Array(items) => Ok(items[index].clone()),
        Value::String(text) => Ok(text.chars().nth(index).map(String::from).into()),
        _ if is_dict(v) => Err(format!("KeyError: {index}")),
        _ => Err(format!(
            "TypeError: '{}' object is not subscriptable",
            type_name(v)
        )),
    }
}

/// Python `value[start:]`。
fn py_slice_from(v: &Value, start: usize) -> Result<Value, String> {
    match v {
        Value::Array(items) => Ok(Value::Array(items.iter().skip(start).cloned().collect())),
        Value::String(text) => Ok(Value::String(text.chars().skip(start).collect())),
        _ if is_dict(v) => Err("TypeError: unhashable type: 'slice'".into()),
        _ => Err(format!(
            "TypeError: '{}' object is not subscriptable",
            type_name(v)
        )),
    }
}

/// `ParsedLoadOrderData` 的清單欄位（bridge 傳入 `{"$object": 類名, "attrs": {...}}`）；
/// `attrs` 未列出的欄位取 dataclass 預設值 `[]`。
fn attr(obj: &Value, name: &str) -> Result<Value, String> {
    match obj.get("$object").and(obj.get("attrs")) {
        Some(attrs) => Ok(attrs.get(name).cloned().unwrap_or(json!([]))),
        None => Err(format!(
            "AttributeError: '{}' object has no attribute '{name}'",
            type_name(obj)
        )),
    }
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

/// Python 3.11 `str.isdigit` 為真、但 `isdecimal` 為假的字元（上標、圈號數字等）；`int()` 不接受。
#[rustfmt::skip]
const DIGIT_ONLY: [(u32, u32); 20] = [
    (0xb2, 0xb3), (0xb9, 0xb9), (0x1369, 0x1371), (0x19da, 0x19da), (0x2070, 0x2070),
    (0x2074, 0x2079), (0x2080, 0x2089), (0x2460, 0x2468), (0x2474, 0x247c), (0x2488, 0x2490),
    (0x24ea, 0x24ea), (0x24f5, 0x24fd), (0x24ff, 0x24ff), (0x2776, 0x277e), (0x2780, 0x2788),
    (0x278a, 0x2792), (0x10a40, 0x10a43), (0x10e60, 0x10e68), (0x11052, 0x1105a), (0x1f100, 0x1f10a),
];

/// Python `int()` 認得的十進位數字值（`re` 的 `\d`）；不是則為 `None`。
fn decimal_value(c: char) -> Option<u32> {
    let n = c as u32;
    let i = DECIMAL_ZEROS.partition_point(|z| *z <= n).checked_sub(1)?;
    let value = n - DECIMAL_ZEROS[i];
    (value < 10).then_some(value)
}

/// Python `str.isdigit`。
fn py_isdigit(text: &str) -> bool {
    !text.is_empty()
        && text.chars().all(|c| {
            let n = c as u32;
            decimal_value(c).is_some() || DIGIT_ONLY.iter().any(|(a, b)| (*a..=*b).contains(&n))
        })
}

// ---- backend/utils/tools.py ----

/// `normalize_text`：`str(value or "").strip()`。
fn normalize_text(v: &Value) -> String {
    py_strip(&py_str_or_empty(v)).to_string()
}

/// `normalize_package_id`：轉小寫並去掉一個 `_steam`／`_local` 後綴。
fn normalize_package_id(v: &Value) -> String {
    let normalized = normalize_text(v).to_lowercase();
    match normalized
        .strip_suffix("_steam")
        .or_else(|| normalized.strip_suffix("_local"))
    {
        Some(rest) => rest.to_string(),
        None => normalized,
    }
}

/// `normalize_workshop_id`（`zero_is_empty=True`）。
fn normalize_workshop_id_with(
    v: &Value,
    digits_only: bool,
    min_length: usize,
    max_length: Option<usize>,
) -> Result<String, String> {
    let value = normalize_text(v);
    if value.is_empty() {
        return Ok(value);
    }
    let isdigit = py_isdigit(&value);
    if digits_only && !isdigit {
        return Ok(String::new());
    }
    if value == "0" {
        return Ok(String::new());
    }
    if isdigit {
        // `int(value) == 0`：非十進位的數字字元會讓 `int()` 拋出 `ValueError`。
        let mut zero = true;
        for c in value.chars() {
            match decimal_value(c) {
                Some(d) => zero &= d == 0,
                None => {
                    return Err(format!(
                        "ValueError: invalid literal for int() with base 10: {}",
                        py_repr_str(&value)
                    ));
                }
            }
        }
        if zero {
            return Ok(String::new());
        }
    }
    let len = value.chars().count();
    if len < min_length || max_length.is_some_and(|max| len > max) {
        return Ok(String::new());
    }
    Ok(value)
}

pub(crate) fn normalize_workshop_id(v: &Value) -> Result<String, String> {
    normalize_workshop_id_with(v, false, 1, None)
}

// ---- backend/database/workshop_selection.py ----

const WORKSHOP_ID_MIN_LENGTH: usize = 7;
const WORKSHOP_ID_MAX_LENGTH: usize = 20;

fn normalize_cached_workshop_id(v: &Value) -> Result<String, String> {
    normalize_workshop_id_with(
        v,
        true,
        WORKSHOP_ID_MIN_LENGTH,
        Some(WORKSHOP_ID_MAX_LENGTH),
    )
}

/// `re.search(r"[?&]id=(\d{7,20})", text, re.IGNORECASE)` 的擷取群組；
/// IGNORECASE 下 `i` 也對得上 U+0130、U+0131。
fn search_id_param(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    (0..chars.len()).find_map(|start| {
        let head = chars.get(start..start + 4)?;
        let prefix_ok = matches!(head[0], '?' | '&')
            && matches!(head[1], 'i' | 'I' | '\u{130}' | '\u{131}')
            && matches!(head[2], 'd' | 'D')
            && head[3] == '=';
        if !prefix_ok {
            return None;
        }
        let digits: String = chars[start + 4..]
            .iter()
            .take_while(|c| decimal_value(**c).is_some())
            .take(WORKSHOP_ID_MAX_LENGTH)
            .collect();
        (digits.chars().count() >= WORKSHOP_ID_MIN_LENGTH).then_some(digits)
    })
}

fn extract_workshop_id_from_url(v: &Value) -> Result<String, String> {
    let text = normalize_text(v);
    if text.is_empty() {
        return Ok(text);
    }
    if py_isdigit(&text) {
        return normalize_cached_workshop_id(&s(&text));
    }
    match search_id_param(&text) {
        Some(digits) => normalize_cached_workshop_id(&s(&digits)),
        None => Ok(String::new()),
    }
}

/// `build_install_source`；`None` 以 `Value::Null` 表示。`raw` 由呼叫端保證為 dict。
fn build_install_source(
    raw: &Value,
    fallback_package_id: &str,
    source_origin: &str,
    is_replacement: bool,
) -> Result<Value, String> {
    let f = |key: &str| raw.get(key).cloned().unwrap_or(Value::Null);
    let package_id = normalize_package_id(&or(&[f("package_id"), s(fallback_package_id)]));
    let workshop_value = match or(&[f("workshop_id"), f("new_workshop_id")]) {
        v if truthy(&v) => v,
        _ => s(&extract_workshop_id_from_url(&f("url"))?),
    };
    let workshop_id = normalize_cached_workshop_id(&workshop_value)?;
    let raw_url = normalize_text(&f("url"));
    let supported_versions = match or(&[
        f("game_versions"),
        f("supported_versions"),
        f("new_versions"),
    ]) {
        v if truthy(&v) => py_iter(&v)?,
        _ => Vec::new(),
    };
    let title_value = or(&[
        f("title"),
        f("name"),
        f("new_name"),
        s(&package_id),
        s(&workshop_id),
        s(&raw_url),
    ]);
    let title = py_strip(&py_str_value(&title_value)).to_string();
    let source_kind =
        normalize_text(&or(&[f("source_kind"), f("sourceKind"), f("kind")])).to_lowercase();

    if source_kind == "git" {
        if raw_url.is_empty() {
            return Ok(Value::Null);
        }
        let install_type = py_strip(&py_str_value(&or(&[
            f("install_type"),
            f("installType"),
            s("source"),
        ])))
        .to_string();
        let info = f("info");
        return Ok(json!({
            "kind": "git",
            "source_kind": "git",
            "package_id": package_id,
            "url": raw_url,
            "title": if title.is_empty() { raw_url.clone() } else { title },
            "supported_versions": supported_versions,
            "source_origin": source_origin,
            "is_replacement": is_replacement,
            "install_type": if install_type.is_empty() { "source".into() } else { install_type },
            "default_branch": normalize_text(&or(&[f("default_branch"), f("defaultBranch"), f("branch")])),
            "info": if is_dict(&info) { info } else { json!({}) },
        }));
    }

    if !workshop_id.is_empty() {
        return Ok(json!({
            "kind": "workshop",
            "package_id": package_id,
            "workshop_id": workshop_id,
            "url": build_workshop_url(&workshop_id),
            "title": if title.is_empty() { workshop_id.clone() } else { title },
            "supported_versions": supported_versions,
            "source_origin": source_origin,
            "is_replacement": is_replacement,
        }));
    }

    if raw_url.is_empty() {
        return Ok(Value::Null);
    }
    Ok(json!({
        "kind": "url",
        "package_id": package_id,
        "url": raw_url,
        "title": if title.is_empty() { raw_url.clone() } else { title },
        "supported_versions": supported_versions,
        "source_origin": source_origin,
        "is_replacement": is_replacement,
    }))
}

// ---- backend/utils/versioning.py ----

/// `extract_major_game_version`：`re.search(r"(\d+)(?:\.(\d+))?", text)` 取出的 `major[.minor]`。
fn extract_major_game_version(version: &str) -> String {
    let text = py_strip(version);
    let is_digit = |c: char| decimal_value(c).is_some();
    let Some(start) = text.find(is_digit) else {
        return String::new();
    };
    let rest = &text[start..];
    let major_end = rest.find(|c| !is_digit(c)).unwrap_or(rest.len());
    let minor_len = rest[major_end..]
        .strip_prefix('.')
        .map_or(0, |m| m.find(|c| !is_digit(c)).unwrap_or(m.len()));
    let end = if minor_len > 0 {
        major_end + 1 + minor_len
    } else {
        major_end
    };
    rest[..end].to_string()
}

/// `score_version_support(game_version, versions) > 0`。
fn supports_version(current_version: &str, versions: &Value) -> Result<bool, String> {
    let values: Vec<String> = if truthy(versions) {
        py_iter(versions)?
            .iter()
            .map(normalize_text)
            .filter(|v| !v.is_empty())
            .collect()
    } else {
        Vec::new()
    };
    if values.is_empty() {
        return Ok(true);
    }
    let current = extract_major_game_version(current_version);
    Ok(!current.is_empty()
        && values
            .iter()
            .any(|v| extract_major_game_version(v) == current))
}

// ---- backend/load_order/import_check.py ----

struct Candidate {
    package_id: String,
    workshop_id: String,
    name: String,
    path: String,
    store: String,
}

impl Candidate {
    fn to_json(&self) -> Value {
        json!({
            "package_id": self.package_id,
            "workshop_id": self.workshop_id,
            "name": self.name,
            "path": self.path,
            "store": self.store,
        })
    }
}

fn build_workshop_url(workshop_id: &str) -> String {
    if workshop_id.is_empty() {
        String::new()
    } else {
        format!("https://steamcommunity.com/sharedfiles/filedetails/?id={workshop_id}")
    }
}

fn replacement_rule_matches(rule: &Value, game_version: &str) -> Result<bool, String> {
    if !truthy(rule) {
        return Ok(false);
    }
    supports_version(game_version, &get(rule, "new_versions")?)
}

fn build_installed_candidate(m: &Value) -> Result<Candidate, String> {
    let name = or(&[
        get(m, "alias_name")?,
        get(m, "display_name")?,
        get(m, "name")?,
        get(m, "package_id")?,
        s("未知模组"),
    ]);
    Ok(Candidate {
        package_id: normalize_package_id(&get(m, "package_id")?),
        workshop_id: normalize_workshop_id(&get(m, "workshop_id")?)?,
        name: py_strip(&py_str_value(&name)).to_string(),
        path: py_str_or_empty(&get(m, "path")?),
        store: py_str_value(&or(&[get(m, "store")?, s("unknown")])),
    })
}

fn build_candidates(mods: &[Value]) -> Result<Vec<Candidate>, String> {
    mods.iter().map(build_installed_candidate).collect()
}

fn workshop_ids_of(candidates: &[Candidate]) -> HashSet<String> {
    candidates
        .iter()
        .filter(|c| !c.workshop_id.is_empty())
        .map(|c| c.workshop_id.clone())
        .collect()
}

/// `_normalize_package_detail_lookup`。
fn normalize_package_detail_lookup(detail: Value) -> Result<Value, String> {
    let detail = or_empty_dict(detail);
    match &detail {
        Value::Object(map) if is_dict(&detail) => {
            if ["direct", "replacement", "display"]
                .iter()
                .any(|k| map.contains_key(*k))
            {
                return Ok(detail);
            }
            let has_identity = ["workshop_id", "name", "package_id"]
                .iter()
                .any(|k| map.get(*k).is_some_and(truthy));
            let direct = if has_identity {
                detail.clone()
            } else {
                json!({})
            };
            Ok(json!({
                "direct": {"selected": direct},
                "replacement": {"selected": {}},
                "display": {
                    "selected": direct,
                    "selected_from": if has_identity { "direct" } else { "none" },
                },
            }))
        }
        // `in` 對 list／str 可運作，但之後的 `.get` 必定拋出 `AttributeError`。
        Value::Array(_) | Value::String(_) => get(&detail, "direct"),
        other => Err(format!(
            "TypeError: argument of type '{}' is not iterable",
            type_name(other)
        )),
    }
}

fn describe_source(source: &Value) -> Result<String, String> {
    if !truthy(source) {
        return Ok(String::new());
    }
    if get(source, "kind")? == s("workshop") {
        let workshop_id = normalize_workshop_id(&get(source, "workshop_id")?)?;
        return Ok(if workshop_id.is_empty() {
            String::new()
        } else {
            format!("Workshop {workshop_id}")
        });
    }
    Ok(normalize_text(&get(source, "url")?))
}

struct Outcome<'a> {
    status: &'a str,
    import_workshop_id: &'a str,
    import_source_url: &'a str,
    resolved_workshop_id: &'a str,
    resolved_from: &'a str,
    original_source: &'a Value,
    replacement_source: &'a Value,
    target_source: &'a Value,
    target_strategy: &'a str,
    warning: &'a str,
    installed_via_replacement: bool,
}

/// `_build_reason_text`。
fn build_reason_text(o: &Outcome) -> Result<String, String> {
    let mut lines: Vec<String> = Vec::new();
    let headline = match o.status {
        "exact_match" => Some("已和当前环境中的安装项精确匹配。"),
        "package_match" => {
            Some("当前环境存在同包名模组，但导入项没有有效 Workshop ID，无法继续区分具体版本。")
        }
        "replacement" => Some("该导入项对应了已安装模组的替代版本。"),
        "other_version" => Some("当前环境存在同包名模组，但对应的是另一个 Workshop 版本。"),
        "missing" => Some("当前环境未发现该导入项对应的可用安装项。"),
        "unknown" => Some("无法从导入项、本地缓存或外置数据库补全有效的 Workshop 信息。"),
        _ => None,
    };
    lines.extend(headline.map(String::from));
    if o.status == "replacement" && o.installed_via_replacement {
        lines.push("当前环境已经安装了替代版本。".into());
    }
    if !o.import_workshop_id.is_empty() {
        lines.push(format!("导入项 Workshop ID：{}", o.import_workshop_id));
    }
    if !o.import_source_url.is_empty() {
        lines.push(format!("导入项来源 URL：{}", o.import_source_url));
    }
    if !o.resolved_workshop_id.is_empty() && o.resolved_workshop_id != o.import_workshop_id {
        lines.push(format!(
            "补全/替代后的目标 Workshop ID：{}",
            o.resolved_workshop_id
        ));
    }
    if !o.resolved_from.is_empty() && o.resolved_from != "none" {
        lines.push(format!("信息来源：{}", o.resolved_from));
    }
    let original_desc = describe_source(o.original_source)?;
    let replacement_desc = describe_source(o.replacement_source)?;
    let target_desc = describe_source(o.target_source)?;
    if !original_desc.is_empty() {
        lines.push(format!("原版候选：{original_desc}"));
    }
    if !replacement_desc.is_empty() && replacement_desc != original_desc {
        lines.push(format!("替代候选：{replacement_desc}"));
    }
    if !target_desc.is_empty() {
        if o.target_strategy == "replacement_fallback" {
            lines.push(format!(
                "一键操作目标：{target_desc}（原版来源不可用，已回退到替代项）"
            ));
        } else {
            lines.push(format!("一键操作目标：{target_desc}"));
        }
    }
    if !o.warning.is_empty() {
        lines.push(format!("备注：{}", o.warning));
    }
    Ok(lines.join("\n"))
}

/// `_first_install_source`。
fn first_install_source(
    raw_sources: &Value,
    fallback_package_id: &str,
    is_replacement: bool,
) -> Result<Value, String> {
    if !truthy(raw_sources) {
        return Ok(Value::Null);
    }
    for raw in py_iter(raw_sources)? {
        if !is_dict(&raw) {
            continue;
        }
        let origin = py_str_value(&or(&[
            get(&raw, "source_origin")?,
            get(&raw, "sourceOrigin")?,
            s("install_source"),
        ]));
        let replacement = truthy(&get(&raw, "is_replacement")?)
            || truthy(&get(&raw, "isReplacement")?)
            || is_replacement;
        let source = build_install_source(&raw, fallback_package_id, &origin, replacement)?;
        if truthy(&source) {
            return Ok(source);
        }
    }
    Ok(Value::Null)
}

struct Resolved {
    replacement_detail: Value,
    resolved_workshop_id: String,
    resolved_from: &'static str,
    replacement_info: Value,
    original_source: Value,
    replacement_source: Value,
    target_source: Value,
    target_strategy: &'static str,
}

struct ImportEntry<'a> {
    package_id: &'a str,
    name: &'a str,
    workshop_id: &'a str,
    source_url: &'a str,
}

/// `_resolve_package_sources`。
fn resolve_package_sources(
    entry: &ImportEntry,
    package_lookup: &Value,
    install_source_bundle: Value,
    replacement_rule: &Value,
    installed_candidates: &[Candidate],
    game_version: &str,
) -> Result<Resolved, String> {
    let npid = entry.package_id;
    let import_workshop_id_valid = !entry.workshop_id.is_empty();
    let has_url = !entry.source_url.is_empty();
    let selected = |key: &str| -> Result<Value, String> {
        let section = or_empty_dict(get(package_lookup, key)?);
        Ok(or_empty_dict(get(&section, "selected")?))
    };
    let direct_detail = selected("direct")?;
    let replacement_detail = selected("replacement")?;

    let direct_workshop_id = normalize_workshop_id(&get(&direct_detail, "workshop_id")?)?;
    let replacement_workshop_id = normalize_workshop_id(&get(&replacement_detail, "workshop_id")?)?;
    let bundle = or_empty_dict(install_source_bundle);
    let original_install_source = first_install_source(
        &or(&[
            get(&bundle, "original_sources")?,
            get(&bundle, "originalSources")?,
        ]),
        npid,
        false,
    )?;
    let replacement_install_source = first_install_source(
        &or(&[
            get(&bundle, "replacement_sources")?,
            get(&bundle, "replacementSources")?,
        ]),
        npid,
        true,
    )?;

    let import_name = s(entry.name);
    let mut original_source = Value::Null;
    if import_workshop_id_valid || has_url {
        let raw = json!({
            "package_id": npid,
            "workshop_id": entry.workshop_id,
            "url": entry.source_url,
            "name": or(&[import_name.clone(), s(npid)]),
        });
        original_source = build_install_source(&raw, npid, "import", false)?;
    } else if !direct_workshop_id.is_empty() {
        let raw = json!({
            "package_id": npid,
            "workshop_id": direct_workshop_id,
            "name": or(&[get(&direct_detail, "name")?, import_name.clone(), s(npid)]),
            "game_versions": or(&[get(&direct_detail, "game_versions")?, json!([])]),
        });
        original_source = build_install_source(&raw, npid, "external_db", false)?;
    } else if truthy(&original_install_source) {
        original_source = original_install_source;
    }

    let mut replacement_source = Value::Null;
    if !replacement_workshop_id.is_empty() {
        let raw = json!({
            "package_id": or(&[get(&replacement_detail, "package_id")?, s(npid)]),
            "workshop_id": replacement_workshop_id,
            "name": or(&[get(&replacement_detail, "name")?, import_name.clone(), s(npid)]),
            "game_versions": or(&[get(&replacement_detail, "game_versions")?, json!([])]),
        });
        replacement_source = build_install_source(&raw, npid, "replacement", true)?;
    } else if truthy(&replacement_install_source) {
        replacement_source = replacement_install_source;
    }

    let original_source_workshop_id = if truthy(&original_source) {
        normalize_workshop_id(&get(&original_source, "workshop_id")?)?
    } else {
        String::new()
    };

    let mut resolved_workshop_id = String::new();
    let mut resolved_from = "none";
    let mut replacement_info = Value::Null;
    if import_workshop_id_valid {
        resolved_workshop_id = entry.workshop_id.to_string();
        resolved_from = "import";
    } else if has_url && !original_source_workshop_id.is_empty() {
        resolved_workshop_id = original_source_workshop_id;
        resolved_from = "import";
    } else if !direct_workshop_id.is_empty() {
        resolved_workshop_id = direct_workshop_id;
        resolved_from = "external_db";
    } else if !original_source_workshop_id.is_empty() {
        resolved_workshop_id = original_source_workshop_id;
        resolved_from = "install_source";
    } else if !replacement_workshop_id.is_empty() {
        replacement_info = json!({
            "new_workshop_id": replacement_workshop_id,
            "new_name": or(&[get(&replacement_detail, "name")?, import_name.clone(), s(npid)]),
        });
        resolved_workshop_id = replacement_workshop_id;
        resolved_from = "replacement";
    } else if let Some(first) = installed_candidates.first()
        && !first.workshop_id.is_empty()
    {
        resolved_workshop_id = first.workshop_id.clone();
        resolved_from = "installed";
    }

    if !truthy(&replacement_source)
        && truthy(replacement_rule)
        && replacement_rule_matches(replacement_rule, game_version)?
    {
        let raw = json!({
            "package_id": or(&[get(replacement_rule, "new_package_id")?, s(npid)]),
            "workshop_id": get(replacement_rule, "new_workshop_id")?,
            "name": or(&[get(replacement_rule, "new_name")?, import_name, s(npid)]),
            "new_versions": or(&[get(replacement_rule, "new_versions")?, json!([])]),
        });
        replacement_source = build_install_source(&raw, npid, "replacement", true)?;
    }

    let (target_source, target_strategy) = if truthy(&original_source) {
        let strategy = if !import_workshop_id_valid && !has_url {
            "original_preferred"
        } else {
            "import_exact"
        };
        (original_source.clone(), strategy)
    } else if truthy(&replacement_source) {
        (replacement_source.clone(), "replacement_fallback")
    } else {
        (Value::Null, "none")
    };

    Ok(Resolved {
        replacement_detail,
        resolved_workshop_id,
        resolved_from,
        replacement_info,
        original_source,
        replacement_source,
        target_source,
        target_strategy,
    })
}

/// `target_workshop_id` 與 `target_workshop_url`。
fn target_fields(target_source: &Value) -> Result<(String, String), String> {
    if !truthy(target_source) {
        return Ok((String::new(), String::new()));
    }
    let workshop_id = normalize_workshop_id(&get(target_source, "workshop_id")?)?;
    let url = get(target_source, "url")?;
    let url = if truthy(&url) {
        py_str_value(&url)
    } else {
        build_workshop_url(&workshop_id)
    };
    Ok((workshop_id, url))
}

type Index = HashMap<String, Vec<Value>>;

#[allow(clippy::too_many_arguments)]
fn item_json(
    row_key: String,
    origin_kind: &str,
    package_id: &str,
    name: String,
    outcome: &Outcome,
    import_workshop_id_valid: bool,
    replacement_info: Value,
    installed_candidates: &[Candidate],
) -> Result<Value, String> {
    let (target_workshop_id, target_workshop_url) = target_fields(outcome.target_source)?;
    Ok(json!({
        "row_key": row_key,
        "origin_kind": origin_kind,
        "package_id": package_id,
        "name": name,
        "status": outcome.status,
        "import_workshop_id": outcome.import_workshop_id,
        "import_workshop_id_valid": import_workshop_id_valid,
        "import_source_url": outcome.import_source_url,
        "resolved_workshop_id": outcome.resolved_workshop_id,
        "resolved_from": outcome.resolved_from,
        "original_source": outcome.original_source,
        "replacement_source": outcome.replacement_source,
        "target_source": outcome.target_source,
        "target_strategy": outcome.target_strategy,
        "target_workshop_id": target_workshop_id,
        "target_workshop_url": target_workshop_url,
        "warning": outcome.warning,
        "reason_text": build_reason_text(outcome)?,
        "installed_via_replacement": outcome.installed_via_replacement,
        "replacement": replacement_info,
        "installed_candidates": installed_candidates.iter().map(Candidate::to_json).collect::<Vec<_>>(),
    }))
}

/// 原版 `build_import_check_report` 的 Value 版本（輸入輸出形狀與原版 dict 相同）。
pub fn build_import_check_report_value(
    parsed: Value,
    installed_mods: Value,
    details_by_package_id: Option<Value>,
    install_sources_by_package_id: Option<Value>,
    details_by_workshop_id: Option<Value>,
    replacements_by_old_workshop_id: Option<Value>,
    game_version: String,
) -> Result<Value, String> {
    let details_by_package_id = or_empty_dict(details_by_package_id.unwrap_or(Value::Null));
    let install_sources_by_package_id =
        or_empty_dict(install_sources_by_package_id.unwrap_or(Value::Null));
    let details_by_workshop_id = or_empty_dict(details_by_workshop_id.unwrap_or(Value::Null));
    let replacements = or_empty_dict(replacements_by_old_workshop_id.unwrap_or(Value::Null));

    let mut by_package_id: Index = HashMap::new();
    let mut by_workshop_id: Index = HashMap::new();
    let mods = if truthy(&installed_mods) {
        py_iter(&installed_mods)?
    } else {
        Vec::new()
    };
    for m in mods {
        let package_id = normalize_package_id(&get(&m, "package_id")?);
        if !package_id.is_empty() {
            by_package_id.entry(package_id).or_default().push(m.clone());
        }
        let workshop_id = normalize_workshop_id(&get(&m, "workshop_id")?)?;
        if !workshop_id.is_empty() {
            by_workshop_id.entry(workshop_id).or_default().push(m);
        }
    }
    let lookup = |index: &Index, key: &str| index.get(key).cloned().unwrap_or_default();

    let mut items: Vec<Value> = Vec::new();
    // 1. 帶 package_id 的導入項。
    for (index, package_id) in py_iter(&attr(&parsed, "package_ids")?)?.iter().enumerate() {
        let npid = normalize_package_id(package_id);
        if npid.is_empty() {
            continue;
        }
        let field_at = |name: &str| -> Result<String, String> {
            let values = attr(&parsed, name)?;
            if index < py_len(&values)? {
                Ok(py_strip(&py_str_value(&py_index(&values, index)?)).to_string())
            } else {
                Ok(String::new())
            }
        };
        let import_name = field_at("mod_names")?;
        let import_workshop_id = normalize_workshop_id(&s(&field_at("workshop_ids")?))?;
        let import_workshop_id_valid = !import_workshop_id.is_empty();
        let import_source_url = field_at("source_urls")?;

        let mut installed_raw = lookup(&by_package_id, &npid);
        if installed_raw.is_empty() && import_workshop_id_valid {
            installed_raw = lookup(&by_workshop_id, &import_workshop_id);
        }
        let mut installed_candidates = build_candidates(&installed_raw)?;
        let mut installed_workshop_ids = workshop_ids_of(&installed_candidates);

        let package_lookup = normalize_package_detail_lookup(get(&details_by_package_id, &npid)?)?;
        let replacement_rule = if import_workshop_id_valid {
            get(&replacements, &import_workshop_id)?
        } else {
            Value::Null
        };

        let entry = ImportEntry {
            package_id: &npid,
            name: &import_name,
            workshop_id: &import_workshop_id,
            source_url: &import_source_url,
        };
        let bundle = or_empty_dict(get(&install_sources_by_package_id, &npid)?);
        let Resolved {
            replacement_detail,
            mut resolved_workshop_id,
            mut resolved_from,
            mut replacement_info,
            original_source,
            replacement_source,
            target_source,
            target_strategy,
        } = resolve_package_sources(
            &entry,
            &package_lookup,
            bundle,
            &replacement_rule,
            &installed_candidates,
            &game_version,
        )?;

        if installed_raw.is_empty() && !resolved_workshop_id.is_empty() {
            installed_raw = lookup(&by_workshop_id, &resolved_workshop_id);
            installed_candidates = build_candidates(&installed_raw)?;
            installed_workshop_ids = workshop_ids_of(&installed_candidates);
        }

        let mut installed_via_replacement = false;
        let mut warning = "";
        let mut status;
        if !installed_candidates.is_empty() {
            if import_workshop_id_valid {
                if installed_workshop_ids.contains(&import_workshop_id) {
                    status = "exact_match";
                    if !installed_candidates.iter().any(|c| c.package_id == npid) {
                        warning = "已通过 Workshop ID 对应了已安装项，但包名与导入记录不一致";
                    }
                } else if installed_workshop_ids.is_empty() {
                    status = "package_match";
                } else {
                    let mut replacement_match = false;
                    if truthy(&replacement_rule)
                        && replacement_rule_matches(&replacement_rule, &game_version)?
                    {
                        let new_workshop_id =
                            normalize_workshop_id(&get(&replacement_rule, "new_workshop_id")?)?;
                        replacement_info = json!({
                            "new_workshop_id": new_workshop_id,
                            "new_name": get(&replacement_rule, "new_name")?,
                        });
                        if installed_workshop_ids.contains(&new_workshop_id) {
                            replacement_match = true;
                            resolved_workshop_id = new_workshop_id;
                            resolved_from = "replacement";
                        }
                    } else {
                        let new_workshop_id =
                            normalize_workshop_id(&get(&replacement_detail, "workshop_id")?)?;
                        if installed_workshop_ids.contains(&new_workshop_id) {
                            replacement_match = true;
                            replacement_info = json!({
                                "new_workshop_id": new_workshop_id,
                                "new_name": or(&[
                                    get(&replacement_detail, "name")?,
                                    s(&import_name),
                                    s(&npid),
                                ]),
                            });
                            resolved_workshop_id = new_workshop_id;
                            resolved_from = "replacement";
                        }
                    }
                    if replacement_match {
                        status = "replacement";
                        installed_via_replacement = true;
                        warning = "当前环境安装的是替代版本";
                    } else {
                        status = "other_version";
                        warning = "当前环境存在同包名但不同工坊版本";
                    }
                }
            } else if resolved_from == "replacement"
                && installed_workshop_ids.contains(&resolved_workshop_id)
            {
                status = "replacement";
                installed_via_replacement = true;
                warning = "当前环境安装的是替代版本";
            } else {
                status = "package_match";
            }
        } else if let Some(mods) = by_workshop_id
            .get(&resolved_workshop_id)
            .filter(|_| !resolved_workshop_id.is_empty())
        {
            installed_candidates = build_candidates(mods)?;
            if resolved_from == "replacement" {
                status = "replacement";
                installed_via_replacement = true;
                warning = "当前环境安装的是替代版本";
            } else {
                status = "exact_match";
                warning = "已通过补全后的 Workshop ID 对应到了安装项";
            }
        } else if truthy(&target_source) {
            status = "missing";
        } else {
            status = "unknown";
            warning = "无法查找到对应 Workshop ID，无法进行订阅或下载";
        }

        if status == "missing" && npid.contains("ludeon.rimworld") {
            status = "unknown";
            warning = "官方核心包不参与缺失下载判定";
        }

        // `_fallback_package_label` 對非空包名必有值，後續的備援名稱不會用到。
        let display_name = if import_name.is_empty() {
            format!("<{npid}>")
        } else {
            import_name.clone()
        };
        let outcome = Outcome {
            status,
            import_workshop_id: &import_workshop_id,
            import_source_url: &import_source_url,
            resolved_workshop_id: &resolved_workshop_id,
            resolved_from,
            original_source: &original_source,
            replacement_source: &replacement_source,
            target_source: &target_source,
            target_strategy,
            warning,
            installed_via_replacement,
        };
        items.push(item_json(
            npid.clone(),
            "package",
            &npid,
            display_name,
            &outcome,
            import_workshop_id_valid,
            replacement_info,
            &installed_candidates,
        )?);
    }

    // 2. 只有 workshop_id、沒有 package_id 的導入項。
    let package_count = py_len(&attr(&parsed, "package_ids")?)?;
    let loose = py_slice_from(&attr(&parsed, "workshop_ids")?, package_count)?;
    for workshop_id in py_iter(&loose)? {
        let nwid = normalize_workshop_id(&workshop_id)?;
        if nwid.is_empty() {
            continue;
        }
        let mut installed_candidates = build_candidates(&lookup(&by_workshop_id, &nwid))?;
        let detail = or_empty_dict(get(&details_by_workshop_id, &nwid)?);
        let replacement_rule = get(&replacements, &nwid)?;
        let mut resolved_workshop_id = nwid.clone();
        let mut resolved_from = "import";
        let mut replacement_info = Value::Null;
        let detail_package_id = get(&detail, "package_id")?;
        let detail_name = get(&detail, "name")?;
        let package_id = normalize_package_id(&detail_package_id);
        let original_source = build_install_source(
            &json!({
                "package_id": or(&[detail_package_id, s("")]),
                "workshop_id": nwid,
                "name": or(&[detail_name.clone(), s(&nwid)]),
            }),
            &package_id,
            "import",
            false,
        )?;
        let mut replacement_source = Value::Null;
        let mut target_source = original_source.clone();
        let mut target_strategy = "import_exact";

        let mut installed_via_replacement = false;
        let mut status = "exact_match";
        let mut warning = "";
        if installed_candidates.is_empty() {
            status = "missing";
            warning = "仅提供了 Workshop ID，当前环境未发现对应安装项";
            if truthy(&replacement_rule)
                && replacement_rule_matches(&replacement_rule, &game_version)?
            {
                let new_workshop_id =
                    normalize_workshop_id(&get(&replacement_rule, "new_workshop_id")?)?;
                let installed = by_workshop_id
                    .get(&new_workshop_id)
                    .filter(|_| !new_workshop_id.is_empty());
                if let Some(mods) = installed {
                    installed_candidates = build_candidates(mods)?;
                    installed_via_replacement = true;
                    warning = "当前环境安装的是替代版本";
                } else if !new_workshop_id.is_empty() {
                    replacement_source = build_install_source(
                        &json!({
                            "package_id": or(&[get(&replacement_rule, "new_package_id")?, s(&package_id)]),
                            "workshop_id": new_workshop_id,
                            "name": or(&[get(&replacement_rule, "new_name")?, detail_name.clone(), s(&nwid)]),
                            "new_versions": or(&[get(&replacement_rule, "new_versions")?, json!([])]),
                        }),
                        &package_id,
                        "replacement",
                        true,
                    )?;
                    warning = "该工坊项目已有替代版本";
                }
                if !new_workshop_id.is_empty() {
                    status = "replacement";
                    replacement_info = json!({
                        "new_workshop_id": new_workshop_id,
                        "new_name": get(&replacement_rule, "new_name")?,
                    });
                    resolved_workshop_id = new_workshop_id;
                    resolved_from = "replacement";
                }
            }
        }

        if status == "replacement" && truthy(&replacement_source) && !installed_via_replacement {
            target_source = replacement_source.clone();
            target_strategy = "replacement_suggestion";
        }

        let display_name = if !package_id.is_empty() {
            format!("<{package_id}>")
        } else {
            match normalize_text(&detail_name) {
                name if !name.is_empty() => name,
                _ => match installed_candidates.first() {
                    Some(c) if !c.name.is_empty() => c.name.clone(),
                    _ => format!("<未知包名>({nwid})"),
                },
            }
        };
        let outcome = Outcome {
            status,
            import_workshop_id: &nwid,
            import_source_url: "",
            resolved_workshop_id: &resolved_workshop_id,
            resolved_from,
            original_source: &original_source,
            replacement_source: &replacement_source,
            target_source: &target_source,
            target_strategy,
            warning,
            installed_via_replacement,
        };
        items.push(item_json(
            format!("wid:{nwid}"),
            "workshop_only",
            &package_id,
            display_name,
            &outcome,
            true,
            replacement_info,
            &installed_candidates,
        )?);
    }

    let mut summary = Map::new();
    for key in [
        "exact_match",
        "package_match",
        "replacement",
        "other_version",
        "missing",
        "unknown",
    ] {
        let count = items.iter().filter(|i| i["status"] == key).count();
        summary.insert(key.into(), json!(count));
    }
    Ok(json!({"summary": summary, "items": items}))
}

// ---- 有型別的介面 ----

/// 目前環境可見的已安裝 Mod（報告比對所需的最少欄位）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstalledModRef {
    pub package_id: String,
    pub workshop_id: String,
    pub name: String,
    pub path: String,
    pub store: String,
}

/// 報告中的候選安裝項。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImportCheckInstalledCandidate {
    pub package_id: String,
    pub workshop_id: String,
    pub name: String,
    pub path: String,
    pub store: String,
}

/// 單條匯入項的比對結果；`status` 為 `exact_match`／`package_match`／`replacement`／
/// `other_version`／`missing`／`unknown`。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ImportCheckItem {
    pub row_key: String,
    pub origin_kind: String,
    pub package_id: String,
    pub name: String,
    pub status: String,
    pub import_workshop_id: String,
    pub import_workshop_id_valid: bool,
    pub import_source_url: String,
    pub resolved_workshop_id: String,
    pub resolved_from: String,
    pub original_source: Option<Value>,
    pub replacement_source: Option<Value>,
    pub target_source: Option<Value>,
    pub target_strategy: String,
    pub target_workshop_id: String,
    pub target_workshop_url: String,
    pub warning: String,
    pub reason_text: String,
    pub installed_via_replacement: bool,
    pub replacement: Option<Value>,
    pub installed_candidates: Vec<ImportCheckInstalledCandidate>,
}

/// 匯入檢查報告；`summary` 依狀態計數。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ImportCheckReport {
    pub summary: indexmap::IndexMap<String, i64>,
    pub items: Vec<ImportCheckItem>,
}

/// 補全資料（皆可為空：工坊資料集尚未同步時只依已安裝 Mod 比對）。
#[derive(Debug, Clone, Default)]
pub struct ImportCheckLookups {
    pub details_by_package_id: Map<String, Value>,
    pub install_sources_by_package_id: Map<String, Value>,
    pub details_by_workshop_id: Map<String, Value>,
    pub replacements_by_old_workshop_id: Map<String, Value>,
}

/// 建立匯入檢查報告。
pub fn build_import_check_report(
    parsed: &ParsedLoadOrderData,
    installed_mods: &[InstalledModRef],
    lookups: &ImportCheckLookups,
    game_version: &str,
) -> Result<ImportCheckReport, String> {
    let parsed_value = json!({
        "$object": "ParsedLoadOrderData",
        "attrs": {
            "list_name": parsed.list_name,
            "package_ids": parsed.package_ids,
            "package_tokens": parsed.package_tokens,
            "mod_names": parsed.mod_names,
            "workshop_ids": parsed.workshop_ids,
            "source_urls": parsed.source_urls,
        },
    });
    let installed = serde_json::to_value(installed_mods).map_err(|e| e.to_string())?;
    let report = build_import_check_report_value(
        parsed_value,
        installed,
        Some(Value::Object(lookups.details_by_package_id.clone())),
        Some(Value::Object(lookups.install_sources_by_package_id.clone())),
        Some(Value::Object(lookups.details_by_workshop_id.clone())),
        Some(Value::Object(
            lookups.replacements_by_old_workshop_id.clone(),
        )),
        game_version.to_string(),
    )?;
    serde_json::from_value(report).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load_order::LoadOrderFormat;

    fn installed(package_id: &str, workshop_id: &str, name: &str) -> InstalledModRef {
        InstalledModRef {
            package_id: package_id.into(),
            workshop_id: workshop_id.into(),
            name: name.into(),
            path: format!("/m/{package_id}"),
            store: "steam".into(),
        }
    }

    /// 預期值取自原版 `build_import_check_report` 的實際輸出。
    #[test]
    fn typed_report_matches_original() {
        let parsed = ParsedLoadOrderData {
            format: LoadOrderFormat::ShareCode,
            list_name: "L".into(),
            game_version: String::new(),
            package_ids: vec!["A.B".into(), "c.d".into(), "e.f".into()],
            package_tokens: Vec::new(),
            mod_names: vec!["AB".into(), "CD".into(), "EF".into()],
            workshop_ids: vec!["123".into(), String::new(), "999".into()],
            source_urls: Vec::new(),
        };
        let mods = [installed("a.b", "123", "AB"), installed("e.f", "555", "EF")];
        let report =
            build_import_check_report(&parsed, &mods, &ImportCheckLookups::default(), "1.5")
                .unwrap();
        let statuses: Vec<(&str, &str)> = report
            .items
            .iter()
            .map(|i| (i.package_id.as_str(), i.status.as_str()))
            .collect();
        assert_eq!(
            statuses,
            [
                ("a.b", "exact_match"),
                ("c.d", "unknown"),
                ("e.f", "other_version")
            ]
        );
        assert_eq!(report.summary["exact_match"], 1);
        assert_eq!(report.summary["other_version"], 1);
        assert_eq!(report.summary["unknown"], 1);
        assert_eq!(
            report.items[2].reason_text,
            "当前环境存在同包名模组，但对应的是另一个 Workshop 版本。\n导入项 Workshop ID：999\n信息来源：import\n备注：当前环境存在同包名但不同工坊版本"
        );
        assert_eq!(report.items[0].installed_candidates[0].path, "/m/a.b");
    }
}
