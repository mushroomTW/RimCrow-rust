//! `backend/load_order/parsers.py` 的 Rust 移植（含其呼叫的 `detect_load_order_format`）。
//!
//! 只改 `src/port.rs`；改簽名後執行 `rust-anything refresh`，再以 `rust-anything diff` 對照錄製結果。

#![forbid(unsafe_code)]

use indexmap::IndexMap;
use regex::Regex;
use roxmltree::{Document, Node, ParsingOptions};
use serde_json::Value;
use std::borrow::Cow;
use std::path::Path;
use std::sync::LazyLock;
use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};

// 對應 `backend/load_order/models.py` 的格式常數。
const FORMAT_MODSCONFIG: &str = "modsconfig";
const FORMAT_MODLIST: &str = "modlist";
const FORMAT_RML: &str = "rml";
const FORMAT_SAVEGAME: &str = "savegame";
const FORMAT_RIMSORT_JSON: &str = "rimsort_json";
const FORMAT_RIMPY_XML: &str = "rimpy_xml";
const FORMAT_PLAIN_TEXT: &str = "plain_text";
const FORMAT_WORKSHOP_IDS: &str = "workshop_ids";
const FORMAT_RIMCROW_JSON: &str = "rimcrow_json";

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

/// Python `str.isdigit`：十進位數字加上 Numeric_Type=Digit（如 ²）。
fn py_isdigit(c: char) -> bool {
    decimal_value(c).is_some() || is_digit_only(c)
}

/// cp1252 的 0x80..=0x9F；0 代表 Python 解碼失敗的未定義位元組。
const CP1252_HIGH: [u16; 32] = [
    0x20ac, 0, 0x201a, 0x192, 0x201e, 0x2026, 0x2020, 0x2021, 0x2c6, 0x2030, 0x160, 0x2039, 0x152,
    0, 0x17d, 0, 0, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014, 0x2dc, 0x2122, 0x161,
    0x203a, 0x153, 0, 0x17e, 0x178,
];

fn decode_utf16(raw: &[u8], big_endian: bool) -> Option<String> {
    let (pairs, rest) = raw.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    let unit = if big_endian {
        u16::from_be_bytes
    } else {
        u16::from_le_bytes
    };
    char::decode_utf16(pairs.iter().map(|&p| unit(p)))
        .collect::<Result<_, _>>()
        .ok()
}

/// `_read_text`：依序嘗試 utf-8-sig、utf-16、utf-16-le、utf-16-be、utf-8、cp1252，最後以 utf-8 忽略錯誤。
fn read_text(raw: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(raw) {
        return text.strip_prefix('\u{feff}').unwrap_or(text).to_string();
    }
    let utf16 = match raw {
        [0xff, 0xfe, rest @ ..] => decode_utf16(rest, false),
        [0xfe, 0xff, rest @ ..] => decode_utf16(rest, true),
        _ => decode_utf16(raw, false),
    };
    let cp1252 = || {
        raw.iter()
            .map(|&b| match b {
                0x80..=0x9f => {
                    char::from_u32(CP1252_HIGH[usize::from(b - 0x80)].into()).filter(|c| *c != '\0')
                }
                _ => Some(char::from(b)),
            })
            .collect::<Option<String>>()
    };
    utf16
        .or_else(|| decode_utf16(raw, false))
        .or_else(|| decode_utf16(raw, true))
        .or_else(cp1252)
        .unwrap_or_else(|| raw.utf8_chunks().map(|c| c.valid()).collect())
}

/// `ET.fromstring(text)` 交給 expat 的內容：expat 依開頭位元組偵測編碼，
/// `<\0` 視為 UTF-16LE、`\0<` 視為 UTF-16BE，並略過一個 UTF-8 BOM。
fn et_input(text: &str) -> Option<String> {
    match text.as_bytes() {
        [b'<', 0, ..] => decode_utf16(text.as_bytes(), false),
        [0, b'<', ..] => decode_utf16(text.as_bytes(), true),
        _ => Some(text.strip_prefix('\u{feff}').unwrap_or(text).to_string()),
    }
}

/// ElementTree 的標籤：有命名空間時為 `{uri}name`。
fn tag(node: Node) -> String {
    match node.tag_name().namespace() {
        Some(ns) => format!("{{{ns}}}{}", node.tag_name().name()),
        None => node.tag_name().name().to_string(),
    }
}

fn children<'a, 'i>(node: Node<'a, 'i>, name: &'a str) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children()
        .filter(move |n| n.is_element() && tag(*n) == name)
}

fn has_descendant(root: Node, name: &str, child: Option<&str>) -> bool {
    root.descendants()
        .skip(1)
        .filter(|n| n.is_element() && tag(*n) == name)
        .any(|n| child.is_none_or(|c| children(n, c).next().is_some()))
}

fn detect_xml_format(text: &str, suffix: &str, file_name: &str) -> Option<&'static str> {
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let input = et_input(text)?;
    let doc = Document::parse_with_options(&input, options).ok()?;
    let root = doc.root_element();
    let tag_name = tag(root).to_lowercase();
    Some(
        if tag_name == "modlist" || has_descendant(root, "modSteamWorkshopIds", None) {
            FORMAT_MODLIST
        } else if tag_name == "modsconfigdata"
            || children(root, "activeMods").next().is_some()
            || (file_name == "modsconfig.xml" && has_descendant(root, "activeMods", None))
        {
            FORMAT_MODSCONFIG
        } else if tag_name == "savegame" || suffix == ".rws" {
            FORMAT_SAVEGAME
        } else if tag_name == "savedmodlist"
            || children(root, "meta").any(|m| children(m, "gameVersion").next().is_some())
            || suffix == ".rml"
        {
            FORMAT_RML
        } else if has_descendant(root, "meta", Some("modIds")) {
            FORMAT_SAVEGAME
        } else {
            FORMAT_RIMPY_XML
        },
    )
}

fn looks_like_workshop_value(value: &str) -> bool {
    (value.chars().all(py_isdigit) && value.chars().count() >= 7)
        || (value.contains("steamcommunity.com") && value.contains("id="))
}

/// 讀檔；錯誤型別對應 Python `Path.read_bytes`。
fn read_bytes(file_path: &Value) -> Result<(Vec<u8>, String), String> {
    let path = match file_path {
        Value::String(s) => s.as_str(),
        Value::Object(m) if m.len() == 1 && m.get("$path").is_some_and(Value::is_string) => {
            m["$path"].as_str().unwrap_or_default()
        }
        other => {
            let kind = match other {
                Value::Null => "NoneType",
                Value::Bool(_) => "bool",
                Value::Number(n) if n.is_f64() => "float",
                Value::Number(_) => "int",
                Value::Array(_) => "list",
                _ => "dict",
            };
            return Err(format!(
                "TypeError: expected str, bytes or os.PathLike object, not {kind}"
            ));
        }
    };
    if path.contains('\0') {
        return Err("ValueError: embedded null character".into());
    }
    let path = if path.is_empty() { "." } else { path };
    let as_path = Path::new(path);
    let name = as_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned());
    // Windows 上 Python 開啟根目錄（`\`、`C:\`）得到 FileNotFoundError，其他目錄為 PermissionError。
    if as_path.is_dir() {
        let is_root = as_path.has_root() && as_path.parent().is_none();
        let kinds = [
            ["IsADirectoryError"; 2],
            ["PermissionError", "FileNotFoundError"],
        ];
        let kind = kinds[usize::from(cfg!(windows))][usize::from(is_root)];
        return Err(format!("{kind}: [Errno 13] Permission denied: {path:?}"));
    }
    // Python 直接把相對路徑交給 CreateFileW：`:name` 視為空檔名的資料流而回報找不到檔案；
    // Rust 先轉成絕對路徑，回報 ERROR_INVALID_NAME (123)。
    let stream_of_empty_name = path.strip_prefix(':').is_some_and(|rest| {
        !rest.is_empty() && !rest.contains(|c: char| c < ' ' || "<>:\"/\\|?*".contains(c))
    });
    match std::fs::read(path) {
        Ok(raw) => Ok((raw, name.unwrap_or_default())),
        Err(e) => {
            let kind = match e.kind() {
                std::io::ErrorKind::NotFound => "FileNotFoundError",
                _ if e.raw_os_error() == Some(123) && stream_of_empty_name => "FileNotFoundError",
                std::io::ErrorKind::PermissionDenied => "PermissionError",
                _ => "OSError",
            };
            Err(format!("{kind}: {e}: {path:?}"))
        }
    }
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
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        let n = c as u32;
        let surrogate = chars.peek().map(|&next| next as u32).filter(|next| {
            c == SURROGATE_MARK && (SURROGATE_BASE..SURROGATE_BASE + 0x800).contains(next)
        });
        if let Some(next) = surrogate {
            chars.next();
            out.push_str(&format!("\\u{:04x}", next - SURROGATE_BASE + 0xd800));
            continue;
        }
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
    if f.is_nan() {
        return "nan".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "inf" } else { "-inf" }.into();
    }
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

/// `json.loads` 產生的 Python 值。整數保留十進位字串以支援任意精度。
#[derive(Debug, Clone, PartialEq)]
enum PyVal {
    None,
    Bool(bool),
    Int(String),
    Float(f64),
    Str(String),
    List(Vec<PyVal>),
    Dict(IndexMap<String, PyVal>),
}

impl PyVal {
    fn type_name(&self) -> &'static str {
        match self {
            PyVal::None => "NoneType",
            PyVal::Bool(_) => "bool",
            PyVal::Int(_) => "int",
            PyVal::Float(_) => "float",
            PyVal::Str(_) => "str",
            PyVal::List(_) => "list",
            PyVal::Dict(_) => "dict",
        }
    }

    fn truthy(&self) -> bool {
        match self {
            PyVal::None => false,
            PyVal::Bool(b) => *b,
            PyVal::Int(n) => n != "0",
            PyVal::Float(f) => *f != 0.0,
            PyVal::Str(s) => !s.is_empty(),
            PyVal::List(v) => !v.is_empty(),
            PyVal::Dict(v) => !v.is_empty(),
        }
    }

    /// Python `str()`。
    fn to_py_str(&self) -> String {
        match self {
            PyVal::Str(s) => s.clone(),
            _ => self.repr(),
        }
    }

    /// Python `repr()`。
    fn repr(&self) -> String {
        match self {
            PyVal::None => "None".into(),
            PyVal::Bool(b) => if *b { "True" } else { "False" }.into(),
            PyVal::Int(n) => n.clone(),
            PyVal::Float(f) => py_repr_float(*f),
            PyVal::Str(s) => py_repr_str(s),
            PyVal::List(v) => format!(
                "[{}]",
                v.iter().map(PyVal::repr).collect::<Vec<_>>().join(", ")
            ),
            PyVal::Dict(v) => {
                let items: Vec<String> = v
                    .iter()
                    .map(|(k, x)| format!("{}: {}", py_repr_str(k), x.repr()))
                    .collect();
                format!("{{{}}}", items.join(", "))
            }
        }
    }

    fn get(&self, key: &str) -> Option<&PyVal> {
        match self {
            PyVal::Dict(v) => v.get(key),
            _ => None,
        }
    }

    /// `str(d.get(k1) or d.get(k2) or ... or "")`。
    fn first_str(&self, keys: &[&str]) -> String {
        keys.iter()
            .filter_map(|k| self.get(k))
            .find(|v| v.truthy())
            .map_or_else(String::new, PyVal::to_py_str)
    }

    /// Python 的 `for x in value`；清單直接借用，字串與字典才建立新值。
    fn items(&self) -> Result<Cow<'_, [PyVal]>, String> {
        match self {
            PyVal::Str(s) => Ok(Cow::Owned(
                s.chars().map(|c| PyVal::Str(c.to_string())).collect(),
            )),
            PyVal::List(v) => Ok(Cow::Borrowed(v)),
            PyVal::Dict(v) => Ok(Cow::Owned(
                v.keys().map(|k| PyVal::Str(k.clone())).collect(),
            )),
            other => Err(format!(
                "TypeError: '{}' object is not iterable",
                other.type_name()
            )),
        }
    }
}

/// Python `json` 的 token：標點、字串（strict）、NaN/Infinity 等常值與數字。
static JSON_TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    let pattern = r#"^[ \t\n\r]*(?:([{}\[\]:,])|("(?:[^"\\\x00-\x1f]|\\(?:["\\/bfnrt]|u[0-9a-fA-F]{4}))*")|(-?Infinity|NaN|null|true|false)|(-?(?:0|[1-9][0-9]*))((?:\.[0-9]+)?(?:[eE][-+]?[0-9]+)?))"#;
    // INFALLIBLE: 固定的正規式，編譯不會失敗。
    Regex::new(pattern).expect("JSON token regex")
});

/// Rust 字串無法保存孤立代理字元：每個以兩個字元暫存——非字元 U+10FFFF 作標記，
/// 後接 `SURROGATE_BASE + (代理值 - 0xD800)`；`py_repr_str` 再輸出成 Python 的 `\udXXX`。
/// 只有「U+10FFFF 緊接 U+10F800..=U+10FFFF」這種實際不會出現的序列會被誤認；
/// 含孤立代理字元的字串在 Rust 端長度多 1，只影響這類刻意構造的 JSON 字串。
const SURROGATE_MARK: char = '\u{10ffff}';
const SURROGATE_BASE: u32 = 0x10_f800;

/// 解碼 JSON 字串字面值（孤立代理字元見 `SURROGATE_MARK`）。
fn decode_json_string(raw: &str) -> String {
    let mut units: Vec<u16> = Vec::new();
    let mut chars = raw[1..raw.len() - 1].chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            units.extend(c.encode_utf16(&mut [0; 2]).iter());
            continue;
        }
        let unit = match chars.next() {
            Some('b') => 8,
            Some('f') => 12,
            Some('n') => 10,
            Some('r') => 13,
            Some('t') => 9,
            Some('u') => u16::from_str_radix(&chars.by_ref().take(4).collect::<String>(), 16)
                .unwrap_or(0xfffd),
            Some(other) => other as u16,
            None => break,
        };
        units.push(unit);
    }
    let mut out = String::new();
    for unit in char::decode_utf16(units) {
        match unit {
            Ok(c) => out.push(c),
            Err(e) => {
                let offset = u32::from(e.unpaired_surrogate()) - 0xd800;
                out.push(SURROGATE_MARK);
                out.extend(char::from_u32(SURROGATE_BASE + offset));
            }
        }
    }
    out
}

/// `json.loads` 的錯誤：語法錯誤為 JSONDecodeError，過深巢狀為 RecursionError。
fn json_loads(text: &str) -> Result<PyVal, String> {
    let invalid = || "json.JSONDecodeError: Expecting value".to_string();
    let mut rest = text;
    // 堆疊上每層為 (容器, 目前鍵)；expect：0 = 值，1 = 鍵，2 = 冒號，3 = 逗號或結尾。
    let mut stack: Vec<(PyVal, Option<String>)> = Vec::new();
    let (mut expect, mut opened) = (0, false);
    loop {
        let caps = JSON_TOKEN.captures(rest).ok_or_else(invalid)?;
        rest = &rest[caps[0].len()..];
        let punct = caps.get(1).map_or(0, |m| m.as_str().as_bytes()[0]);
        let value;
        if punct == b'}' || punct == b']' {
            let matches = matches!(
                (&stack.last(), punct),
                (Some((PyVal::Dict(_), _)), b'}') | (Some((PyVal::List(_), _)), b']')
            );
            if !(matches && (opened || expect == 3)) {
                return Err(invalid());
            }
            value = stack.pop().map(|(container, _)| container);
        } else if expect == 1 {
            let key = caps.get(2).ok_or_else(invalid)?;
            if let Some(top) = stack.last_mut() {
                top.1 = Some(decode_json_string(key.as_str()));
            }
            (expect, opened) = (2, false);
            continue;
        } else if expect == 2 || expect == 3 {
            match (expect, punct, stack.last()) {
                (2, b':', _) => expect = 0,
                (3, b',', Some((PyVal::Dict(_), _))) => expect = 1,
                (3, b',', _) => expect = 0,
                _ => return Err(invalid()),
            }
            opened = false;
            continue;
        } else if punct == b'{' || punct == b'[' {
            if stack.len() > 990 {
                return Err("RecursionError: maximum recursion depth exceeded while decoding a JSON document".into());
            }
            let container = if punct == b'{' {
                PyVal::Dict(IndexMap::new())
            } else {
                PyVal::List(Vec::new())
            };
            stack.push((container, None));
            (expect, opened) = (if punct == b'{' { 1 } else { 0 }, true);
            continue;
        } else if let Some(s) = caps.get(2) {
            value = Some(PyVal::Str(decode_json_string(s.as_str())));
        } else if let Some(lit) = caps.get(3) {
            value = Some(match lit.as_str() {
                "null" => PyVal::None,
                "true" => PyVal::Bool(true),
                "false" => PyVal::Bool(false),
                "NaN" => PyVal::Float(f64::NAN),
                "Infinity" => PyVal::Float(f64::INFINITY),
                _ => PyVal::Float(f64::NEG_INFINITY),
            });
        } else if let Some(int) = caps.get(4) {
            let (int, frac) = (int.as_str(), caps.get(5).map_or("", |m| m.as_str()));
            value = Some(if frac.is_empty() {
                PyVal::Int(if int == "-0" { "0".into() } else { int.into() })
            } else {
                PyVal::Float(format!("{int}{frac}").parse().unwrap_or(f64::NAN))
            });
        } else {
            return Err(invalid());
        }
        let value = value.ok_or_else(invalid)?;
        match stack.last_mut() {
            None => {
                let trailing = rest.trim_start_matches([' ', '\t', '\n', '\r']);
                return if trailing.is_empty() {
                    Ok(value)
                } else {
                    Err("json.JSONDecodeError: Extra data".into())
                };
            }
            Some((PyVal::List(items), _)) => items.push(value),
            Some((PyVal::Dict(items), key)) => {
                // 與 Python dict 相同：重複的鍵保留第一次的位置、採用最後的值。
                items.insert(key.take().unwrap_or_default(), value);
            }
            Some(_) => return Err(invalid()),
        }
        (expect, opened) = (3, false);
    }
}

/// `_detect_json_export_format`。
fn detect_json_export_format(text: &str) -> Result<Option<&'static str>, String> {
    let stripped = text.trim_start_matches(py_isspace);
    if !stripped.starts_with(['{', '[']) {
        return Ok(None);
    }
    let data = match json_loads(stripped) {
        Ok(data) => data,
        Err(e) if e.starts_with("RecursionError") => return Err(e),
        Err(_) => return Ok(None),
    };
    let has = |names: &[&str]| names.iter().any(|n| data.get(n).is_some());
    Ok(match &data {
        PyVal::List(_) => Some(FORMAT_RIMCROW_JSON),
        PyVal::Dict(_)
            if py_strip(&data.first_str(&["format"])).to_lowercase() == FORMAT_RIMCROW_JSON =>
        {
            Some(FORMAT_RIMCROW_JSON)
        }
        PyVal::Dict(_) if has(&["mods", "active_mods", "activeMods", "mod_list", "modList"]) => {
            Some(FORMAT_RIMSORT_JSON)
        }
        PyVal::Dict(_) if has(&["package_ids", "modlist", "workshop_ids", "mod_names"]) => {
            Some(FORMAT_RIMCROW_JSON)
        }
        _ => None,
    })
}

/// `detect_load_order_format`：回傳 (格式, 解碼後文字, 檔名)。
fn detect_load_order_format(file_path: &Value) -> Result<(&'static str, String, String), String> {
    let (raw, name) = read_bytes(file_path)?;
    let file_name = name.to_lowercase();
    let text = read_text(&raw);
    let suffix = py_suffix(&file_name);
    let json_format = detect_json_export_format(&text)?;
    if suffix == ".json" {
        return Ok((json_format.unwrap_or(FORMAT_RIMCROW_JSON), text, name));
    }
    if let Some(found) = json_format.or_else(|| detect_xml_format(&text, suffix, &file_name)) {
        return Ok((found, text, name));
    }
    let lines: Vec<&str> = py_splitlines(&text)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("//"))
        .collect();
    let workshop = [".txt", ".list", ".xml", ".rws", ".rml"].contains(&suffix)
        && !lines.is_empty()
        && lines.iter().take(10).all(|l| looks_like_workshop_value(l));
    Ok((
        if workshop {
            FORMAT_WORKSHOP_IDS
        } else {
            FORMAT_PLAIN_TEXT
        },
        text,
        name,
    ))
}

/// `PurePath.suffix`。
fn py_suffix(name: &str) -> &str {
    let dot = name.rfind('.').filter(|&i| i > 0 && i + 1 < name.len());
    dot.map_or("", |i| &name[i..])
}

/// `str.splitlines()` 後每行再 `strip()`。
fn py_splitlines(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c| "\n\r\u{b}\u{c}\u{1c}\u{1d}\u{1e}\u{85}\u{2028}\u{2029}".contains(c))
        .map(py_strip)
}

/// 取前 n 個字元（Python `s[:n]`）。
fn head(s: &str, n: usize) -> &str {
    s.char_indices().nth(n).map_or(s, |(i, _)| &s[..i])
}

/// `backend.utils.tools.normalize_package_id`（字串版）。
fn normalize_package_id(text: &str) -> String {
    let n = py_strip(text).to_lowercase();
    let stem = n
        .strip_suffix("_steam")
        .or_else(|| n.strip_suffix("_local"));
    stem.unwrap_or(&n).to_string()
}

/// `parse_package_token`：回傳 (normalized_token, canonical_package_id)。
fn parse_package_token(value: &str) -> (String, String) {
    let normalized = py_strip(value).to_lowercase();
    let stem = normalized
        .strip_suffix("_steam")
        .or_else(|| normalized.strip_suffix("_local"));
    let canonical = normalize_package_id(stem.unwrap_or(&normalized));
    (normalized, canonical)
}

/// ElementTree 的 `element.text`：第一個子元素之前的文字（略過註解與處理指令）。
fn et_text(node: Node) -> Option<String> {
    let parts: Vec<&str> = node
        .children()
        .take_while(|n| !n.is_element())
        .filter(|n| n.is_text())
        .filter_map(|n| n.text())
        .collect();
    (!parts.is_empty()).then(|| parts.concat())
}

/// `str(element.text or "").strip()`。
fn et_text_stripped(node: Node) -> String {
    py_strip(&et_text(node).unwrap_or_default()).to_string()
}

/// ElementTree `find`，支援 `./a/b` 與 `.//a/b`。
fn et_find<'a, 'i>(root: Node<'a, 'i>, path: &str) -> Option<Node<'a, 'i>> {
    let (descend, rest) = match path.strip_prefix(".//") {
        Some(rest) => (true, rest),
        None => (false, path.trim_start_matches("./")),
    };
    let mut steps = rest.split('/');
    let first = steps.next().unwrap_or_default();
    let starts: Vec<Node> = if descend {
        root.descendants()
            .skip(1)
            .filter(|n| n.is_element() && tag(*n) == first)
            .collect()
    } else {
        root.children()
            .filter(|n| n.is_element() && tag(*n) == first)
            .collect()
    };
    let steps: Vec<&str> = steps.collect();
    starts.into_iter().find_map(|start| {
        steps
            .iter()
            .try_fold(vec![start], |nodes, step| {
                let next: Vec<Node> = nodes
                    .iter()
                    .flat_map(|n| n.children().filter(|c| c.is_element() && tag(*c) == *step))
                    .collect();
                (!next.is_empty()).then_some(next)
            })?
            .into_iter()
            .next()
    })
}

/// `_parse_list_node`。
fn parse_list_node(root: Node, xpaths: [&str; 2]) -> Vec<String> {
    xpaths
        .iter()
        .find_map(|xpath| et_find(root, xpath))
        .map_or_else(Vec::new, |node| {
            children(node, "li").map(et_text_stripped).collect()
        })
}

/// `ParsedLoadOrderData`；`list_name` 以外的欄位為並行陣列。
#[derive(Default)]
struct Parsed {
    format: &'static str,
    list_name: String,
    package_ids: Vec<String>,
    package_tokens: Vec<String>,
    mod_names: Vec<String>,
    workshop_ids: Vec<String>,
    source_urls: Vec<String>,
    warnings: Vec<String>,
    errors: Vec<String>,
}

impl Parsed {
    fn new(format: &'static str, list_name: &str) -> Self {
        Parsed {
            format,
            list_name: list_name.to_string(),
            ..Parsed::default()
        }
    }

    /// `_append_mod_entry`。
    fn append(&mut self, package_id: &str, name: &str, workshop_id: &str, source_url: &str) {
        let (token, canonical) = parse_package_token(package_id);
        if canonical.is_empty() || self.package_ids.contains(&canonical) {
            return;
        }
        self.package_tokens.push(if token.is_empty() {
            canonical.clone()
        } else {
            token
        });
        self.package_ids.push(canonical);
        self.mod_names.push(py_strip(name).to_string());
        self.workshop_ids.push(py_strip(workshop_id).to_string());
        self.source_urls.push(py_strip(source_url).to_string());
    }

    /// `_align_parallel_entry_lists`（呼叫端的 package_tokens 與 package_ids 相同、source_urls 全為空）。
    fn aligned(mut self, ids: &[String], names: &[String], workshop_ids: &[String]) -> Self {
        for (index, raw) in ids.iter().enumerate() {
            let (token, canonical) = parse_package_token(raw);
            if canonical.is_empty() {
                continue;
            }
            self.package_tokens.push(if token.is_empty() {
                canonical.clone()
            } else {
                token
            });
            self.package_ids.push(canonical);
            self.mod_names
                .push(names.get(index).map_or("", |s| py_strip(s)).to_string());
            self.workshop_ids.push(
                workshop_ids
                    .get(index)
                    .map_or("", |s| py_strip(s))
                    .to_string(),
            );
            self.source_urls.push(String::new());
        }
        self
    }

    /// `_dedupe_parsed_data`。
    fn dedupe(self) -> Self {
        let mut out = Parsed {
            format: self.format,
            list_name: self.list_name.clone(),
            ..Parsed::default()
        };
        let field = |v: &[String], i: usize| v.get(i).map_or("", |s| py_strip(s)).to_string();
        for (index, package_id) in self.package_ids.iter().enumerate() {
            let normalized = normalize_package_id(package_id);
            if normalized.is_empty() || out.package_ids.contains(&normalized) {
                continue;
            }
            let token = field(&self.package_tokens, index).to_lowercase();
            out.package_tokens.push(if token.is_empty() {
                normalized.clone()
            } else {
                token
            });
            out.package_ids.push(normalized);
            out.mod_names.push(field(&self.mod_names, index));
            out.workshop_ids.push(field(&self.workshop_ids, index));
            out.source_urls.push(field(&self.source_urls, index));
        }
        let mut loose: Vec<String> = Vec::new();
        for workshop_id in self.workshop_ids.iter().skip(self.package_ids.len()) {
            let normalized = py_strip(workshop_id).to_string();
            if !normalized.is_empty() && !loose.contains(&normalized) {
                loose.push(normalized);
            }
        }
        out.workshop_ids.extend(loose);
        out.warnings = self.warnings;
        out.errors = self.errors;
        out
    }

    /// dataclass 的 `repr`，與錄製格式 `{"$repr", "text"}` 相同。
    fn to_repr(&self) -> Value {
        let list = |v: &[String]| {
            format!(
                "[{}]",
                v.iter()
                    .map(|s| py_repr_str(s))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        let text = format!(
            "ParsedLoadOrderData(format={}, list_name={}, package_ids={}, package_tokens={}, mod_names={}, workshop_ids={}, source_urls={}, warnings={}, errors={})",
            py_repr_str(self.format),
            py_repr_str(&self.list_name),
            list(&self.package_ids),
            list(&self.package_tokens),
            list(&self.mod_names),
            list(&self.workshop_ids),
            list(&self.source_urls),
            list(&self.warnings),
            list(&self.errors),
        );
        serde_json::json!({"$repr": "ParsedLoadOrderData", "text": text})
    }
}

/// `_extract_workshop_id`。
fn extract_workshop_id(value: &str) -> String {
    let line = py_strip(value);
    if line.chars().all(py_isdigit) && line.chars().count() >= 7 {
        return line.to_string();
    }
    static ID: LazyLock<Regex> = LazyLock::new(|| {
        // INFALLIBLE: 固定的正規式，編譯不會失敗。
        Regex::new(r"id=(\p{Nd}+)").expect("id regex")
    });
    ID.captures(line)
        .map_or_else(String::new, |c| c[1].to_string())
}

/// `_parse_rimsort_clipboard_line`：回傳 (package_id, name, workshop_id, source_url)。
fn parse_rimsort_clipboard_line(line: &str) -> Option<(String, String, String, String)> {
    static LINE: LazyLock<Regex> = LazyLock::new(|| {
        // Python 的 `\s` 與 `\w`（str.isspace、str.isalnum 加底線）。
        let ws = r"[\t\n\x0B\x0C\r\x1C-\x1F \x{85}\x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}]";
        let pattern = format!(
            r"^(?P<name>.+?){ws}+\[(?P<package_id>[\p{{L}}\p{{N}}_.\-]+)\]\[(?P<url>.+)\]{ws}*$"
        );
        // INFALLIBLE: 固定的正規式，編譯不會失敗。
        Regex::new(&pattern).expect("clipboard regex")
    });
    let caps = LINE.captures(py_strip(line))?;
    let package_id = normalize_package_id(&caps["package_id"]);
    if package_id.is_empty() {
        return None;
    }
    let url = py_strip(&caps["url"]).to_string();
    let no_url = url.to_lowercase() == "no url specified";
    let workshop_id = if no_url {
        String::new()
    } else {
        extract_workshop_id(&url)
    };
    let source_url = if !no_url && workshop_id.is_empty() {
        url
    } else {
        String::new()
    };
    Some((
        package_id,
        py_strip(&caps["name"]).to_string(),
        workshop_id,
        source_url,
    ))
}

/// `_parse_modsconfig_xml`。
fn parse_modsconfig(root: Node, stem: &str) -> Parsed {
    let mut parsed = Parsed::new(FORMAT_MODSCONFIG, stem);
    for item in parse_list_node(root, ["./activeMods", ".//activeMods"]) {
        let (token, canonical) = parse_package_token(&item);
        if !canonical.is_empty() {
            parsed.package_ids.push(canonical);
            parsed.package_tokens.push(token);
        }
    }
    parsed
}

/// `_parse_modlist_xml` 與 `_parse_savegame_xml`：兩者只差在節點路徑與清單名稱。
fn parse_listed_xml(root: Node, stem: &str, format: &'static str) -> Parsed {
    let (base, workshop) = if format == FORMAT_MODLIST {
        ("", "modSteamWorkshopIds")
    } else {
        ("meta/", "modSteamIds")
    };
    let list = |name: &str| {
        parse_list_node(
            root,
            [&format!("./{base}{name}"), &format!(".//{base}{name}")],
        )
    };
    let list_name = if format == FORMAT_MODLIST {
        ["./Name", ".//Name"]
            .iter()
            .find_map(|x| et_find(root, x))
            .map(et_text_stripped)
            .unwrap_or_default()
    } else {
        String::new()
    };
    let list_name = if list_name.is_empty() {
        stem
    } else {
        &list_name
    };
    Parsed::new(format, list_name).aligned(&list("modIds"), &list("modNames"), &list(workshop))
}

/// `_parse_rml_file`。
fn parse_rml(root: Node, stem: &str) -> Parsed {
    let list = |path: &str| parse_list_node(root, [&format!("./{path}"), &format!(".//{path}")]);
    let (meta_ids, meta_workshop, meta_names) = (
        list("meta/modIds"),
        list("meta/modSteamIds"),
        list("meta/modNames"),
    );
    let (display_ids, display_names) = (list("modList/ids"), list("modList/names"));
    let source = if display_ids.is_empty() {
        &meta_ids
    } else {
        &display_ids
    };
    let mut parsed = Parsed::new(FORMAT_RML, stem);
    for (index, raw) in source.iter().enumerate() {
        let (token, canonical) = parse_package_token(raw);
        if canonical.is_empty() {
            continue;
        }
        let display = display_names.get(index).map_or("", String::as_str);
        let name = if display.is_empty() {
            meta_names.get(index).map_or("", String::as_str)
        } else {
            display
        };
        parsed.package_tokens.push(if token.is_empty() {
            canonical.clone()
        } else {
            token
        });
        parsed.package_ids.push(canonical);
        parsed.mod_names.push(py_strip(name).to_string());
        parsed.workshop_ids.push(
            meta_workshop
                .get(index)
                .map_or("", |s| py_strip(s))
                .to_string(),
        );
        parsed.source_urls.push(String::new());
    }
    parsed
}

/// `_parse_rimpy_xml`。
fn parse_rimpy(root: Node, stem: &str) -> Parsed {
    let mut parsed = Parsed::new(FORMAT_RIMPY_XML, stem);
    let mut loose: Vec<String> = Vec::new();
    for elem in root.descendants().filter(|n| n.is_element()) {
        if !["mod", "li", "item", "entry"].contains(&tag(elem).to_lowercase().as_str()) {
            continue;
        }
        let (mut package_id, mut name, mut workshop_id) =
            (String::new(), String::new(), String::new());
        let text = et_text_stripped(elem);
        if text.contains('.') {
            package_id = text;
        } else if !text.is_empty() && text.chars().all(py_isdigit) {
            workshop_id = text;
        }
        for child in elem.children().filter(|n| n.is_element()) {
            let child_tag = tag(child).to_lowercase();
            let child_text = et_text_stripped(child);
            if ["packageid", "package_id", "id"].contains(&child_tag.as_str()) {
                package_id = child_text;
            } else if ["name", "displayname", "title"].contains(&child_tag.as_str()) {
                name = child_text;
            } else if ["workshopid", "workshop_id", "steamid", "publishedfileid"]
                .contains(&child_tag.as_str())
            {
                workshop_id = child_text;
            }
        }
        let attr = |names: &[&str]| {
            let value = names
                .iter()
                .filter_map(|n| elem.attribute(*n))
                .find(|v| !v.is_empty());
            py_strip(value.unwrap_or_default()).to_string()
        };
        if package_id.is_empty() {
            package_id = attr(&["packageId", "id"]);
        }
        if name.is_empty() {
            name = attr(&["name"]);
        }
        if workshop_id.is_empty() {
            workshop_id = attr(&["workshopId", "steamId"]);
        }
        if !package_id.is_empty() {
            parsed.append(&package_id, &name, &workshop_id, "");
        } else if !workshop_id.is_empty()
            && workshop_id.chars().all(py_isdigit)
            && !loose.contains(&workshop_id)
        {
            loose.push(workshop_id);
        }
    }
    if let Some(active) = et_find(root, ".//activeMods") {
        for li in children(active, "li") {
            let (token, canonical) = parse_package_token(&et_text(li).unwrap_or_default());
            if !canonical.is_empty() && !parsed.package_ids.contains(&canonical) {
                parsed.package_tokens.push(if token.is_empty() {
                    canonical.clone()
                } else {
                    token
                });
                parsed.package_ids.push(canonical);
                parsed.mod_names.push(String::new());
                parsed.workshop_ids.push(String::new());
                parsed.source_urls.push(String::new());
            }
        }
    }
    parsed.workshop_ids.extend(loose);
    parsed
}

/// JSON 物件條目的 (workshop_id, source_url)：有工坊 ID 時清空來源網址。
fn json_item_links(item: &PyVal, workshop_keys: &[&str]) -> (String, String) {
    let mut workshop_id = py_strip(&item.first_str(workshop_keys)).to_string();
    let mut source_url = py_strip(&item.first_str(&["source_url", "sourceUrl", "url"])).to_string();
    if !source_url.is_empty() && workshop_id.is_empty() {
        workshop_id = extract_workshop_id(&source_url);
    }
    if !workshop_id.is_empty() {
        source_url.clear();
    }
    (workshop_id, source_url)
}

fn is_workshop_str(s: &str) -> bool {
    !s.is_empty() && s.chars().all(py_isdigit)
}

/// `_parse_rimsort_json`。
fn parse_rimsort_json(text: &str, stem: &str) -> Result<Parsed, String> {
    let data = json_loads(if text.is_empty() { "null" } else { text })?;
    let keys = ["mods", "active_mods", "activeMods", "mod_list", "modList"];
    let mods_data = match &data {
        PyVal::Dict(_) => keys.iter().find_map(|k| data.get(k)),
        PyVal::List(_) => Some(&data),
        _ => None,
    };
    let list_name = match &data {
        PyVal::Dict(_) => data
            .get("name")
            .filter(|v| v.truthy())
            .map_or_else(|| stem.to_string(), PyVal::to_py_str),
        _ => stem.to_string(),
    };
    let Some(mods_data) = mods_data.filter(|v| v.truthy()) else {
        let mut parsed = Parsed::new(FORMAT_RIMSORT_JSON, stem);
        parsed.errors.push("No mod list found in JSON file".into());
        return Ok(parsed);
    };
    let mut parsed = Parsed::new(FORMAT_RIMSORT_JSON, &list_name);
    let mut loose: Vec<String> = Vec::new();
    for item in mods_data.items()?.iter() {
        match &item {
            PyVal::Str(s) if is_workshop_str(s) && s.chars().count() >= 7 => {
                if !loose.contains(s) {
                    loose.push(s.clone());
                }
            }
            PyVal::Str(s) => parsed.append(s, "", "", ""),
            PyVal::Dict(_) => {
                let package_id =
                    py_strip(&item.first_str(&["packageId", "package_id", "id"])).to_string();
                let name = item.first_str(&["name", "displayName"]);
                let (workshop_id, source_url) =
                    json_item_links(item, &["workshopId", "workshop_id", "steamId"]);
                if !package_id.is_empty() {
                    parsed.append(&package_id, &name, &workshop_id, &source_url);
                } else if is_workshop_str(&workshop_id) && !loose.contains(&workshop_id) {
                    loose.push(workshop_id);
                }
            }
            _ => {}
        }
    }
    parsed.workshop_ids.extend(loose);
    Ok(parsed)
}

/// `_parse_rimcrow_json` 中字串或物件條目的處理。
fn append_rimcrow_item(parsed: &mut Parsed, item: &PyVal) {
    match item {
        PyVal::Str(s) => parsed.append(s, "", "", ""),
        PyVal::Dict(_) => {
            let (workshop_id, source_url) = json_item_links(item, &["workshop_id", "workshopId"]);
            parsed.append(
                &item.first_str(&["package_id"]),
                &item.first_str(&["name"]),
                &workshop_id,
                &source_url,
            );
        }
        _ => {}
    }
}

/// `_parse_rimcrow_json`。
fn parse_rimcrow_json(text: &str, stem: &str) -> Result<Parsed, String> {
    let data = json_loads(if text.is_empty() { "null" } else { text })?;
    let mut parsed = Parsed::new(FORMAT_RIMCROW_JSON, stem);
    let mut loose: Vec<String> = Vec::new();
    if let PyVal::List(items) = &data {
        for item in items {
            append_rimcrow_item(&mut parsed, item);
        }
    } else if let PyVal::Dict(_) = &data {
        if let Some(ids) = data.get("package_ids") {
            for package_id in ids.items()?.iter() {
                parsed.append(&package_id.to_py_str(), "", "", "");
            }
        }
        if let Some(modlist) = data.get("modlist") {
            for item in modlist.items()?.iter() {
                append_rimcrow_item(&mut parsed, item);
            }
        }
        if let Some(names @ PyVal::Dict(_)) = data.get("mod_names") {
            for index in 0..parsed.package_ids.len() {
                if parsed.mod_names[index].is_empty() {
                    let name = names.first_str(&[parsed.package_ids[index].as_str()]);
                    parsed.mod_names[index] = py_strip(&name).to_string();
                }
            }
        }
        if let Some(ids) = data.get("workshop_ids") {
            for workshop_id in ids.items()?.iter() {
                let value = py_strip(&workshop_id.to_py_str()).to_string();
                if !value.is_empty()
                    && !loose.contains(&value)
                    && !parsed.workshop_ids.contains(&value)
                {
                    loose.push(value);
                }
            }
        }
    }
    if parsed.package_ids.is_empty() && parsed.workshop_ids.is_empty() && loose.is_empty() {
        parsed.errors.push("No valid mods found in JSON".into());
    }
    parsed.workshop_ids.extend(loose);
    Ok(parsed)
}

/// `_parse_plain_text`。
fn parse_plain_text(text: &str, stem: &str) -> Parsed {
    let mut parsed = Parsed::new(FORMAT_PLAIN_TEXT, stem);
    let mut loose: Vec<String> = Vec::new();
    let headers = [
        "Created with RimSort ",
        "RimWorld game version this list was created for:",
        "Total # of mods:",
    ];
    for line in py_splitlines(text) {
        if line.is_empty()
            || line.starts_with('#')
            || line.starts_with("//")
            || headers.iter().any(|h| line.starts_with(h))
        {
            continue;
        }
        if let Some((package_id, name, workshop_id, source_url)) =
            parse_rimsort_clipboard_line(line)
        {
            parsed.append(&package_id, &name, &workshop_id, &source_url);
            continue;
        }
        let line = line
            .split_once('#')
            .map_or(line, |(before, _)| py_strip(before));
        let workshop_id = extract_workshop_id(line);
        if !workshop_id.is_empty() {
            if !loose.contains(&workshop_id) && !parsed.workshop_ids.contains(&workshop_id) {
                loose.push(workshop_id);
            }
        } else if line.contains('.') || line.starts_with("ludeon.") {
            parsed.append(line, "", "", "");
        } else {
            parsed
                .warnings
                .push(format!("Skipped unrecognized line: {}", head(line, 50)));
        }
    }
    if parsed.package_ids.is_empty() && loose.is_empty() {
        parsed
            .errors
            .push("No valid package IDs or workshop IDs found".into());
    }
    parsed.workshop_ids.extend(loose);
    parsed
}

/// `_parse_workshop_ids`。
fn parse_workshop_ids(text: &str, stem: &str) -> Parsed {
    let mut parsed = Parsed::new(FORMAT_WORKSHOP_IDS, stem);
    for line in py_splitlines(text).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let workshop_id = extract_workshop_id(line);
        if workshop_id.is_empty() {
            parsed
                .warnings
                .push(format!("Skipped invalid workshop ID: {}", head(line, 30)));
        } else if !parsed.workshop_ids.contains(&workshop_id) {
            parsed.workshop_ids.push(workshop_id);
        }
    }
    if parsed.workshop_ids.is_empty() {
        parsed.errors.push("No valid workshop IDs found".into());
    }
    parsed
}

/// 移植自 `parse_load_order_file`（`backend/load_order/parsers.py:616`）。
pub fn parse_load_order_file(file_path: Value) -> Result<Value, String> {
    let (format, text, name) = detect_load_order_format(&file_path)?;
    let stem = &name[..name.len() - py_suffix(&name).len()];
    let xml_input = et_input(&text).unwrap_or_default();
    let xml = || {
        let options = ParsingOptions {
            allow_dtd: true,
            ..ParsingOptions::default()
        };
        Document::parse_with_options(&xml_input, options).map_err(|e| format!("ParseError: {e}"))
    };
    let parsed = match format {
        FORMAT_MODSCONFIG => parse_modsconfig(xml()?.root_element(), stem),
        FORMAT_MODLIST | FORMAT_SAVEGAME => parse_listed_xml(xml()?.root_element(), stem, format),
        FORMAT_RML => parse_rml(xml()?.root_element(), stem),
        FORMAT_RIMPY_XML => parse_rimpy(xml()?.root_element(), stem),
        FORMAT_RIMSORT_JSON => parse_rimsort_json(&text, stem)?,
        FORMAT_RIMCROW_JSON => parse_rimcrow_json(&text, stem)?,
        FORMAT_WORKSHOP_IDS => parse_workshop_ids(&text, stem),
        _ => parse_plain_text(&text, stem),
    };
    Ok(parsed.dedupe().to_repr())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_values_follow_python() {
        let v = json_loads(r#"{"a": [1, -0, 1.5e3, NaN, "xé"], "a": 2, "b": null}"#).unwrap();
        assert_eq!(v.get("a"), Some(&PyVal::Int("2".into())));
        assert_eq!(v.repr(), "{'a': 2, 'b': None}");
        assert_eq!(
            json_loads("[1e400, -0, 0.1]").unwrap().repr(),
            "[inf, 0, 0.1]"
        );
        assert!(
            json_loads("[1,]")
                .unwrap_err()
                .starts_with("json.JSONDecodeError")
        );
        assert!(
            json_loads("[1] x")
                .unwrap_err()
                .starts_with("json.JSONDecodeError")
        );
        assert!(
            PyVal::Int("3".into())
                .items()
                .unwrap_err()
                .starts_with("TypeError")
        );
    }

    #[test]
    fn rimsort_clipboard_and_workshop_lines() {
        let entry =
            parse_rimsort_clipboard_line("Core [Ludeon.RimWorld][No URL specified]").unwrap();
        assert_eq!(
            entry,
            (
                "ludeon.rimworld".into(),
                "Core".into(),
                String::new(),
                String::new()
            )
        );
        let entry = parse_rimsort_clipboard_line("Git [g.m][https://github.com/a]").unwrap();
        assert_eq!(entry.3, "https://github.com/a");
        assert!(parse_rimsort_clipboard_line("[a.b][u]").is_none());
        assert_eq!(extract_workshop_id("x?id=\u{661}\u{662}"), "\u{661}\u{662}");
        assert_eq!(extract_workshop_id("123456"), "");
    }

    #[test]
    fn lone_surrogates_do_not_hide_private_use_chars() {
        let s = decode_json_string(r#""a\ud800b""#);
        assert_eq!(py_repr_str(&s), r"'a\ud800b'");
        assert_eq!(py_repr_str("\u{10f900}"), r"'\U0010f900'");
        assert_eq!(py_repr_str("\u{10ffff}"), r"'\U0010ffff'");
    }

    #[test]
    fn element_tree_find_and_text() {
        let doc = Document::parse(
            "<r><x><meta><a/></meta><meta><modIds><li>1</li></modIds></meta></x></r>",
        )
        .unwrap();
        let found = et_find(doc.root_element(), ".//meta/modIds").unwrap();
        assert_eq!(
            children(found, "li")
                .map(et_text_stripped)
                .collect::<Vec<_>>(),
            ["1"]
        );
        assert!(et_find(doc.root_element(), "./meta/modIds").is_none());
        let doc = Document::parse("<li><!-- c -->a<![CDATA[b]]><x/>c</li>").unwrap();
        assert_eq!(et_text(doc.root_element()).as_deref(), Some("ab"));
    }
}
