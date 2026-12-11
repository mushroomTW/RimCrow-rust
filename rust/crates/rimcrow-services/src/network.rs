//! HTTP/SOCKS 代理建構、分塊串流下載、GitHub/GitLab 倉庫與 Release 解析及藍奏雲網址解析。

use crate::ServiceError;
use reqwest::{Client, Proxy};
use serde::{Deserialize, Serialize};
use serde_json::Value;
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

/// 原版 `_github_download_candidates` 的直連部分：GitHub 網頁的 `/blob/` 網址改走 raw.githubusercontent.com。
pub fn github_blob_to_raw_url(url: &str) -> String {
    let trimmed = url.trim();
    for host in ["https://github.com/", "https://www.github.com/"] {
        if let Some(rest) = trimmed.strip_prefix(host)
            && rest.contains("/blob/")
        {
            return format!(
                "https://raw.githubusercontent.com/{}",
                rest.replacen("/blob/", "/", 1)
            );
        }
    }
    trimmed.to_string()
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
    fn github_blob_url_becomes_raw() {
        assert_eq!(
            github_blob_to_raw_url(
                "https://github.com/RimSort/Community-Rules-Database/blob/main/communityRules.json"
            ),
            "https://raw.githubusercontent.com/RimSort/Community-Rules-Database/main/communityRules.json"
        );
        let other = "https://example.com/a/blob/b.json";
        assert_eq!(github_blob_to_raw_url(other), other);
    }
}
