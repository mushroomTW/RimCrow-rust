//! HTTP/SOCKS 代理建構、分塊串流下載、GitHub/GitLab 倉庫與 Release 解析及藍奏雲網址解析。

use crate::ServiceError;
use reqwest::{Client, Proxy};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

/// HTTP/SOCKS 代理模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyMode {
    Direct,
    #[default]
    System,
    Custom,
}

impl ProxyMode {
    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "direct" => Self::Direct,
            "custom" => Self::Custom,
            _ => Self::System,
        }
    }
}

/// 代理設定。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ProxyConfig {
    pub mode: ProxyMode,
    pub custom_url: String,
}

/// 依代理設定建立非同步 `reqwest::Client`。
pub fn build_http_client(
    proxy_cfg: &ProxyConfig,
    timeout_secs: u64,
) -> Result<Client, ServiceError> {
    let mut builder = Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent("RimCrow-Rust/0.1");

    match proxy_cfg.mode {
        ProxyMode::Direct => {
            builder = builder.no_proxy();
        }
        ProxyMode::Custom if !proxy_cfg.custom_url.trim().is_empty() => {
            let proxy = Proxy::all(proxy_cfg.custom_url.trim())?;
            builder = builder.proxy(proxy);
        }
        _ => {}
    }
    Ok(builder.build()?)
}

/// 遠端 Git 託管平台。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitProvider {
    GitHub,
    GitLab,
    GitGud,
}

/// 遠端 Git 倉庫座標。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitRepoRef {
    pub provider: GitProvider,
    pub host: String,
    pub owner: String,
    pub repo_name: String,
    pub canonical_url: String,
}

/// 解析 GitHub / GitLab / GitGud 倉庫網址。
pub fn parse_git_repo_url(raw_url: &str) -> Option<GitRepoRef> {
    let trimmed = raw_url
        .trim()
        .trim_end_matches('/')
        .trim_end_matches(".git");
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))?;
    let mut parts = rest.split('/');
    let host = parts.next()?.to_ascii_lowercase();
    let owner = parts.next()?.trim();
    let repo = parts.next()?.trim();
    if owner.is_empty() || repo.is_empty() {
        return None;
    }
    let provider = if host.contains("github") {
        GitProvider::GitHub
    } else if host.contains("gitgud") {
        GitProvider::GitGud
    } else if host.contains("gitlab") {
        GitProvider::GitLab
    } else {
        return None;
    };
    Some(GitRepoRef {
        provider,
        host: host.clone(),
        owner: owner.to_string(),
        repo_name: repo.to_string(),
        canonical_url: format!("https://{host}/{owner}/{repo}"),
    })
}

/// 藍奏雲分享連結解析結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanzouShareLink {
    pub host: String,
    pub share_id: String,
    pub canonical_url: String,
}

/// 解析藍奏雲分享連結，驗證網域與分享代碼。
pub fn parse_lanzou_url(url: &str) -> Option<LanzouShareLink> {
    let trimmed = url.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))?;
    let mut parts = rest.splitn(2, '/');
    let host = parts.next()?.to_ascii_lowercase();
    if !host.contains("lanzou") && !host.contains("woozooo") {
        return None;
    }
    let share_id = parts
        .next()?
        .split(['?', '#'])
        .next()?
        .trim_matches('/')
        .to_string();
    if share_id.is_empty() {
        return None;
    }
    Some(LanzouShareLink {
        canonical_url: format!("https://{host}/{share_id}"),
        host,
        share_id,
    })
}

/// 判斷是否為藍奏雲分享連結。
pub fn is_lanzou_url(url: &str) -> bool {
    parse_lanzou_url(url).is_some()
}

/// GitHub Release 最新版本摘要（供應用程式更新檢查）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubReleaseInfo {
    pub tag_name: String,
    pub html_url: String,
    pub body: String,
}

/// 查詢指定 GitHub 倉庫最新 Release 資訊。
pub async fn fetch_latest_github_release(
    client: &Client,
    owner: &str,
    repo: &str,
) -> Result<GitHubReleaseInfo, ServiceError> {
    let url = format!("https://api.github.com/repos/{owner}/{repo}/releases/latest");
    let resp: Value = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(GitHubReleaseInfo {
        tag_name: resp["tag_name"].as_str().unwrap_or("").to_string(),
        html_url: resp["html_url"].as_str().unwrap_or("").to_string(),
        body: resp["body"].as_str().unwrap_or("").to_string(),
    })
}

/// 原版允許改走鏡像的 GitHub 下載主機。
const GITHUB_DOWNLOAD_HOSTS: [&str; 8] = [
    "github.com",
    "www.github.com",
    "raw.githubusercontent.com",
    "codeload.github.com",
    "api.github.com",
    "gist.github.com",
    "gist.githubusercontent.com",
    "media.githubusercontent.com",
];

/// 原版每次下載最多嘗試的鏡像數。
const GITHUB_MIRROR_MAX_CANDIDATES: usize = 3;

/// GitHub 下載鏡像節點（原版 `github_mirrors` 的自訂節點；網址樣板含一個 `{url}`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubMirror {
    pub id: String,
    #[serde(default)]
    pub label: String,
    pub url_template: String,
    /// `full_url`、`github_host_path` 或 `github_path`。
    #[serde(default = "default_url_mode")]
    pub url_mode: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_url_mode() -> String {
    "full_url".into()
}

fn default_true() -> bool {
    true
}

/// 原版內建的 GH-Proxy 節點與其支援的下載類型。
fn builtin_mirror() -> (GithubMirror, &'static [&'static str]) {
    (
        GithubMirror {
            id: "gh_proxy".into(),
            label: "GH-Proxy".into(),
            url_template: "https://gh-proxy.org/{url}".into(),
            url_mode: "full_url".into(),
            enabled: true,
        },
        &[
            "raw",
            "archive",
            "release_asset",
            "api",
            "gist",
            "git_clone",
        ],
    )
}

/// 原版 `normalize_github_mirrors` 的驗證：ID 限英數、底線與短橫線且不可為 direct/auto 或重複；
/// 樣板必須是 HTTPS、恰含一個 `{url}`、不含登入資訊或片段。不合格的節點直接略過。
pub fn valid_custom_mirrors(raw: &[GithubMirror]) -> Vec<GithubMirror> {
    let mut seen = std::collections::HashSet::new();
    raw.iter()
        .filter_map(|item| {
            let id = item.id.trim().to_lowercase();
            let template = item.url_template.trim();
            let id_ok = !id.is_empty()
                && id
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
                && id != "direct"
                && id != "auto";
            let rest = template.replace("{url}", "");
            let probe = template.replace("{url}", "https://github.com/example/repo");
            let template_ok = template.matches("{url}").count() == 1
                && !rest.contains(['{', '}', '\r', '\n'])
                && reqwest::Url::parse(&probe).is_ok_and(|u| {
                    u.scheme() == "https"
                        && u.host_str().is_some()
                        && u.username().is_empty()
                        && u.password().is_none()
                        && u.fragment().is_none()
                });
            (id_ok && template_ok && seen.insert(id.clone())).then(|| GithubMirror {
                id,
                url_template: template.to_string(),
                ..item.clone()
            })
        })
        .collect()
}

/// 原版 `github_url_capability`：判斷 GitHub 網址的下載類型。
pub fn github_url_capability(url: &str) -> Option<&'static str> {
    let parsed = reqwest::Url::parse(url).ok()?;
    if parsed.scheme() != "https" || !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let path = parsed.path();
    match host.as_str() {
        "api.github.com" => return Some("api"),
        "raw.githubusercontent.com" => return Some("raw"),
        "codeload.github.com" => return Some("archive"),
        "gist.githubusercontent.com" => return Some("gist"),
        "gist.github.com" => {
            let parts: Vec<&str> = path.split('/').collect();
            let is_raw = parts.len() >= 4
                && !parts[1].is_empty()
                && !parts[2].is_empty()
                && parts[3] == "raw";
            return Some(if is_raw { "gist" } else { "web" });
        }
        "media.githubusercontent.com" => return Some("lfs_media"),
        "github.com" | "www.github.com" => {}
        _ => return None,
    }
    Some(if path.contains("/releases/download/") {
        "release_asset"
    } else if path.contains("/archive/") {
        "archive"
    } else if path.ends_with("/info/refs") || path.contains("/git-upload-pack") {
        "git_clone"
    } else if path.contains("/raw/") {
        "raw"
    } else {
        "web"
    })
}

/// 鏡像下載失敗後的冷卻秒數（原版 600 秒）。
const MIRROR_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(600);

/// 冷卻中的（鏡像主機, 資源類型）與到期時間；只存在於本次執行期間，與原版相同。
fn mirror_cooldowns() -> &'static std::sync::Mutex<HashMap<(String, String), std::time::Instant>> {
    static COOLDOWNS: std::sync::OnceLock<
        std::sync::Mutex<HashMap<(String, String), std::time::Instant>>,
    > = std::sync::OnceLock::new();
    COOLDOWNS.get_or_init(Default::default)
}

fn url_host(url: &str) -> String {
    reqwest::Url::parse(&url.replace("{url}", "x"))
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .unwrap_or_default()
}

/// 記錄一次鏡像下載結果：失敗時冷卻該節點 10 分鐘，成功時解除。
pub fn record_mirror_result(url: &str, capability: &str, success: bool) {
    let key = (url_host(url), capability.to_string());
    if key.0.is_empty() {
        return;
    }
    if let Ok(mut map) = mirror_cooldowns().lock() {
        if success {
            map.remove(&key);
        } else {
            map.insert(key, std::time::Instant::now() + MIRROR_COOLDOWN);
        }
    }
}

fn mirror_cooling(template: &str, capability: &str) -> bool {
    let key = (url_host(template), capability.to_string());
    mirror_cooldowns()
        .lock()
        .ok()
        .and_then(|map| map.get(&key).copied())
        .is_some_and(|until| until > std::time::Instant::now())
}

/// 原版 `_render_mirror_url`。
pub fn render_mirror_url(template: &str, target: &str, url_mode: &str) -> String {
    let value = match url_mode {
        "github_host_path" => {
            let lower = target.to_ascii_lowercase();
            ["https://", "http://"]
                .iter()
                .find(|p| lower.starts_with(*p))
                .map_or(target.to_string(), |p| target[p.len()..].to_string())
        }
        "github_path" => {
            let Ok(parsed) = reqwest::Url::parse(target) else {
                return String::new();
            };
            if !matches!(parsed.host_str(), Some("github.com" | "www.github.com")) {
                return String::new();
            }
            let mut value = parsed.path().trim_start_matches('/').to_string();
            if let Some(q) = parsed.query().filter(|q| !q.is_empty()) {
                value.push('?');
                value.push_str(q);
            }
            value
        }
        _ => target.to_string(),
    };
    template.replace("{url}", &value)
}

/// 原版 `get_mirror_candidates`／`get_effective_mirrors`（不含失敗冷卻）：
/// `direct` 不用鏡像；`auto` 只用健康節點（內建節點視為健康、自訂節點沒有探測結果不算健康、
/// 動態節點需有未過期的 valid 探測）並依延遲排序；其他值依節點 ID 或 `origin:id` 選定單一節點。
fn mirror_candidates(
    url: &str,
    capability: &str,
    selection: &str,
    custom: &[GithubMirror],
    dynamic: &[crate::mirror_catalog::MirrorNode],
) -> Vec<String> {
    use crate::mirror_catalog::{node_is_healthy, node_supports};
    let selection = match selection.trim().to_lowercase() {
        s if s.is_empty() => "direct".to_string(),
        s => s,
    };
    if selection == "direct" {
        return Vec::new();
    }
    let auto = selection == "auto";
    // (origin, 節點, 排序用延遲)
    let mut selected: Vec<(&str, GithubMirror, f64)> = Vec::new();
    let chosen =
        |origin: &str, id: &str| auto || selection == id || selection == format!("{origin}:{id}");
    let (builtin, builtin_support) = builtin_mirror();
    if builtin_support.contains(&capability) && chosen("builtin", &builtin.id) {
        selected.push(("builtin", builtin, 1e9));
    }
    for node in valid_custom_mirrors(custom) {
        if node.enabled && !auto && chosen("custom", &node.id) {
            selected.push(("custom", node, 1e9));
        }
    }
    for node in dynamic {
        if !chosen("dynamic", &node.id)
            || !node_supports(node, capability)
            || !node_is_healthy(node, capability, auto)
        {
            continue;
        }
        let latency = node
            .health
            .get(capability)
            .and_then(|s| s.latency_ms)
            .map(|v| v as f64)
            .or(node.remote_latency_ms)
            .unwrap_or(1e9);
        selected.push((
            "dynamic",
            GithubMirror {
                id: node.id.clone(),
                label: node.label.clone(),
                url_template: node.url_template.clone(),
                url_mode: node.url_mode.clone(),
                enabled: true,
            },
            latency,
        ));
    }
    selected.sort_by(|(ao, a, al), (bo, b, bl)| {
        let order = |o: &str| u8::from(o != "builtin");
        if auto {
            al.total_cmp(bl)
                .then_with(|| order(ao).cmp(&order(bo)))
                .then_with(|| a.label.cmp(&b.label))
        } else {
            order(ao)
                .cmp(&order(bo))
                .then_with(|| a.label.cmp(&b.label))
        }
    });
    selected.retain(|(_, node, _)| !mirror_cooling(&node.url_template, capability));
    let mut candidates: Vec<String> = Vec::new();
    for (_, node, _) in selected {
        let rendered = render_mirror_url(&node.url_template, url, &node.url_mode);
        if !rendered.is_empty() && rendered != url && !candidates.contains(&rendered) {
            candidates.push(rendered);
        }
    }
    candidates.truncate(GITHUB_MIRROR_MAX_CANDIDATES);
    candidates
}

/// 原版 `_github_download_candidates`：GitHub 網頁的 `/blob/` 網址改走 raw.githubusercontent.com，
/// 可走鏡像的類型先排鏡像、最後才是原網址。非 GitHub 網址原樣回傳。
pub fn github_download_candidates(
    url: &str,
    selection: &str,
    custom: &[GithubMirror],
    dynamic: &[crate::mirror_catalog::MirrorNode],
) -> Vec<String> {
    let original = url.trim();
    if original.is_empty() {
        return Vec::new();
    }
    let Ok(mut parsed) = reqwest::Url::parse(original) else {
        return vec![original.to_string()];
    };
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || !GITHUB_DOWNLOAD_HOSTS.contains(&host.as_str())
    {
        return vec![original.to_string()];
    }
    let mut target = original.to_string();
    if (host == "github.com" || host == "www.github.com") && parsed.path().contains("/blob/") {
        let path = parsed.path().replacen("/blob/", "/", 1);
        parsed.set_path(&path);
        if parsed.set_host(Some("raw.githubusercontent.com")).is_ok() {
            target = parsed.to_string();
        }
    }
    let capability = github_url_capability(&target).unwrap_or("");
    if !["raw", "archive", "release_asset", "gist", "lfs_media"].contains(&capability) {
        return vec![target];
    }
    let mut candidates = mirror_candidates(&target, capability, selection, custom, dynamic);
    candidates.push(target);
    candidates
}

/// 依序嘗試候選網址下載，任一成功即停止；全部失敗時回傳最後一個錯誤。回傳實際使用的網址與位元組數。
pub async fn download_with_fallbacks(
    client: &Client,
    candidates: &[String],
    dest: &Path,
) -> Result<(String, u64), ServiceError> {
    // 最後一個候選是原網址；以它判斷資源類型，鏡像失敗時對該節點冷卻（原版 `record_mirror_result`）。
    let capability = candidates
        .last()
        .and_then(|u| github_url_capability(u))
        .unwrap_or("raw");
    let mut last_err = None;
    for (idx, url) in candidates.iter().enumerate() {
        let is_mirror = idx + 1 < candidates.len();
        match download_file_atomic(client, url, dest).await {
            Ok(n) => {
                if is_mirror {
                    record_mirror_result(url, capability, true);
                }
                return Ok((url.clone(), n));
            }
            Err(e) => {
                if is_mirror {
                    record_mirror_result(url, capability, false);
                }
                last_err = Some(e);
            }
        }
    }
    Err(last_err.unwrap_or_else(|| {
        ServiceError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "沒有可用的下載網址",
        ))
    }))
}

/// 非同步分塊串流下載檔案至指定路徑（逐塊寫入 `.download.tmp` 後原子重命名，不整檔載入記憶體）。
pub async fn download_file_atomic(
    client: &Client,
    url: &str,
    dest: &Path,
) -> Result<u64, ServiceError> {
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let mut resp = client.get(url).send().await?.error_for_status()?;
    let tmp = dest.with_extension("download.tmp");
    let mut file = tokio::fs::File::create(&tmp).await?;
    let mut total: u64 = 0;
    while let Some(chunk) = resp.chunk().await? {
        file.write_all(&chunk).await?;
        total += chunk.len() as u64;
    }
    file.flush().await?;
    drop(file);
    tokio::fs::rename(&tmp, dest).await?;
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_git_urls_and_lanzou() {
        let gh = parse_git_repo_url("https://github.com/Inky-Feather/RimCrow.git").unwrap();
        assert_eq!(gh.provider, GitProvider::GitHub);
        assert_eq!(gh.owner, "Inky-Feather");
        assert_eq!(gh.repo_name, "RimCrow");

        let lz = parse_lanzou_url("https://wwbns.lanzouu.com/b00mq4tqgf?pwd=123").unwrap();
        assert_eq!(lz.share_id, "b00mq4tqgf");
        assert!(is_lanzou_url("https://wwbns.lanzouu.com/b00mq4tqgf"));
        assert!(!is_lanzou_url("https://example.com"));
    }

    #[test]
    fn github_candidates_follow_original_rules() {
        let blob =
            "https://github.com/RimSort/Community-Rules-Database/blob/main/communityRules.json";
        let raw = "https://raw.githubusercontent.com/RimSort/Community-Rules-Database/main/communityRules.json";
        assert_eq!(
            github_download_candidates(blob, "direct", &[], &[]),
            vec![raw]
        );
        assert_eq!(
            github_download_candidates(blob, "auto", &[], &[]),
            vec![format!("https://gh-proxy.org/{raw}"), raw.to_string()]
        );
        let custom = GithubMirror {
            id: "mine".into(),
            label: "Mine".into(),
            url_template: "https://m.example.com/{url}".into(),
            url_mode: "github_host_path".into(),
            enabled: true,
        };
        // 自訂節點沒有健康探測結果，只有被明確選定時才使用。
        let only_custom = std::slice::from_ref(&custom);
        assert_eq!(
            github_download_candidates(blob, "auto", only_custom, &[]).len(),
            2
        );
        assert_eq!(
            github_download_candidates(blob, "custom:mine", only_custom, &[]),
            vec![
                format!("https://m.example.com/{}", &raw["https://".len()..]),
                raw.to_string()
            ]
        );
        let other =
            "https://bot.rimworldmultiplayer.com/mod-compatibility?version=1.1&format=metadata";
        assert_eq!(
            github_download_candidates(other, "auto", &[], &[]),
            vec![other]
        );
        // 動態節點：auto 只用未過期 valid 的節點，且依延遲排在內建節點前。
        let mut fast = crate::mirror_catalog::MirrorNode {
            id: "abc".into(),
            label: "fast".into(),
            url_template: "https://fast.example.com/{url}".into(),
            url_mode: "full_url".into(),
            ..Default::default()
        };
        let unprobed = vec![fast.clone()];
        assert_eq!(
            github_download_candidates(blob, "auto", &[], &unprobed).len(),
            2
        );
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs_f64();
        fast.health.insert(
            "raw".into(),
            crate::mirror_catalog::ProbeState {
                status: "valid".into(),
                latency_ms: Some(30),
                checked_at: secs,
                ..Default::default()
            },
        );
        let dynamic = vec![fast];
        let got = github_download_candidates(blob, "auto", &[], &dynamic);
        assert_eq!(got[0], format!("https://fast.example.com/{raw}"));
        assert_eq!(got.len(), 3);
        // 下載失敗後冷卻該節點，成功後解除。
        record_mirror_result(&got[0], "raw", false);
        let cooled = github_download_candidates(blob, "auto", &[], &dynamic);
        assert!(!cooled.iter().any(|u| u.contains("fast.example.com")));
        record_mirror_result(&got[0], "raw", true);
        assert_eq!(github_download_candidates(blob, "auto", &[], &dynamic), got);
        // 網頁類型不走鏡像。
        let web = "https://github.com/a/b";
        assert_eq!(github_download_candidates(web, "auto", &[], &[]), vec![web]);
        assert_eq!(
            github_url_capability("https://gist.github.com/u/abc/raw/x"),
            Some("gist")
        );
        assert_eq!(github_url_capability("http://github.com/a/b"), None);
    }
}
