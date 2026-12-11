//! `backend/ai/def_model_capabilities.py` 的 Rust 移植。
//!
//! 只改 `src/port.rs`；改簽名後執行 `rust-anything refresh`，再以 `rust-anything diff` 對照錄製結果。

#![forbid(unsafe_code)]

use regex::Regex;
use serde_json::{Value, json};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;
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

/// 超出 i64 的 Python `int` 由 bridge 包成 `{"$int": "<十進位>"}`。
fn big_int(v: &Value) -> Option<&str> {
    match v {
        Value::Object(map) if map.len() == 1 => map.get("$int")?.as_str(),
        _ => None,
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
        Value::Object(_) if big_int(v).is_some() => big_int(v).unwrap_or_default().to_string(),
        Value::Object(map) => {
            let inner: Vec<String> = map
                .iter()
                .map(|(k, x)| format!("{}: {}", py_repr_str(k), py_repr_value(x)))
                .collect();
            format!("{{{}}}", inner.join(", "))
        }
    }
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

/// `str(value or "").strip().lower()`。
fn normalize_key(v: &Value) -> String {
    let text = if truthy(v) {
        py_str_value(v)
    } else {
        String::new()
    };
    py_strip(&text).to_lowercase()
}

// ---- urllib.parse（CPython 3.11）----

/// Python `str.partition(sep)`。
fn partition(s: &str, sep: char) -> (&str, bool, &str) {
    match s.split_once(sep) {
        Some((head, tail)) => (head, true, tail),
        None => (s, false, ""),
    }
}

/// `ipaddress.ip_address(text)` 的分類：`Some(true)` 為 IPv4、`Some(false)` 為 IPv6、`None` 無效。
fn ip_kind(text: &str) -> Option<bool> {
    if text.parse::<Ipv4Addr>().is_ok() {
        return Some(true);
    }
    // IPv6 可帶 `%zone`；zone 不可為空也不可再含 `%`。
    let (address, has_zone, zone) = partition(text, '%');
    if has_zone && (zone.is_empty() || zone.contains('%')) {
        return None;
    }
    address.parse::<Ipv6Addr>().ok().map(|_| false)
}

/// `_check_bracketed_host`：錯誤時回傳 `Err`（原版拋出 `ValueError`）。
fn check_bracketed_host(hostname: &str) -> Result<(), ()> {
    if let Some(rest) = hostname.strip_prefix('v') {
        // `\Av[a-fA-F0-9]+\..+\Z`：`.` 不含換行。
        let (hex, has_dot, tail) = partition(rest, '.');
        let ok = has_dot
            && !hex.is_empty()
            && hex.chars().all(|c| c.is_ascii_hexdigit())
            && !tail.is_empty()
            && !tail.contains('\n');
        return if ok { Ok(()) } else { Err(()) };
    }
    match ip_kind(hostname) {
        Some(false) => Ok(()),
        _ => Err(()),
    }
}

/// `_check_bracketed_netloc`。
fn check_bracketed_netloc(netloc: &str) -> Result<(), ()> {
    let host_and_port = netloc.rsplit_once('@').map_or(netloc, |(_, h)| h);
    let (before, has_open, bracketed) = partition(host_and_port, '[');
    let hostname = if has_open {
        if !before.is_empty() {
            return Err(());
        }
        let (hostname, _, port) = partition(bracketed, ']');
        if !port.is_empty() && !port.starts_with(':') {
            return Err(());
        }
        hostname
    } else {
        partition(host_and_port, ':').0
    };
    check_bracketed_host(hostname)
}

/// `_checknetloc`：NFKC 正規化後出現 `/?#@:` 即拋錯。
fn check_netloc(netloc: &str) -> Result<(), ()> {
    if netloc.is_ascii() {
        return Ok(());
    }
    let n: String = netloc.chars().filter(|c| !"@:#?".contains(*c)).collect();
    let normalized: String = n.nfkc().collect();
    if n != normalized && normalized.contains(['/', '?', '#', '@', ':']) {
        return Err(());
    }
    Ok(())
}

/// `urlparse(text).hostname`；`Err` 代表 `urlparse` 拋出例外。
fn url_hostname(text: &str) -> Result<Option<String>, ()> {
    let url = text.trim_start_matches(|c: char| c <= ' ');
    let url: String = url
        .chars()
        .filter(|c| !matches!(c, '\t' | '\r' | '\n'))
        .collect();
    let mut rest = url.as_str();
    if let Some(i) = rest.find(':')
        && i > 0
        && rest.starts_with(|c: char| c.is_ascii_alphabetic())
        && rest[..i]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    {
        rest = &rest[i + 1..];
    }
    let mut netloc = "";
    if let Some(after) = rest.strip_prefix("//") {
        let end = after.find(['/', '?', '#']).unwrap_or(after.len());
        netloc = &after[..end];
        if netloc.contains('[') != netloc.contains(']') {
            return Err(());
        }
        if netloc.contains('[') {
            check_bracketed_netloc(netloc)?;
        }
    }
    check_netloc(netloc)?;

    // `_hostinfo` 與 `hostname`：zone 以外的部分轉小寫。
    let hostinfo = netloc.rsplit_once('@').map_or(netloc, |(_, h)| h);
    let (_, has_open, bracketed) = partition(hostinfo, '[');
    let hostname = if has_open {
        partition(bracketed, ']').0
    } else {
        partition(hostinfo, ':').0
    };
    if hostname.is_empty() {
        return Ok(None);
    }
    let (host, has_zone, zone) = partition(hostname, '%');
    let percent = if has_zone { "%" } else { "" };
    Ok(Some(format!("{}{percent}{zone}", host.to_lowercase())))
}

/// Port of `is_local_openai_compatible_base` (`backend/ai/def_model_capabilities.py:257`).
pub fn is_local_openai_compatible_base(base_url: String) -> Result<bool, String> {
    let host = url_hostname(&base_url)
        .ok()
        .flatten()
        .unwrap_or_default()
        .to_lowercase();
    Ok(matches!(host.as_str(), "127.0.0.1" | "localhost" | "0.0.0.0") || host.ends_with(".local"))
}

// ---- 模型 Token 預算 ----

const DEFAULT_CONTEXT_WINDOW_TOKENS: i64 = 32_768;
const DEFAULT_OUTPUT_TOKENS: i64 = 4_096;
const LOCAL_CONTEXT_WINDOW_TOKENS: i64 = 32_768;
const LOCAL_OUTPUT_TOKENS: i64 = 4_096;

const OPENAI_O_SERIES_MODEL_RE: &str = r"^o(?:1|3|4)(?:$|[-.].*)";
const OPENAI_REASONING_MODEL_RE: &str = r"^(?:gpt-5|o(?:1|3|4))(?:$|[-.].*)";

/// `MODEL_TOKEN_BUDGET_POLICIES`：（名稱、比對式、總窗口、預設輸出）。
#[rustfmt::skip]
const TOKEN_BUDGET_POLICIES: &[(&str, &[&str], i64, i64)] = &[
    ("openai-gpt55-gpt54", &[r"^gpt-5\.(?:4|5)(?:$|[-.].*)"], 1_050_000, 128_000),
    ("openai-gpt5-modern", &[r"^gpt-5(?:\.(?:1|2|3))?(?:$|[-.].*)"], 400_000, 128_000),
    ("openai-gpt41", &[r"^gpt-4\.1(?:$|[-.].*)"], 1_047_576, 32_768),
    ("openai-o-series", &[OPENAI_O_SERIES_MODEL_RE], 200_000, 100_000),
    ("openai-reasoning", &[OPENAI_REASONING_MODEL_RE], 128_000, 8_192),
    ("openai-gpt4o", &[r"^gpt-4o(?:$|[-.].*)"], 128_000, 16_384),
    ("openai-gpt4-turbo", &[r"^gpt-4[-.]turbo(?:$|[-.].*)", r"^chatgpt-4o"], 128_000, 4_096),
    ("openai-gpt35", &[r"^gpt-3\.5"], 16_384, 2_048),
    ("deepseek-v4", &[r"deepseek[-_.]?(?:v4|chat|reasoner)"], 1_000_000, 384_000),
    ("deepseek-v3-r1", &[r"deepseek[-_.]?(?:v3(?:\.?[12])?|r1)"], 128_000, 64_000),
    ("deepseek", &[r"deepseek"], 1_000_000, 384_000),
    ("qwen-long", &[r"qwen[-_.]?long"], 10_000_000, 64_000),
    ("qwen-1m", &[
        r"qwen3\.6[-_.]?(?:plus|flash)",
        r"qwen3\.5[-_.]?(?:plus|flash)",
        r"qwen[-_.]?(?:plus|flash|turbo)(?:$|[-_.].*)",
        r"qwen3[-_.]?coder[-_.]?(?:plus|flash)",
        r"qwen2\.5[-_.]?(?:72b|32b|14b|7b).*instruct",
    ], 1_000_000, 64_000),
    ("qwen3-max", &[r"qwen3\.6[-_.]?max|qwen3[-_.]?max"], 256_000, 64_000),
    ("qwen-max", &[r"qwen[-_.]?max"], 128_000, 32_000),
    ("qwen3-family", &[r"qwen3(?:\.5)?"], 256_000, 64_000),
    ("qwen", &[r"qwq", r"qwen"], 128_000, 8_192),
    ("kimi-k2", &[
        r"kimi[-_.]?k2(?:\.|[-_.])?(?:6|5|thinking|turbo|0905)",
        r"moonshot[-_.]?kimi[-_.]?k2",
    ], 256_000, 96_000),
    ("kimi", &[r"kimi", r"moonshot"], 128_000, 8_192),
    ("glm-latest", &[r"glm[-_.]?(?:5(?:\.1)?|4\.[5-9])"], 198_000, 128_000),
    ("glm", &[r"glm", r"zhipu"], 128_000, 8_192),
    ("doubao", &[r"doubao"], 256_000, 32_000),
    ("minimax", &[r"minimax"], 192_000, 32_000),
    ("claude-modern", &[r"claude[-_.]?(?:sonnet[-_.]?4|3[-_.]?7[-_.]?sonnet)"], 200_000, 64_000),
    ("claude-opus", &[r"claude[-_.]?opus[-_.]?4(?:[-_.]?1)?"], 200_000, 32_000),
    ("claude", &[r"claude"], 200_000, 8_192),
    ("gemini", &[r"gemini"], 1_048_576, 65_536),
    ("mistral", &[r"mistral"], 128_000, 8_192),
    ("local-common", &[r"llama", r"mixtral", r"yi[-_.]?"], LOCAL_CONTEXT_WINDOW_TOKENS, LOCAL_OUTPUT_TOKENS),
];

/// 編譯後的預算規則；比對式以 `(?i)` 對應原版的 `re.IGNORECASE`。
#[allow(clippy::type_complexity)]
static COMPILED_POLICIES: LazyLock<Vec<(&str, Vec<Regex>, i64, i64)>> = LazyLock::new(|| {
    TOKEN_BUDGET_POLICIES
        .iter()
        .map(|(name, patterns, window, output)| {
            let compiled = patterns
                .iter()
                .filter_map(|p| Regex::new(&format!("(?i){p}")).ok())
                .collect();
            (*name, compiled, *window, *output)
        })
        .collect()
});

fn budget(name: &str, window: i64, output: i64) -> Value {
    json!({
        "name": name,
        "context_window_tokens": window,
        "default_output_tokens": output,
    })
}

/// Port of `resolve_model_token_budget` (`backend/ai/def_model_capabilities.py:266`).
pub fn resolve_model_token_budget(model: String, base_url: String) -> Result<Value, String> {
    if is_local_openai_compatible_base(base_url)? {
        return Ok(budget(
            "local-openai-compatible",
            LOCAL_CONTEXT_WINDOW_TOKENS,
            LOCAL_OUTPUT_TOKENS,
        ));
    }
    // Python 的 IGNORECASE 讓 `i` 也對得上 U+0130、U+0131（Rust 的簡單大小寫折疊不含這兩者）。
    let normalized: String = py_strip(&model)
        .chars()
        .map(|c| {
            if matches!(c, '\u{130}' | '\u{131}') {
                'i'
            } else {
                c
            }
        })
        .collect();
    for (name, patterns, window, output) in COMPILED_POLICIES.iter() {
        if patterns.iter().any(|p| p.is_match(&normalized)) {
            return Ok(budget(name, *window, *output));
        }
    }
    Ok(budget(
        "default",
        DEFAULT_CONTEXT_WINDOW_TOKENS,
        DEFAULT_OUTPUT_TOKENS,
    ))
}

/// Port of `normalize_reasoning_effort` (`backend/ai/def_model_capabilities.py:295`).
pub fn normalize_reasoning_effort(value: Value) -> Result<String, String> {
    let normalized = normalize_key(&value);
    Ok(match normalized.as_str() {
        "minimal" | "low" => "low",
        "medium" => "medium",
        "high" => "high",
        "xhigh" | "max" => "xhigh",
        _ => "auto",
    }
    .to_string())
}

/// Port of `normalize_reasoning_mode` (`backend/ai/def_model_capabilities.py:311`).
pub fn normalize_reasoning_mode(value: Value) -> Result<String, String> {
    let normalized = normalize_key(&value);
    Ok(match normalized.as_str() {
        "off" | "disable" | "disabled" | "false" | "0" => "off",
        "low" => "low",
        "medium" => "medium",
        "high" => "high",
        "xhigh" | "max" => "xhigh",
        _ => "auto",
    }
    .to_string())
}
