//! 與原版 Python（3.11，Unicode 14）字串語意一致的小工具。

use serde_json::Value;

/// Python `str.strip()`：空白比 Rust `trim` 多出 U+001C..U+001F。
pub fn py_strip(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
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

/// Python `re` 的 `\d` 與 `int()` 認得的十進位數字值；不是則為 `None`。
pub fn decimal_value(c: char) -> Option<u32> {
    let n = c as u32;
    let i = DECIMAL_ZEROS.partition_point(|z| *z <= n).checked_sub(1)?;
    let value = n - DECIMAL_ZEROS[i];
    (value < 10).then_some(value)
}

/// Python `str.isprintable`（單一非 ASCII 字元）。
fn py_isprintable(c: char) -> bool {
    use unicode_properties::{GeneralCategory as G, UnicodeGeneralCategory};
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
pub fn py_str_value(v: &Value) -> String {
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

/// Python `str(value or "")`：假值（None、False、0、空字串、空容器）得空字串。
pub fn py_str_or_empty(v: &Value) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn str_matches_python() {
        assert_eq!(py_str_or_empty(&json!(false)), "");
        assert_eq!(py_str_or_empty(&json!(0.0)), "");
        assert_eq!(py_str_or_empty(&json!(true)), "True");
        assert_eq!(py_str_or_empty(&json!(1e20)), "1e+20");
        assert_eq!(py_str_or_empty(&json!(0.5)), "0.5");
        assert_eq!(
            py_str_or_empty(&json!(["it's", null, {"k": 1}])),
            "[\"it's\", None, {'k': 1}]"
        );
    }

    #[test]
    fn strip_and_digits_follow_python_311() {
        assert_eq!(py_strip("\u{1c} a \u{1f}"), "a");
        assert_eq!(decimal_value('\u{ff15}'), Some(5));
        assert_eq!(decimal_value('\u{b2}'), None);
        // Kawi 數字（Unicode 15 新增）在 Python 3.11 不是數字。
        assert_eq!(decimal_value('\u{11f55}'), None);
    }
}
