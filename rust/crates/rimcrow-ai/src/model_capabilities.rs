//! 模型 Token 預算預設（對應原版 `backend/ai/def_model_capabilities.py` 與 `settings.AIConfig`）。
//!
//! 判定邏輯與 `rust/model-capabilities-rs` 通過 gate 的移植一致（含 CPython 3.11 `urlparse`
//! 取 hostname 的細節）。

use regex::Regex;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

/// Python `str.strip()`：空白比 Rust 的 White_Space 多出 U+001C..U+001F。
fn py_strip(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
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

/// 對應原版 `is_local_openai_compatible_base`：本機或 `.local` 主機。
pub fn is_local_openai_compatible_base(base_url: &str) -> bool {
    let host = url_hostname(base_url)
        .ok()
        .flatten()
        .unwrap_or_default()
        .to_lowercase();
    matches!(host.as_str(), "127.0.0.1" | "localhost" | "0.0.0.0") || host.ends_with(".local")
}

// ---- 模型 Token 預算 ----

const DEFAULT_CONTEXT_WINDOW_TOKENS: u32 = 32_768;
const DEFAULT_OUTPUT_TOKENS: u32 = 4_096;
const LOCAL_CONTEXT_WINDOW_TOKENS: u32 = 32_768;
const LOCAL_OUTPUT_TOKENS: u32 = 4_096;

const OPENAI_O_SERIES_MODEL_RE: &str = r"^o(?:1|3|4)(?:$|[-.].*)";
const OPENAI_REASONING_MODEL_RE: &str = r"^(?:gpt-5|o(?:1|3|4))(?:$|[-.].*)";

/// `MODEL_TOKEN_BUDGET_POLICIES`：（名稱、比對式、總窗口、預設輸出）。
#[rustfmt::skip]
const TOKEN_BUDGET_POLICIES: &[(&str, &[&str], u32, u32)] = &[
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
static COMPILED_POLICIES: LazyLock<Vec<(&str, Vec<Regex>, u32, u32)>> = LazyLock::new(|| {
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

/// 模型 Token 預算預設。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenBudget {
    pub name: &'static str,
    pub context_window_tokens: u32,
    pub default_output_tokens: u32,
}

/// 對應原版 `resolve_model_token_budget`：本機端點優先，其次依模型名稱比對第一條規則。
pub fn resolve_model_token_budget(model: &str, base_url: &str) -> TokenBudget {
    let budget = |name, context_window_tokens, default_output_tokens| TokenBudget {
        name,
        context_window_tokens,
        default_output_tokens,
    };
    if is_local_openai_compatible_base(base_url) {
        return budget(
            "local-openai-compatible",
            LOCAL_CONTEXT_WINDOW_TOKENS,
            LOCAL_OUTPUT_TOKENS,
        );
    }
    // Python 的 IGNORECASE 讓 `i` 也對得上 U+0130、U+0131（Rust 的簡單大小寫折疊不含這兩者）。
    let normalized: String = py_strip(model)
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
            return budget(name, *window, *output);
        }
    }
    budget(
        "default",
        DEFAULT_CONTEXT_WINDOW_TOKENS,
        DEFAULT_OUTPUT_TOKENS,
    )
}

/// 對應原版 `AIConfig.resolved_max_output_tokens`：使用者明確設定（大於 0）優先，否則取模型預設；
/// provider 為 Ollama 且未填 base_url 時以 `http://127.0.0.1:11434` 判斷是否為本機。
pub fn resolved_max_output_tokens(
    provider: &str,
    model: &str,
    base_url: &str,
    explicit: Option<u32>,
) -> u32 {
    if let Some(n) = explicit.filter(|n| *n > 0) {
        return n;
    }
    let base_url = if base_url.is_empty() && provider.trim().to_lowercase() == "ollama" {
        "http://127.0.0.1:11434"
    } else {
        base_url
    };
    resolve_model_token_budget(model, base_url).default_output_tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_output_wins_then_model_budget() {
        assert_eq!(
            resolved_max_output_tokens("openai", "gpt-4o", "", Some(1234)),
            1234
        );
        assert_eq!(
            resolved_max_output_tokens("openai", "gpt-4o", "https://api.openai.com/v1", Some(0)),
            16_384
        );
        assert_eq!(
            resolved_max_output_tokens("openai", "unknown", "https://x.example/v1", None),
            4_096
        );
    }

    #[test]
    fn local_endpoints_use_local_budget() {
        assert_eq!(
            resolved_max_output_tokens("Ollama", "deepseek-v4", "", None),
            4_096
        );
        assert_eq!(
            resolved_max_output_tokens("openai", "deepseek-v4", "", None),
            384_000
        );
        assert_eq!(
            resolve_model_token_budget("gpt-5", "http://[::1]:8080").name,
            "openai-gpt5-modern"
        );
        assert_eq!(
            resolve_model_token_budget("gpt-5", "http://box.local/v1").name,
            "local-openai-compatible"
        );
    }
}
