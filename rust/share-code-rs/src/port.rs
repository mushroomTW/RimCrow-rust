//! `backend/load_order/share_code.py` 的 Rust 移植。
//!
//! 依原版語意逐一移植：CPython 的 `str()`／`repr()`、`str.split()`／`strip()` 空白集合、
//! `base64.urlsafe_b64decode` 寬鬆解碼與 `zlib`／`json` 的錯誤型別都必須一致。

#![forbid(unsafe_code)]

use std::io::{Read, Write};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use serde_json::{Value, json};
use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};

const SHARE_CODE_PREFIX: &str = "RC-";
const LEGACY_SHARE_CODE_PREFIX: &str = "RMM1-";

fn value_error(message: &str) -> String {
    format!("ValueError: {message}")
}

/// Python `str.isspace`：比 Rust 的 White_Space 多出 U+001C..U+001F。
fn py_isspace(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

fn py_strip(s: &str) -> &str {
    s.trim_matches(py_isspace)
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

/// Python 3.11 中 `isdigit()` 為真、但 `int()` 不接受的字元（Numeric_Type=Digit，如 ²、⁰）。
/// 以「起點, 終點」成對排列的閉區間。
const DIGIT_ONLY: [u32; 40] = [
    0xb2, 0xb3, 0xb9, 0xb9, 0x1369, 0x1371, 0x19da, 0x19da, 0x2070, 0x2070, 0x2074, 0x2079, 0x2080,
    0x2089, 0x2460, 0x2468, 0x2474, 0x247c, 0x2488, 0x2490, 0x24ea, 0x24ea, 0x24f5, 0x24fd, 0x24ff,
    0x24ff, 0x2776, 0x277e, 0x2780, 0x2788, 0x278a, 0x2792, 0x10a40, 0x10a43, 0x10e60, 0x10e68,
    0x11052, 0x1105a, 0x1f100, 0x1f10a,
];

fn decimal_value(c: char) -> Option<u32> {
    let n = c as u32;
    let i = DECIMAL_ZEROS.partition_point(|z| *z <= n).checked_sub(1)?;
    let value = n - DECIMAL_ZEROS[i];
    (value < 10).then_some(value)
}

fn is_digit_only(c: char) -> bool {
    let n = c as u32;
    DIGIT_ONLY
        .as_chunks::<2>()
        .0
        .iter()
        .any(|&[a, b]| (a..=b).contains(&n))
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

fn normalize_package_id(v: &Value) -> String {
    let n = normalize_text(v).to_lowercase();
    let stem = n
        .strip_suffix("_steam")
        .or_else(|| n.strip_suffix("_local"));
    stem.unwrap_or(&n).to_string()
}

/// `normalize_workshop_id`：`isdigit()` 為真時原版會呼叫 `int()`，非十進位的 digit 因此拋出 ValueError。
fn normalize_workshop_id(v: &Value) -> Result<String, String> {
    let value = normalize_text(v);
    let is_digit = |c: char| decimal_value(c).is_some() || is_digit_only(c);
    if !value.is_empty() && value.chars().all(is_digit) {
        if value.chars().any(is_digit_only) {
            let repr = py_repr_str(&value);
            return Err(value_error(&format!(
                "invalid literal for int() with base 10: {repr}"
            )));
        }
        if value.chars().all(|c| decimal_value(c) == Some(0)) {
            return Ok(String::new());
        }
    }
    Ok(value)
}

fn encode_mod_entry(
    package_id: &str,
    workshop_id: &str,
    name: &str,
) -> Result<Option<Value>, String> {
    let package_id = normalize_package_id(&json!(package_id));
    if package_id.is_empty() {
        return Ok(None);
    }
    let workshop_id = normalize_workshop_id(&json!(workshop_id))?;
    let name = py_strip(name);
    Ok(Some(match (workshop_id.is_empty(), name.is_empty()) {
        (true, true) => json!(package_id),
        (_, true) => json!([package_id, workshop_id]),
        _ => json!([package_id, workshop_id, name]),
    }))
}

fn decode_mod_entry(item: &Value) -> Result<(String, String, String), String> {
    match item {
        Value::String(_) => Ok((normalize_package_id(item), String::new(), String::new())),
        Value::Array(parts) if !parts.is_empty() => {
            let package_id = normalize_package_id(&parts[0]);
            let workshop_id = parts
                .get(1)
                .map_or(Ok(String::new()), normalize_workshop_id)?;
            let name = parts.get(2).map(py_str_value).unwrap_or_default();
            Ok((package_id, workshop_id, py_strip(&name).to_string()))
        }
        _ => Err(value_error("分享码里的模组条目格式无效")),
    }
}

fn checksum_hex(raw: &[u8]) -> String {
    let mut crc = flate2::Crc::new();
    crc.update(raw);
    format!("{:08X}", crc.sum())
}

/// `base64.urlsafe_b64decode`：非嚴格模式，略過字母表外的字元，依 CPython `a2b_base64` 規則處理填充。
fn urlsafe_b64decode(text: &str) -> Result<Vec<u8>, String> {
    let clean = py_strip(text);
    let padding = (4 - clean.chars().count() % 4) % 4;
    let padded = format!("{clean}{}", "=".repeat(padding));
    if !padded.is_ascii() {
        return Err(value_error(
            "string argument should contain only ASCII characters",
        ));
    }
    let mut out = Vec::with_capacity(padded.len() / 4 * 3);
    let (mut quad_pos, mut pads, mut acc) = (0u8, 0u8, 0u32);
    for b in padded.bytes() {
        if b == b'=' {
            if quad_pos >= 2 {
                pads += 1;
                if quad_pos + pads >= 4 {
                    return Ok(out);
                }
            }
            continue;
        }
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        };
        // 每個字元補 6 位元，湊滿 8 位元即輸出一個位元組（與 a2b_base64 的四字元分組等價）。
        pads = 0;
        acc = (acc << 6) | u32::from(v);
        if quad_pos > 0 {
            out.extend((acc >> (6 - 2 * u32::from(quad_pos))).to_le_bytes().first());
        }
        quad_pos = (quad_pos + 1) % 4;
    }
    match quad_pos {
        0 => Ok(out),
        1 => Err(format!(
            "binascii.Error: Invalid base64-encoded string: number of data characters ({}) cannot be 1 more than a multiple of 4",
            out.len() / 3 * 4 + 1
        )),
        _ => Err("binascii.Error: Incorrect padding".to_string()),
    }
}

fn decompress_payload(raw: &[u8]) -> Result<Value, String> {
    let mut bytes = Vec::new();
    ZlibDecoder::new(raw)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("zlib.error: Error -3 while decompressing data: {e}"))?;
    let text = String::from_utf8(bytes)
        .map_err(|e| format!("UnicodeDecodeError: 'utf-8' codec can't decode bytes: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("json.JSONDecodeError: {e}"))
}

fn split_share_code(share_code: &str) -> Result<(&'static str, String, String), String> {
    let mut code: String = share_code.chars().filter(|c| !py_isspace(*c)).collect();
    // "share://" 全為 ASCII：前 8 個位元組若不在字元邊界，必定不相符。
    if code
        .get(..8)
        .is_some_and(|head| head.eq_ignore_ascii_case("share://"))
    {
        code = code[8..].replacen('/', "-", 1);
    }
    for prefix in [SHARE_CODE_PREFIX, LEGACY_SHARE_CODE_PREFIX] {
        if let Some(rest) = code.strip_prefix(prefix) {
            let (checksum, payload) = rest.split_once('-').unwrap_or((rest, ""));
            return Ok((prefix, checksum.to_string(), payload.to_string()));
        }
    }
    Err(value_error(
        "分享码前缀无效，当前支持 RC- 或旧版 RMM1 分享码",
    ))
}

/// 移植自 `build_share_code`（`backend/load_order/share_code.py:65`）。
pub fn build_share_code(
    package_ids: Vec<String>,
    mod_names: Option<Vec<String>>,
    workshop_ids: Option<Vec<String>>,
    list_name: Option<String>,
    game_version: Option<String>,
) -> Result<String, String> {
    let mod_names = mod_names.unwrap_or_default();
    let workshop_ids = workshop_ids.unwrap_or_default();
    let mut entries: Vec<Value> = Vec::new();
    for (i, package_id) in package_ids.iter().enumerate() {
        let workshop_id = workshop_ids.get(i).map_or("", String::as_str);
        let name = mod_names.get(i).map_or("", String::as_str);
        entries.extend(encode_mod_entry(package_id, workshop_id, name)?);
    }
    if entries.is_empty() {
        return Err(value_error("当前没有可生成分享码的模组条目"));
    }
    let (list_name, game_version) = (
        list_name.unwrap_or_default(),
        game_version.unwrap_or_default(),
    );
    let payload = json!([1, py_strip(&list_name), py_strip(&game_version), entries]);
    let payload_json = serde_json::to_string(&payload).map_err(|e| value_error(&e.to_string()))?;
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::new(9));
    let zlib_error = |e: std::io::Error| format!("zlib.error: {e}");
    encoder
        .write_all(payload_json.as_bytes())
        .map_err(zlib_error)?;
    let compressed = encoder.finish().map_err(zlib_error)?;
    let b64 = URL_SAFE_NO_PAD.encode(&compressed);
    Ok(format!(
        "{SHARE_CODE_PREFIX}{}-{b64}",
        checksum_hex(&compressed)
    ))
}

/// 移植自 `parse_share_code`（`backend/load_order/share_code.py:116`）。
///
/// 原版回傳 `ParsedLoadOrderData` dataclass；錄製以其 `repr` 比對，故此處產生相同的 `repr` 文字。
pub fn parse_share_code(share_code: String) -> Result<Value, String> {
    let (_, checksum, payload_text) = split_share_code(&share_code)?;
    if checksum.is_empty() || payload_text.is_empty() {
        return Err(value_error("分享码结构无效"));
    }
    let compressed = urlsafe_b64decode(&payload_text)?;
    if checksum_hex(&compressed) != checksum.to_uppercase() {
        return Err(value_error("分享码校验失败，可能已损坏或复制不完整"));
    }
    let payload = decompress_payload(&compressed)?;
    let parts = match &payload {
        Value::Array(parts) if parts.len() >= 4 => parts,
        _ => return Err(value_error("分享码载荷无效")),
    };
    // Python 中 1、1.0 與 True 都等於 1。
    if parts[0] != Value::Bool(true) && parts[0].as_f64() != Some(1.0) {
        let version = py_str_value(&parts[0]);
        return Err(value_error(&format!("不支持的分享码版本: {version}")));
    }
    let list_name = Some(normalize_text(&parts[1])).filter(|s| !s.is_empty());
    let list_name = list_name.unwrap_or_else(|| "Shared Load Order".into());
    let Value::Array(mod_items) = &parts[3] else {
        return Err(value_error("分享码模组列表无效"));
    };

    let (mut package_ids, mut mod_names, mut workshop_ids) = (Vec::new(), Vec::new(), Vec::new());
    for item in mod_items {
        let (package_id, workshop_id, name) = decode_mod_entry(item)?;
        if package_id.is_empty() || package_ids.contains(&package_id) {
            continue;
        }
        package_ids.push(package_id);
        mod_names.push(name);
        workshop_ids.push(workshop_id);
    }
    if package_ids.is_empty() {
        return Err(value_error("分享码中没有可用的模组条目"));
    }
    // recorded-literal: dataclass 自動產生的 `repr` 格式（欄位順序取自 models.py 的定義）
    let text = format!(
        "ParsedLoadOrderData(format='share_code', list_name={}, package_ids={}, package_tokens=[], mod_names={}, workshop_ids={}, source_urls=[], warnings=[], errors=[])",
        py_repr_str(&list_name),
        py_repr_value(&json!(package_ids)),
        py_repr_value(&json!(mod_names)),
        py_repr_value(&json!(workshop_ids)),
    );
    Ok(json!({"$repr": "ParsedLoadOrderData", "text": text}))
}

/// 移植自 `describe_share_code`（`backend/load_order/share_code.py:164`）。
pub fn describe_share_code(share_code: String) -> Result<String, String> {
    match split_share_code(&share_code) {
        Ok((p, checksum, _)) if !checksum.is_empty() => Ok(format!(
            "share://{}/{}",
            p.trim_end_matches('-'),
            checksum.to_uppercase()
        )),
        _ => Ok("share://invalid".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_reprs() {
        assert_eq!(py_repr_str("it's"), "\"it's\"");
        assert_eq!(py_repr_str("a\u{200d}b\t"), "'a\\u200db\\t'");
        assert_eq!(py_repr_float(1e16), "1e+16");
        assert_eq!(py_repr_float(1.5e-5), "1.5e-05");
        assert_eq!(py_repr_float(100.0), "100.0");
        assert_eq!(py_repr_float(0.001), "0.001");
    }

    #[test]
    fn workshop_zero_and_whitespace() {
        assert_eq!(
            normalize_workshop_id(&json!("000")).ok(),
            Some(String::new())
        );
        assert_eq!(
            normalize_workshop_id(&json!("\u{0660}")).ok(),
            Some(String::new())
        );
        assert_eq!(
            normalize_workshop_id(&json!(" 42\u{1f}")).ok(),
            Some("42".into())
        );
        // 上標數字 isdigit() 為真但 int() 不接受：原版拋 ValueError。
        assert!(
            normalize_workshop_id(&json!("\u{b2}")).is_err_and(|e| e.starts_with("ValueError"))
        );
        assert!(
            build_share_code(
                vec!["a.b".into()],
                None,
                Some(vec!["\u{2070}".into()]),
                None,
                None
            )
            .is_err()
        );
    }

    #[test]
    fn round_trip_and_describe() {
        let code = build_share_code(
            vec!["A.B_steam".into()],
            None,
            Some(vec!["7".into()]),
            Some(" n ".into()),
            None,
        )
        .unwrap_or_default();
        let parsed = parse_share_code(code.clone()).unwrap_or_default();
        let text = parsed["text"].as_str().unwrap_or_default();
        assert!(text.contains("list_name='n', package_ids=['a.b']"));
        assert!(text.contains("workshop_ids=['7']"));
        let checksum = &code[3..11];
        assert_eq!(
            describe_share_code(code.clone()).ok(),
            Some(format!("share://RC/{checksum}"))
        );
        assert_eq!(
            describe_share_code("nope".into()).ok(),
            Some("share://invalid".into())
        );
    }

    #[test]
    fn base64_padding_errors() {
        assert!(urlsafe_b64decode("a").is_err_and(|e| e.contains("(1)")));
        assert!(urlsafe_b64decode("YWJjZA!!").is_err_and(|e| e.ends_with("Incorrect padding")));
        assert_eq!(urlsafe_b64decode("YWJj").ok(), Some(b"abc".to_vec()));
    }
}
