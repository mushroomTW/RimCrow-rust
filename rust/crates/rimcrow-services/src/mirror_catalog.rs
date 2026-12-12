//! GitHub 動態鏡像節點目錄與健康探測（對齊原版 `mgr_github.py` 的
//! `refresh_github_mirror_catalog` / `probe_github_mirror` / `_probe_mirror_url`）。
//!
//! 每個來源保存最近一次成功抓取的快照，7 天內的快照都會參與合併（同原版 `source_snapshots`）。

use crate::network::{github_url_capability, render_mirror_url};
use futures_util::StreamExt;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::IpAddr;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const CATALOG_SOURCES: &[(&str, &[&str])] = &[
    (
        "ghproxy_next",
        &[
            "https://raw.githubusercontent.com/hubporg/ghproxy-next/main/components/nodes.ts",
            "https://cdn.jsdelivr.net/gh/hubporg/ghproxy-next@main/components/nodes.ts",
        ],
    ),
    (
        "hiwiki",
        &["https://git.hiwiki.org/data/mirror-speeds.json?client=rimcrow"],
    ),
];

pub const PROBE_TARGETS: &[(&str, &str)] = &[
    ("web", "https://github.com/octocat/Hello-World"),
    (
        "raw",
        "https://raw.githubusercontent.com/octocat/Hello-World/master/README",
    ),
    (
        "archive",
        "https://codeload.github.com/octocat/Hello-World/zip/refs/heads/master",
    ),
    ("api", "https://api.github.com/repos/octocat/Hello-World"),
    (
        "gist",
        "https://gist.githubusercontent.com/octocat/9257657/raw",
    ),
    (
        "git_clone",
        "https://github.com/octocat/Hello-World.git/info/refs?service=git-upload-pack",
    ),
    (
        "release_asset",
        "https://github.com/NVIDIA/cccl/releases/download/v3.2.0/cccl-src-v3.2.0.zip",
    ),
    (
        "lfs_media",
        "https://media.githubusercontent.com/media/onnx/models/main/validated/vision/classification/mnist/model/mnist-12.onnx",
    ),
];

pub const HEALTH_SECONDS: f64 = 12.0 * 3600.0;
pub const SUPPORT_SECONDS: f64 = 30.0 * 86400.0;
const GITHUB_HOSTS: &[&str] = &[
    "github.com",
    "www.github.com",
    "raw.githubusercontent.com",
    "codeload.github.com",
    "api.github.com",
    "gist.github.com",
    "gist.githubusercontent.com",
    "media.githubusercontent.com",
];

/// 單一能力的探測結果；`status` 於 support 為 supported/unsupported/unknown，
/// 於 health 為 valid/invalid/unknown。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProbeState {
    pub status: String,
    pub reason: String,
    pub http_status: Option<u16>,
    pub latency_ms: Option<u64>,
    pub checked_at: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MirrorNode {
    pub id: String,
    pub label: String,
    pub url_template: String,
    pub url_mode: String,
    pub sources: Vec<String>,
    pub remote_status: String,
    pub remote_latency_ms: Option<f64>,
    pub remote_speed_mbps: Option<f64>,
    pub support: BTreeMap<String, ProbeState>,
    pub health: BTreeMap<String, ProbeState>,
    pub capabilities: Vec<String>,
    pub health_status: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MirrorCatalog {
    pub schema_version: u32,
    pub status: String,
    pub mirrors: Vec<MirrorNode>,
    pub updated_at: f64,
    pub source_errors: Vec<(String, String)>,
    /// 各來源最近一次成功抓取的節點與時間。
    pub source_snapshots: BTreeMap<String, SourceSnapshot>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SourceSnapshot {
    pub nodes: Vec<MirrorNode>,
    pub updated_at: f64,
}

/// 來源快照的有效期限（原版 7 天）。
const SNAPSHOT_SECONDS: f64 = 7.0 * 86400.0;

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// 原版 `_valid_mirror_template`：公開 HTTPS、恰含一個 `{url}`、主機不可為內網。
pub fn valid_mirror_template(template: &str) -> bool {
    let rest = template.replace("{url}", "");
    if template.matches("{url}").count() != 1 || rest.contains(['{', '}', '\r', '\n']) {
        return false;
    }
    let Ok(u) = reqwest::Url::parse(&template.replace("{url}", "x")) else {
        return false;
    };
    let host = u
        .host_str()
        .unwrap_or("")
        .trim_matches(['[', ']'])
        .to_string();
    if u.scheme() != "https"
        || host.is_empty()
        || !u.username().is_empty()
        || u.password().is_some()
        || u.fragment().is_some()
        || !host.contains('.')
    {
        return false;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => {
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_broadcast()
                || ip.is_documentation())
        }
        Ok(IpAddr::V6(ip)) => !(ip.is_loopback() || ip.is_unspecified()),
        Err(_) => {
            host.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
                && ![".local", ".localhost", ".internal"]
                    .iter()
                    .any(|s| host.ends_with(s))
        }
    }
}

fn node_id(template: &str, mode: &str) -> String {
    hex::encode(Sha256::digest(format!("{template}|{mode}").as_bytes()))[..16].to_string()
}

fn host_of(template: &str) -> String {
    reqwest::Url::parse(&template.replace("{url}", "x"))
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_default()
}

/// 原版 `_parse_ghproxy_next_nodes`：從 nodes.ts 擷取所有 `value: "..."`。
pub fn parse_ghproxy_next_nodes(text: &str) -> Result<Vec<MirrorNode>, String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(pos) = rest.find("value") {
        rest = &rest[pos + 5..];
        let trimmed = rest.trim_start();
        let Some(after_colon) = trimmed.strip_prefix(':') else {
            continue;
        };
        let after_colon = after_colon.trim_start();
        let Some(quote) = after_colon
            .chars()
            .next()
            .filter(|c| *c == '"' || *c == '\'')
        else {
            continue;
        };
        let body = &after_colon[1..];
        let Some(end) = body.find(quote) else {
            break;
        };
        let mut base = body[..end].trim().trim_end_matches('/').to_string();
        if !base.contains("://") {
            base = format!("https://{base}");
        }
        let template = format!("{base}/{{url}}");
        if valid_mirror_template(&template) {
            out.push(MirrorNode {
                label: host_of(&template),
                url_template: template,
                url_mode: "full_url".into(),
                sources: vec!["ghproxy_next".into()],
                remote_status: "unknown".into(),
                ..Default::default()
            });
        }
    }
    if out.is_empty() {
        return Err("GitHub 動態節點清單格式已變化或沒有有效節點".into());
    }
    Ok(out)
}

/// 原版 `_parse_hiwiki_nodes`。
pub fn parse_hiwiki_nodes(payload: &serde_json::Value) -> Result<Vec<MirrorNode>, String> {
    let list = payload
        .get("mirrors")
        .and_then(|v| v.as_array())
        .ok_or("HiWiki 鏡像清單格式不正確")?;
    let mut out = Vec::new();
    for item in list.iter().filter(|v| v.is_object()) {
        let s = |k: &str| {
            item.get(k)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string()
        };
        let template = format!("{}/{{url}}", s("base").trim_end_matches('/'));
        if !valid_mirror_template(&template) {
            continue;
        }
        let mode = match item.get("pathPrefix").and_then(|v| v.as_str()) {
            Some("https://github.com") => "full_url",
            Some("github.com") => "github_host_path",
            Some("") => "github_path",
            _ => continue,
        };
        let state = s("status").to_lowercase();
        let remote_status = if ["ok", "healthy", "available", "up"].contains(&state.as_str()) {
            "ok"
        } else if [
            "failed",
            "error",
            "invalid",
            "offline",
            "down",
            "unavailable",
        ]
        .contains(&state.as_str())
        {
            "failed"
        } else {
            "unknown"
        };
        let label = match s("label") {
            l if l.is_empty() => host_of(&template),
            l => l.chars().take(100).collect(),
        };
        out.push(MirrorNode {
            label,
            url_template: template,
            url_mode: mode.into(),
            sources: vec!["hiwiki".into()],
            remote_status: remote_status.into(),
            remote_latency_ms: item.get("latency").and_then(|v| v.as_f64()),
            remote_speed_mbps: item.get("speed").and_then(|v| v.as_f64()),
            ..Default::default()
        });
    }
    if !list.is_empty() && out.is_empty() {
        return Err("HiWiki 鏡像清單沒有可識別的節點".into());
    }
    Ok(out)
}

/// 原版 `_merge_mirror_nodes`：任一來源回報失敗的節點剔除；同節點合併來源並沿用舊探測結果；
/// 依遠端狀態、速度、延遲排序，最多 150 個。
pub fn merge_mirror_nodes(groups: &[Vec<MirrorNode>], previous: &[MirrorNode]) -> Vec<MirrorNode> {
    let key = |n: &MirrorNode| (n.url_template.clone(), n.url_mode.clone());
    let failed: HashSet<_> = groups
        .iter()
        .flatten()
        .filter(|n| n.remote_status == "failed")
        .map(key)
        .collect();
    let old: HashMap<_, _> = previous.iter().map(|n| (key(n), n)).collect();
    let mut items: Vec<&MirrorNode> = groups.iter().flatten().collect();
    items.sort_by_key(|n| n.remote_status != "ok");
    let mut merged: Vec<MirrorNode> = Vec::new();
    for item in items {
        let k = key(item);
        if failed.contains(&k) || !valid_mirror_template(&k.0) {
            continue;
        }
        if let Some(existing) = merged.iter_mut().find(|n| key(n) == k) {
            let mut all: Vec<String> = existing
                .sources
                .iter()
                .chain(&item.sources)
                .cloned()
                .collect();
            all.sort();
            all.dedup();
            existing.sources = all;
            continue;
        }
        let mut node = item.clone();
        node.id = node_id(&k.0, &k.1);
        if let Some(cached) = old.get(&k) {
            node.support = cached.support.clone();
            node.health = cached.health.clone();
        }
        merged.push(node);
    }
    merged.sort_by(|a, b| {
        (a.remote_status != "ok")
            .cmp(&(b.remote_status != "ok"))
            .then_with(|| {
                b.remote_speed_mbps
                    .unwrap_or(0.0)
                    .total_cmp(&a.remote_speed_mbps.unwrap_or(0.0))
            })
            .then_with(|| {
                a.remote_latency_ms
                    .unwrap_or(1e9)
                    .total_cmp(&b.remote_latency_ms.unwrap_or(1e9))
            })
            .then_with(|| a.label.cmp(&b.label))
    });
    merged.truncate(150);
    merged
}

/// 依能力判斷回應內容是否真的是請求的 GitHub 資源（原版 `_probe_mirror_url` 的判斷段）。
pub fn probe_body_valid(capability: &str, target: &str, content_type: &str, body: &[u8]) -> bool {
    let lower: Vec<u8> = body
        .iter()
        .skip_while(|b| b.is_ascii_whitespace())
        .map(u8::to_ascii_lowercase)
        .collect();
    let contains = |hay: &[u8], needle: &[u8]| hay.windows(needle.len()).any(|w| w == needle);
    let is_html = content_type.contains("text/html")
        || lower.starts_with(b"<!doctype html")
        || lower.starts_with(b"<html");
    match capability {
        "api" => content_type.contains("json") && contains(body, b"octocat/Hello-World"),
        "git_clone" => contains(body, b"# service=git-upload-pack"),
        "web" => {
            let repo_path = reqwest::Url::parse(target)
                .map(|u| u.path().trim_matches('/').to_string())
                .unwrap_or_default();
            is_html
                && contains(body, b"octolytics-dimension-repository_nwo")
                && contains(body, repo_path.as_bytes())
                && !contains(&lower, b"captcha")
        }
        "archive" | "release_asset" => body.starts_with(b"PK\x03\x04"),
        _ => !body.is_empty() && !is_html,
    }
}

/// 探測單一鏡像對單一 GitHub 資源的支援狀態（support 語意）。
pub async fn probe_mirror_url(
    client: &Client,
    template: &str,
    target: &str,
    mode: &str,
) -> ProbeState {
    let mirror_url = render_mirror_url(template, target, mode);
    let mut state = ProbeState {
        checked_at: now(),
        ..Default::default()
    };
    if mirror_url.is_empty() || !valid_mirror_template(template) {
        state.status = "unsupported".into();
        state.reason = "鏡像地址或資源類型不匹配".into();
        return state;
    }
    let capability = github_url_capability(target).unwrap_or("raw");
    let max_body = if capability == "web" { 65536 } else { 8192 };
    let started = Instant::now();
    let resp = client
        .get(&mirror_url)
        .header("Range", format!("bytes=0-{}", max_body - 1))
        .header("Accept-Encoding", "identity")
        .timeout(Duration::from_secs(20))
        .send()
        .await;
    let resp = match resp {
        Ok(r) => r,
        Err(e) => {
            state.status = "unknown".into();
            state.reason = e.to_string();
            return state;
        }
    };
    let status = resp.status().as_u16();
    state.http_status = Some(status);
    state.latency_ms = Some(started.elapsed().as_millis() as u64);
    if status != 200 && status != 206 {
        state.status = if [401, 403, 408, 429].contains(&status) || status >= 500 {
            "unknown"
        } else {
            "unsupported"
        }
        .into();
        state.reason = "服務回傳 HTTP 錯誤".into();
        return state;
    }
    if resp
        .url()
        .host_str()
        .is_some_and(|h| GITHUB_HOSTS.contains(&h.to_ascii_lowercase().as_str()))
    {
        state.status = "unsupported".into();
        state.reason = "節點跳回原站，未提供鏡像存取".into();
        return state;
    }
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_lowercase();
    let mut body = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        match chunk {
            Ok(c) => body.extend_from_slice(&c),
            Err(e) => {
                state.status = "unknown".into();
                state.reason = e.to_string();
                return state;
            }
        }
        if body.len() >= max_body {
            break;
        }
    }
    body.truncate(max_body);
    if probe_body_valid(capability, target, &content_type, &body) {
        state.status = "supported".into();
    } else {
        state.status = "unsupported".into();
        state.reason = "回傳內容與請求資源不符".into();
    }
    state
}

fn health_of(support: &ProbeState) -> ProbeState {
    ProbeState {
        status: match support.status.as_str() {
            "supported" => "valid",
            "unsupported" => "invalid",
            _ => "unknown",
        }
        .into(),
        ..support.clone()
    }
}

/// 原版 `probe_github_mirror`：對所有探測目標檢查一個（自訂）鏡像，回傳（能力, support）清單。
pub async fn probe_github_mirror(
    client: &Client,
    template: &str,
    mode: &str,
) -> Result<Vec<(String, ProbeState)>, String> {
    if !valid_mirror_template(template) {
        return Err("鏡像地址必須為包含一個 {url} 的公開 HTTPS 地址".into());
    }
    if !["full_url", "github_host_path", "github_path"].contains(&mode) {
        return Err("鏡像地址格式無效".into());
    }
    let jobs = PROBE_TARGETS.iter().map(|(name, target)| async move {
        (
            name.to_string(),
            probe_mirror_url(client, template, target, mode).await,
        )
    });
    Ok(futures_util::future::join_all(jobs).await)
}

async fn fetch_source(client: &Client, urls: &[&str]) -> Result<String, String> {
    let mut last = "來源取得失敗".to_string();
    for url in urls {
        let res = async {
            let resp = client
                .get(*url)
                .header("Accept", "application/json, text/plain")
                .timeout(Duration::from_secs(25))
                .send()
                .await
                .and_then(|r| r.error_for_status())
                .map_err(|e| e.to_string())?;
            let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
            if bytes.len() > 1024 * 1024 {
                return Err("鏡像清單超過 1 MB 限制".to_string());
            }
            String::from_utf8(bytes.to_vec())
                .map(|s| s.trim_start_matches('\u{feff}').to_string())
                .map_err(|e| e.to_string())
        }
        .await;
        match res {
            Ok(t) => return Ok(t),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// 原版 `refresh_github_mirror_catalog`：抓取兩個來源、合併，並對前 `probe_limit` 個節點
/// 補探測過期的能力，最後計算 capabilities 與 health_status。
pub async fn refresh_catalog(
    client: &Client,
    previous: &MirrorCatalog,
    probe_limit: usize,
) -> MirrorCatalog {
    let mut snapshots = previous.source_snapshots.clone();
    let mut errors = Vec::new();
    for (id, urls) in CATALOG_SOURCES {
        let parsed = fetch_source(client, urls).await.and_then(|text| {
            if *id == "hiwiki" {
                serde_json::from_str(&text)
                    .map_err(|e| e.to_string())
                    .and_then(|v| parse_hiwiki_nodes(&v))
            } else {
                parse_ghproxy_next_nodes(&text)
            }
        });
        match parsed {
            Ok(nodes) => {
                snapshots.insert(
                    id.to_string(),
                    SourceSnapshot {
                        nodes,
                        updated_at: now(),
                    },
                );
            }
            Err(e) => errors.push((id.to_string(), e)),
        }
    }
    let fetched = errors.len() < CATALOG_SOURCES.len();
    let t0 = now();
    let groups: Vec<Vec<MirrorNode>> = snapshots
        .values()
        .filter(|s| t0 - s.updated_at < SNAPSHOT_SECONDS)
        .map(|s| s.nodes.clone())
        .collect();
    let mut mirrors = merge_mirror_nodes(&groups, &previous.mirrors);
    let limit = probe_limit.clamp(1, 48);
    let t = now();
    let mut jobs = Vec::new();
    for (idx, node) in mirrors.iter().take(limit).enumerate() {
        for (name, target) in PROBE_TARGETS {
            let fresh = |m: &BTreeMap<String, ProbeState>, secs: f64| {
                m.get(*name)
                    .is_some_and(|s| s.checked_at > 0.0 && t - s.checked_at < secs)
            };
            if fresh(&node.support, SUPPORT_SECONDS) && fresh(&node.health, HEALTH_SECONDS) {
                continue;
            }
            let (tpl, mode) = (node.url_template.clone(), node.url_mode.clone());
            jobs.push(async move {
                (
                    idx,
                    name.to_string(),
                    probe_mirror_url(client, &tpl, target, &mode).await,
                )
            });
        }
    }
    let results: Vec<_> = futures_util::stream::iter(jobs)
        .buffer_unordered(12)
        .collect()
        .await;
    for (idx, name, state) in results {
        let node = &mut mirrors[idx];
        node.health.insert(name.clone(), health_of(&state));
        node.support.insert(name, state);
    }
    for node in &mut mirrors {
        node.capabilities = PROBE_TARGETS
            .iter()
            .filter(|(k, _)| {
                node.support
                    .get(*k)
                    .is_some_and(|s| s.status == "supported")
            })
            .map(|(k, _)| k.to_string())
            .collect();
        let valid = node.health.values().any(|s| s.status == "valid");
        node.health_status = if valid {
            "success"
        } else if node.health.is_empty() {
            "unknown"
        } else {
            "failed"
        }
        .into();
    }
    MirrorCatalog {
        schema_version: 2,
        status: if mirrors.is_empty() { "error" } else { "ready" }.into(),
        updated_at: if fetched { now() } else { previous.updated_at },
        mirrors,
        source_errors: errors,
        source_snapshots: snapshots,
    }
}

/// 讀取快取的動態目錄（`data/cache/github_mirror_catalog.json`），丟棄樣板不合格的節點。
pub fn load_catalog(path: &Path) -> MirrorCatalog {
    let mut cat: MirrorCatalog = std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    cat.mirrors
        .retain(|n| valid_mirror_template(&n.url_template));
    cat
}

pub fn save_catalog(path: &Path, cat: &MirrorCatalog) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(
        &tmp,
        serde_json::to_string_pretty(cat).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// 原版 `_node_supports`：有 support 紀錄時必須包含該能力，且狀態不可為不支援。
pub fn node_supports(node: &MirrorNode, capability: &str) -> bool {
    if !node.support.is_empty() && !node.support.contains_key(capability) {
        return false;
    }
    node.support
        .get(capability)
        .is_none_or(|s| s.status != "unsupported" && s.status != "invalid")
}

/// 原版 `_node_is_healthy`（動態節點）：valid 且未過期才算健康；strict 時未知視為不健康。
pub fn node_is_healthy(node: &MirrorNode, capability: &str, strict: bool) -> bool {
    match node
        .health
        .get(capability)
        .map(|s| (s.status.as_str(), s.checked_at))
    {
        Some(("valid", checked)) => checked == 0.0 || now() - checked < HEALTH_SECONDS,
        Some(("invalid", _)) => false,
        _ => !strict,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn template_validation_rejects_private_and_bad_hosts() {
        assert!(valid_mirror_template("https://gh.example.com/{url}"));
        assert!(!valid_mirror_template("http://gh.example.com/{url}"));
        assert!(!valid_mirror_template("https://192.168.1.2/{url}"));
        assert!(!valid_mirror_template("https://box.local/{url}"));
        assert!(!valid_mirror_template("https://a.com/{url}/{url}"));
        assert!(!valid_mirror_template("https://localhost/{url}"));
    }

    #[test]
    fn parses_both_sources_and_merges() {
        let ts = r#"export const nodes = [{ label: "A", value: "https://a.example.com/" }, { value: 'b.example.org' }]"#;
        let a = parse_ghproxy_next_nodes(ts).unwrap();
        assert_eq!(a.len(), 2);
        assert_eq!(a[1].url_template, "https://b.example.org/{url}");
        let hw = json!({"mirrors": [
            {"base": "https://a.example.com", "pathPrefix": "https://github.com", "status": "ok", "speed": 5.0},
            {"base": "https://b.example.org", "pathPrefix": "https://github.com", "status": "down"},
            {"base": "https://c.example.net", "pathPrefix": "", "status": "ok", "speed": 9.0},
            {"base": "https://d.example.net", "pathPrefix": "weird"}
        ]});
        let b = parse_hiwiki_nodes(&hw).unwrap();
        assert_eq!(b.len(), 3);
        let merged = merge_mirror_nodes(&[a, b], &[]);
        let templates: Vec<_> = merged.iter().map(|n| n.url_template.as_str()).collect();
        // b 被回報失敗而剔除；ok 節點依速度排序；同節點合併來源。
        assert_eq!(
            templates,
            vec!["https://c.example.net/{url}", "https://a.example.com/{url}"]
        );
        let a_node = merged
            .iter()
            .find(|n| n.url_template == "https://a.example.com/{url}" && n.url_mode == "full_url")
            .unwrap();
        assert_eq!(
            a_node.sources,
            vec!["ghproxy_next".to_string(), "hiwiki".to_string()]
        );
        assert_eq!(a_node.id.len(), 16);
    }

    #[test]
    fn probe_body_rules() {
        assert!(probe_body_valid(
            "archive",
            "",
            "application/zip",
            b"PK\x03\x04rest"
        ));
        assert!(!probe_body_valid(
            "raw",
            "",
            "text/html",
            b"<html>proxy home</html>"
        ));
        assert!(probe_body_valid("raw", "", "text/plain", b"Hello World!"));
        assert!(probe_body_valid(
            "api",
            "",
            "application/json",
            br#"{"full_name":"octocat/Hello-World"}"#
        ));
        assert!(!probe_body_valid(
            "web",
            "https://github.com/octocat/Hello-World",
            "text/html",
            b"<html>octolytics-dimension-repository_nwo octocat/Hello-World captcha</html>"
        ));
    }

    #[test]
    fn support_and_health_rules() {
        let mut n = MirrorNode::default();
        assert!(node_supports(&n, "raw"));
        assert!(!node_is_healthy(&n, "raw", true));
        assert!(node_is_healthy(&n, "raw", false));
        n.support.insert(
            "raw".into(),
            ProbeState {
                status: "supported".into(),
                ..Default::default()
            },
        );
        assert!(!node_supports(&n, "archive"));
        n.health.insert(
            "raw".into(),
            ProbeState {
                status: "valid".into(),
                checked_at: now(),
                ..Default::default()
            },
        );
        assert!(node_is_healthy(&n, "raw", true));
    }
}

#[cfg(test)]
mod live_tests {
    /// 實連網路：`cargo test -p rimcrow-services mirror_live -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn mirror_live_refresh() {
        let client = reqwest::Client::new();
        let cat = super::refresh_catalog(&client, &Default::default(), 2).await;
        println!(
            "nodes={} errors={:?} healthy={}",
            cat.mirrors.len(),
            cat.source_errors,
            cat.mirrors
                .iter()
                .filter(|n| n.health_status == "success")
                .count()
        );
        for n in cat.mirrors.iter().take(2) {
            println!("{} {} caps={:?}", n.label, n.url_template, n.capabilities);
        }
        assert!(!cat.mirrors.is_empty());
    }
}
