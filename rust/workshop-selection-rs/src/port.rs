//! `backend/database/workshop_selection.py` 的 Rust 移植（含其依賴的
//! `backend/utils/tools.py` 正規化函式與 `backend/utils/versioning.py::version_preference_key`）。
//!
//! 只改 `src/port.rs`；改簽名後執行 `rust-anything refresh`，再以 `rust-anything diff` 對照錄製結果。

#![forbid(unsafe_code)]

use serde_json::{Value, json};
use std::cmp::Ordering;
use std::collections::BTreeSet;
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

fn s(text: &str) -> Value {
    Value::String(text.to_string())
}

/// Python `list(value or [])`（`json.loads` 可產生的型別）。
fn py_list(v: &Value) -> Result<Vec<Value>, String> {
    match v {
        _ if !truthy(v) => Ok(Vec::new()),
        Value::Array(items) => Ok(items.clone()),
        Value::String(text) => Ok(text.chars().map(|c| Value::String(c.into())).collect()),
        Value::Object(map) if is_dict(v) => Ok(map.keys().map(|k| s(k)).collect()),
        _ => Err(format!(
            "TypeError: '{}' object is not iterable",
            type_name(v)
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

/// Python 任意精度的非負整數：以（去除前導零的位數, ASCII 數字字串）比較大小。
type BigNat = (usize, String);

fn big_nat(digits: &str) -> BigNat {
    let ascii: String = digits
        .chars()
        .filter_map(decimal_value)
        .map(|d| char::from(b'0' + d as u8))
        .collect();
    let trimmed = ascii.trim_start_matches('0').to_string();
    (trimmed.len(), trimmed)
}

fn nat_json((_, digits): &BigNat) -> Value {
    match digits.parse::<i64>() {
        Ok(n) => json!(n),
        Err(_) if digits.is_empty() => json!(0),
        Err(_) => json!({"$int": digits}),
    }
}

/// Python 任意精度整數（`int()` 的結果），只用於比較大小。
#[derive(PartialEq, Eq)]
struct PyInt {
    negative: bool,
    magnitude: BigNat,
}

impl PyInt {
    fn from_digits(negative: bool, digits: &str) -> Self {
        let magnitude = big_nat(digits);
        PyInt {
            negative: negative && magnitude.0 > 0,
            magnitude,
        }
    }
}

impl Ord for PyInt {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.negative, other.negative) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => self.magnitude.cmp(&other.magnitude),
            (true, true) => other.magnitude.cmp(&self.magnitude),
        }
    }
}

impl PartialOrd for PyInt {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Python `int(value)`。
fn py_int(v: &Value) -> Result<PyInt, String> {
    let invalid = |text: &str| {
        format!(
            "ValueError: invalid literal for int() with base 10: {}",
            py_repr_str(text)
        )
    };
    match v {
        Value::Bool(b) => Ok(PyInt::from_digits(false, if *b { "1" } else { "0" })),
        Value::Number(n) if !n.is_f64() => {
            let text = n.to_string();
            Ok(match text.strip_prefix('-') {
                Some(rest) => PyInt::from_digits(true, rest),
                None => PyInt::from_digits(false, &text),
            })
        }
        Value::Number(n) => {
            let f = n.as_f64().unwrap_or(f64::NAN);
            if f.is_nan() {
                return Err("ValueError: cannot convert float NaN to integer".into());
            }
            if f.is_infinite() {
                return Err("OverflowError: cannot convert float infinity to integer".into());
            }
            let text = format!("{:.0}", f.trunc().abs());
            Ok(PyInt::from_digits(f < 0.0, &text))
        }
        Value::String(text) => {
            let body = py_strip(text);
            let (negative, digits) = match body.chars().next() {
                Some('-') => (true, &body[1..]),
                Some('+') => (false, &body[1..]),
                _ => (false, body),
            };
            let well_formed = !digits.is_empty()
                && !digits.starts_with('_')
                && !digits.ends_with('_')
                && !digits.contains("__")
                && digits
                    .chars()
                    .all(|c| c == '_' || decimal_value(c).is_some());
            if !well_formed {
                return Err(invalid(text));
            }
            Ok(PyInt::from_digits(negative, digits))
        }
        _ => match big_int(v) {
            Some(text) => Ok(match text.strip_prefix('-') {
                Some(rest) => PyInt::from_digits(true, rest),
                None => PyInt::from_digits(false, text),
            }),
            None => Err(format!(
                "TypeError: int() argument must be a string, a bytes-like object or a real number, not '{}'",
                type_name(v)
            )),
        },
    }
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

/// `_version_tuple`；`None` 代表原版的 `(-1, -1)`。主版本號只含 `\d`，`isdigit()` 必為真。
fn version_tuple(version: &str) -> Option<(BigNat, BigNat)> {
    let major = extract_major_game_version(version);
    let mut parts = major.split('.');
    let head = big_nat(parts.next().filter(|p| !p.is_empty())?);
    Some((head, parts.next().map_or((0, String::new()), big_nat)))
}

/// `version_preference_key` 的結果：（tier, 最高版本, 版本數）；最高版本 `None` 為 `(-1, -1)`。
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct VersionKey {
    tier: u8,
    max: Option<(BigNat, BigNat)>,
    count: usize,
}

impl VersionKey {
    fn json_items(&self) -> Vec<Value> {
        match &self.max {
            Some((head, tail)) => vec![
                json!(self.tier),
                nat_json(head),
                nat_json(tail),
                json!(self.count),
            ],
            None => vec![json!(self.tier), json!(-1), json!(-1), json!(self.count)],
        }
    }
}

fn version_preference_key(current_version: &str, versions: &Value) -> Result<VersionKey, String> {
    let unique: BTreeSet<_> = py_list(versions)?
        .iter()
        .filter_map(|v| version_tuple(&normalize_text(v)))
        .collect();
    let Some(max) = unique.last().cloned() else {
        return Ok(VersionKey {
            tier: 1,
            max: None,
            count: 0,
        });
    };
    let current = version_tuple(current_version);
    let tier = match &current {
        Some(c) if unique.contains(c) => 3,
        Some(c) if &max > c => 2,
        _ => 0,
    };
    Ok(VersionKey {
        tier,
        max: Some(max),
        count: unique.len(),
    })
}

// ---- backend/database/workshop_selection.py ----

const WORKSHOP_ID_MIN_LENGTH: usize = 7;
const WORKSHOP_ID_MAX_LENGTH: usize = 20;

/// `normalize_workshop_id(digits_only=True, min_length=7, max_length=20)`。
fn normalize_cached(v: &Value) -> Result<String, String> {
    let value = normalize_text(v);
    if !py_isdigit(&value) || value == "0" {
        return Ok(String::new());
    }
    // `int(value) == 0`：非十進位的數字字元會讓 `int()` 拋出 `ValueError`。
    if py_int(&s(&value))?.magnitude.0 == 0 {
        return Ok(String::new());
    }
    let len = value.chars().count();
    if !(WORKSHOP_ID_MIN_LENGTH..=WORKSHOP_ID_MAX_LENGTH).contains(&len) {
        return Ok(String::new());
    }
    Ok(value)
}

/// Port of `normalize_cached_workshop_id` (`backend/database/workshop_selection.py:14`).
pub fn normalize_cached_workshop_id(workshop_id: Value) -> Result<String, String> {
    normalize_cached(&workshop_id)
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

fn extract_from_url(v: &Value) -> Result<String, String> {
    let text = normalize_text(v);
    if text.is_empty() {
        return Ok(text);
    }
    if py_isdigit(&text) {
        return normalize_cached(&s(&text));
    }
    match search_id_param(&text) {
        Some(digits) => normalize_cached(&s(&digits)),
        None => Ok(String::new()),
    }
}

/// Port of `extract_workshop_id_from_url` (`backend/database/workshop_selection.py:30`).
pub fn extract_workshop_id_from_url(value: Value) -> Result<String, String> {
    extract_from_url(&value)
}

fn workshop_url(workshop_id: &str) -> String {
    format!("https://steamcommunity.com/sharedfiles/filedetails/?id={workshop_id}")
}

/// `build_install_source`；`None` 以 `Value::Null` 表示。
fn install_source(
    raw: &Value,
    fallback_package_id: &Value,
    source_origin: &Value,
    is_replacement: bool,
) -> Result<Value, String> {
    let raw = if truthy(raw) { raw.clone() } else { json!({}) };
    let f = |key: &str| get(&raw, key);
    let package_id = normalize_package_id(&or(&[f("package_id")?, fallback_package_id.clone()]));
    let workshop_value = match or(&[f("workshop_id")?, f("new_workshop_id")?]) {
        v if truthy(&v) => v,
        _ => s(&extract_from_url(&f("url")?)?),
    };
    let workshop_id = normalize_cached(&workshop_value)?;
    let raw_url = normalize_text(&f("url")?);
    let supported_versions = py_list(&or(&[
        f("game_versions")?,
        f("supported_versions")?,
        f("new_versions")?,
    ]))?;
    let title_value = or(&[
        f("title")?,
        f("name")?,
        f("new_name")?,
        s(&package_id),
        s(&workshop_id),
        s(&raw_url),
    ]);
    let title = py_strip(&py_str_value(&title_value)).to_string();
    let source_kind =
        normalize_text(&or(&[f("source_kind")?, f("sourceKind")?, f("kind")?])).to_lowercase();

    if source_kind == "git" {
        if raw_url.is_empty() {
            return Ok(Value::Null);
        }
        let install_type = py_strip(&py_str_value(&or(&[
            f("install_type")?,
            f("installType")?,
            s("source"),
        ])))
        .to_string();
        let info = f("info")?;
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
            "default_branch": normalize_text(&or(&[f("default_branch")?, f("defaultBranch")?, f("branch")?])),
            "info": if is_dict(&info) { info } else { json!({}) },
        }));
    }

    if !workshop_id.is_empty() {
        return Ok(json!({
            "kind": "workshop",
            "package_id": package_id,
            "workshop_id": workshop_id,
            "url": workshop_url(&workshop_id),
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

/// Port of `build_install_source` (`backend/database/workshop_selection.py:131`).
pub fn build_install_source(
    raw: Option<Value>,
    fallback_package_id: Option<String>,
    source_origin: Option<String>,
    is_replacement: Option<bool>,
) -> Result<Option<Value>, String> {
    // 省略的參數取原版預設值。
    let source = install_source(
        &raw.unwrap_or(Value::Null),
        &s(&fallback_package_id.unwrap_or_default()),
        &s(&source_origin.unwrap_or_else(|| "unknown".into())),
        is_replacement.unwrap_or(false),
    )?;
    Ok((!source.is_null()).then_some(source))
}

/// Python dict 依鍵覆寫：既有鍵保留原位置。
fn upsert<T>(entries: &mut Vec<(String, T)>, key: String, value: T) {
    match entries.iter_mut().find(|(k, _)| *k == key) {
        Some(entry) => entry.1 = value,
        None => entries.push((key, value)),
    }
}

/// Port of `dedupe_install_sources` (`backend/database/workshop_selection.py:188`).
pub fn dedupe_install_sources(sources: Value) -> Result<Vec<Value>, String> {
    let mut by_key: Vec<(String, Value)> = Vec::new();
    for source in py_list(&sources)? {
        let (fallback, origin, replacement) = if is_dict(&source) {
            let fallback = source.get("package_id").cloned().unwrap_or(s(""));
            let origin = py_str_value(&or(&[
                get(&source, "source_origin")?,
                get(&source, "sourceOrigin")?,
                s("unknown"),
            ]));
            (fallback, origin, truthy(&get(&source, "is_replacement")?))
        } else {
            (s(""), "unknown".to_string(), false)
        };
        let normalized = install_source(&source, &fallback, &s(&origin), replacement)?;
        if normalized.is_null() {
            continue;
        }
        let key = match normalized["kind"].as_str() {
            Some("workshop") => format!("workshop:{}", py_str_value(&normalized["workshop_id"])),
            Some("git") => format!("git:{}", py_str_value(&normalized["url"])),
            _ => format!("url:{}", py_str_value(&normalized["url"])),
        };
        upsert(&mut by_key, key, normalized);
    }
    Ok(by_key.into_iter().map(|(_, v)| v).collect())
}

/// Port of `install_source_sort_key` (`backend/database/workshop_selection.py:209`).
pub fn install_source_sort_key(
    current_game_version: String,
    source: Value,
) -> Result<Value, String> {
    let versions =
        version_preference_key(&current_game_version, &get(&source, "supported_versions")?)?;
    let is_workshop = get(&source, "kind")? == s("workshop");
    let origin = get(&source, "source_origin")?;
    if origin.is_array() || is_dict(&origin) {
        return Err(format!(
            "TypeError: unhashable type: '{}'",
            type_name(&origin)
        ));
    }
    let preferred_origin = ["asset", "import", "runtime"]
        .iter()
        .any(|o| origin.as_str() == Some(o));
    let tie_breaker = or(&[get(&source, "workshop_id")?, get(&source, "url")?, s("")]);
    let mut items = versions.json_items();
    items.extend([
        json!(u8::from(is_workshop)),
        json!(u8::from(preferred_origin)),
        tie_breaker,
    ]);
    Ok(json!({"$tuple": items}))
}

/// 內部候選結構（`_build_meta_candidate`／`_build_replacement_candidate` 的結果）。
struct Candidate {
    workshop_id: String,
    package_id: String,
    name: Value,
    author: Value,
    preview_url: Value,
    time_updated: PyInt,
    game_versions: Vec<Value>,
    is_replacement_derived: bool,
    selection_reason: &'static str,
}

fn build_meta_candidate(meta: &Value) -> Result<Option<Candidate>, String> {
    let workshop_id = normalize_cached(&get(meta, "workshop_id")?)?;
    if workshop_id.is_empty() {
        return Ok(None);
    }
    Ok(Some(Candidate {
        workshop_id,
        package_id: normalize_package_id(&get(meta, "package_id")?),
        name: or(&[get(meta, "title")?, get(meta, "name")?, s("")]),
        author: get(meta, "author")?,
        preview_url: get(meta, "preview_url")?,
        time_updated: py_int(&or(&[get(meta, "time_updated")?, json!(0)]))?,
        game_versions: py_list(&get(meta, "game_versions")?)?,
        is_replacement_derived: false,
        selection_reason: "meta",
    }))
}

fn build_replacement_candidate(
    package_id: &str,
    replacement: &Value,
    replacement_meta: &Value,
) -> Result<Option<Candidate>, String> {
    let workshop_id = normalize_cached(&get(replacement, "new_workshop_id")?)?;
    if workshop_id.is_empty() {
        return Ok(None);
    }
    if truthy(replacement_meta) {
        let m = |key: &str| get(replacement_meta, key);
        let r = |key: &str| get(replacement, key);
        return Ok(Some(Candidate {
            workshop_id,
            package_id: normalize_package_id(&or(&[
                m("package_id")?,
                r("new_package_id")?,
                s(package_id),
            ])),
            name: or(&[m("title")?, m("name")?, r("new_name")?, s("")]),
            author: m("author")?,
            preview_url: m("preview_url")?,
            time_updated: py_int(&or(&[m("time_updated")?, json!(0)]))?,
            game_versions: py_list(&or(&[m("game_versions")?, r("new_versions")?]))?,
            is_replacement_derived: true,
            selection_reason: "replacement_meta",
        }));
    }
    Ok(Some(Candidate {
        workshop_id,
        package_id: normalize_package_id(&or(&[
            get(replacement, "new_package_id")?,
            s(package_id),
        ])),
        name: or(&[get(replacement, "new_name")?, s("")]),
        author: s(""),
        preview_url: s(""),
        time_updated: PyInt::from_digits(false, "0"),
        game_versions: py_list(&get(replacement, "new_versions")?)?,
        is_replacement_derived: true,
        selection_reason: "replacement_rule",
    }))
}

/// `_serialize_candidate`。
fn serialize_candidate(package_id: &str, c: &Candidate, candidate_count: usize) -> Value {
    let id = if c.package_id.is_empty() {
        package_id
    } else {
        &c.package_id
    };
    json!({
        "package_id": id,
        "package_id_raw": id,
        "workshop_id": c.workshop_id,
        "url": workshop_url(&c.workshop_id),
        "name": or(&[c.name.clone(), s(package_id)]),
        "author": if truthy(&c.author) { vec![c.author.clone()] } else { Vec::new() },
        "preview_url": c.preview_url,
        "game_versions": c.game_versions,
        "is_replacement_derived": c.is_replacement_derived,
        "selection_reason": c.selection_reason,
        "candidate_count": candidate_count,
    })
}

/// `_candidate_sort_key` 的比較：版本、更新時間、有無作者、workshop_id。
fn compare_candidates(a: &Candidate, b: &Candidate, current: &str) -> Result<Ordering, String> {
    let versions =
        |c: &Candidate| version_preference_key(current, &Value::Array(c.game_versions.clone()));
    Ok(versions(a)?
        .cmp(&versions(b)?)
        .then_with(|| a.time_updated.cmp(&b.time_updated))
        .then_with(|| truthy(&a.author).cmp(&truthy(&b.author)))
        .then_with(|| a.workshop_id.cmp(&b.workshop_id)))
}

/// `_select_best_candidate`：Python `max()` 在並列時保留最先出現者。
fn select_best<'a>(
    pool: &'a [(String, Candidate)],
    current: &str,
) -> Result<Option<&'a Candidate>, String> {
    let mut best: Option<&Candidate> = None;
    for (_, candidate) in pool {
        best = match best {
            Some(b) if compare_candidates(candidate, b, current)? != Ordering::Greater => Some(b),
            _ => Some(candidate),
        };
    }
    Ok(best)
}

fn detail_lookup(
    package_id: &str,
    meta_candidates: &Value,
    replacement_candidates: &Value,
    replacement_meta_map: &Value,
    current_game_version: &str,
) -> Result<Value, String> {
    let npid = normalize_package_id(&s(package_id));
    let meta_map = if truthy(replacement_meta_map) {
        replacement_meta_map.clone()
    } else {
        json!({})
    };

    let mut replacement_pool: Vec<(String, Candidate)> = Vec::new();
    for replacement in py_list(replacement_candidates)? {
        // Python 先取 `replacement_meta_map.get` 屬性，再計算參數。
        get(&meta_map, "")?;
        let key = normalize_cached(&get(&replacement, "new_workshop_id")?)?;
        let replacement_meta = get(&meta_map, &key)?;
        if let Some(candidate) =
            build_replacement_candidate(&npid, &replacement, &replacement_meta)?
        {
            upsert(
                &mut replacement_pool,
                candidate.workshop_id.clone(),
                candidate,
            );
        }
    }

    let mut direct_pool: Vec<(String, Candidate)> = Vec::new();
    for meta in py_list(meta_candidates)? {
        let Some(candidate) = build_meta_candidate(&meta)? else {
            continue;
        };
        if replacement_pool
            .iter()
            .any(|(k, _)| *k == candidate.workshop_id)
        {
            continue;
        }
        upsert(&mut direct_pool, candidate.workshop_id.clone(), candidate);
    }

    let serialize_all = |pool: &[(String, Candidate)]| -> Vec<Value> {
        pool.iter()
            .map(|(_, c)| serialize_candidate(&npid, c, pool.len()))
            .collect()
    };
    let direct_selected = select_best(&direct_pool, current_game_version)?
        .map(|c| serialize_candidate(&npid, c, direct_pool.len()));
    let replacement_selected = select_best(&replacement_pool, current_game_version)?
        .map(|c| serialize_candidate(&npid, c, replacement_pool.len()));

    let selected_from = match (&replacement_selected, &direct_selected) {
        (Some(_), _) => "replacement",
        (None, Some(_)) => "direct",
        (None, None) => "none",
    };
    let display_selected = replacement_selected.clone().or(direct_selected.clone());

    Ok(json!({
        "package_id": npid,
        "direct": {
            "candidates": serialize_all(&direct_pool),
            "selected": direct_selected,
        },
        "replacement": {
            "candidates": serialize_all(&replacement_pool),
            "selected": replacement_selected,
        },
        "display": {
            "selected": display_selected,
            "selected_from": selected_from,
        },
    }))
}

/// Port of `select_best_workshop_detail_for_package` (`backend/database/workshop_selection.py:227`).
pub fn select_best_workshop_detail_for_package(
    package_id: String,
    meta_candidates: Option<Value>,
    replacement_candidates: Option<Value>,
    replacement_meta_map: Option<Value>,
    current_game_version: String,
) -> Result<Option<Value>, String> {
    let lookup = detail_lookup(
        &package_id,
        &meta_candidates.unwrap_or(Value::Null),
        &replacement_candidates.unwrap_or(Value::Null),
        &replacement_meta_map.unwrap_or(Value::Null),
        &current_game_version,
    )?;
    let selected = lookup["display"]["selected"].clone();
    Ok((!selected.is_null()).then_some(selected))
}

/// Port of `build_workshop_detail_lookup` (`backend/database/workshop_selection.py:244`).
pub fn build_workshop_detail_lookup(
    package_id: String,
    meta_candidates: Option<Value>,
    replacement_candidates: Option<Value>,
    replacement_meta_map: Option<Value>,
    current_game_version: String,
) -> Result<Value, String> {
    detail_lookup(
        &package_id,
        &meta_candidates.unwrap_or(Value::Null),
        &replacement_candidates.unwrap_or(Value::Null),
        &replacement_meta_map.unwrap_or(Value::Null),
        &current_game_version,
    )
}
