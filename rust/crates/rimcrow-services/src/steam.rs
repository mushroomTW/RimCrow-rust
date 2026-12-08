//! Steam Web API、SteamCMD 下載與三層 Steamworks 動態降級服務。

use crate::ServiceError;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

pub const RIMWORLD_APP_ID: u32 = 294100;

/// Steamworks 動態降級可用層級（見 `rust/research/steamworks-and-hosts.md`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SteamIntegrationTier {
    /// Tier 0：獨立 Worker 就緒且 Steam 已登入
    SteamworksWorkerReady,
    /// Tier 1：無動態庫或 Steam 未登入，改採本地 ACF 與進程偵測
    LocalAcfFallback,
    /// Tier 2：完全離線/無 Steam 用戶端，走 SteamCMD 與 Web API
    WebApiAndSteamCmd,
}

/// Steam Web API 工坊項目詳情摘要。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkshopItemDetail {
    pub publishedfileid: String,
    pub title: String,
    pub creator: String,
    pub preview_url: String,
    pub file_size: u64,
    pub time_updated: u64,
    pub subscriptions: u64,
}

/// 解析 `appworkshop_294100.acf` 中的已安裝工坊項目與更新時間戳。
pub fn parse_appworkshop_acf(acf_path: &Path) -> Result<BTreeMap<String, u64>, ServiceError> {
    if !acf_path.is_file() {
        return Ok(BTreeMap::new());
    }
    let text = std::fs::read_to_string(acf_path)?;
    let mut installed = BTreeMap::new();
    let mut in_installed = false;
    let mut brace_depth = 0i32;
    let mut current_id: Option<String> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line == "\"WorkshopItemsInstalled\"" {
            in_installed = true;
            continue;
        }
        if !in_installed {
            continue;
        }
        if line == "{" {
            brace_depth += 1;
            continue;
        }
        if line == "}" {
            brace_depth -= 1;
            if brace_depth <= 0 {
                break;
            }
            if brace_depth == 1 {
                current_id = None;
            }
            continue;
        }
        let tokens: Vec<&str> = line
            .split('"')
            .enumerate()
            .filter_map(|(idx, s)| if idx % 2 == 1 { Some(s) } else { None })
            .collect();
        if brace_depth == 1 && tokens.len() == 1 && tokens[0].chars().all(|c| c.is_ascii_digit()) {
            current_id = Some(tokens[0].to_string());
        } else if brace_depth == 2
            && tokens.len() == 2
            && tokens[0] == "timeupdated"
            && let Some(id) = &current_id
            && let Ok(ts) = tokens[1].parse::<u64>()
        {
            installed.insert(id.clone(), ts);
        }
    }
    Ok(installed)
}

/// 透過免 API Key 公開 Steam Web API 批次查詢工坊詳情。
pub async fn fetch_published_file_details(
    client: &Client,
    workshop_ids: &[String],
) -> Result<Vec<WorkshopItemDetail>, ServiceError> {
    if workshop_ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut form: Vec<(String, String)> =
        vec![("itemcount".to_string(), workshop_ids.len().to_string())];
    for (idx, wid) in workshop_ids.iter().enumerate() {
        form.push((format!("publishedfileids[{idx}]"), wid.clone()));
    }

    let resp: Value = client
        .post("https://api.steampowered.com/ISteamRemoteStorage/GetPublishedFileDetails/v1/")
        .form(&form)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let mut out = Vec::new();
    if let Some(details) = resp
        .pointer("/response/publishedfiledetails")
        .and_then(Value::as_array)
    {
        for item in details {
            if item.get("result").and_then(Value::as_i64) != Some(1) {
                continue;
            }
            out.push(WorkshopItemDetail {
                publishedfileid: item
                    .get("publishedfileid")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                title: item
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                creator: item
                    .get("creator")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                preview_url: item
                    .get("preview_url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                file_size: item.get("file_size").and_then(Value::as_u64).unwrap_or(0),
                time_updated: item
                    .get("time_updated")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
                subscriptions: item
                    .get("subscriptions")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
            });
        }
    }
    Ok(out)
}

/// 使用匿名 SteamCMD 下載指定工坊項目至自管目錄。
pub fn run_steamcmd_download(
    steamcmd_exe: &Path,
    install_dir: &Path,
    workshop_ids: &[String],
) -> Result<(), ServiceError> {
    if !steamcmd_exe.is_file() {
        return Err(ServiceError::Other(format!(
            "找不到 SteamCMD 執行檔: {}",
            steamcmd_exe.display()
        )));
    }
    if workshop_ids.is_empty() {
        return Ok(());
    }
    let mut cmd = Command::new(steamcmd_exe);
    cmd.arg("+force_install_dir")
        .arg(install_dir)
        .arg("+login")
        .arg("anonymous");
    for wid in workshop_ids {
        cmd.arg("+workshop_download_item")
            .arg(RIMWORLD_APP_ID.to_string())
            .arg(wid);
    }
    cmd.arg("+quit");
    let status = cmd.status()?;
    if !status.success() {
        return Err(ServiceError::Other(format!(
            "SteamCMD 下載失敗 (exit={:?})",
            status.code()
        )));
    }
    Ok(())
}

/// 依本機 Steam 進程、`appworkshop_294100.acf` 與 Worker 可用性動態判定目前所處整合層級。
pub fn detect_steam_integration_tier(
    acf_path: Option<&Path>,
    worker_available: bool,
) -> SteamIntegrationTier {
    let procs = rimcrow_platform::check_running_processes();
    if worker_available && procs.steam_running {
        SteamIntegrationTier::SteamworksWorkerReady
    } else if acf_path.is_some_and(Path::is_file) {
        SteamIntegrationTier::LocalAcfFallback
    } else {
        SteamIntegrationTier::WebApiAndSteamCmd
    }
}

/// 透過系統預設處理程式開啟工坊頁面或 Steam URI。
pub fn open_steam_uri(uri_or_url: &str) -> Result<(), ServiceError> {
    rimcrow_platform::open_in_system(uri_or_url).map_err(ServiceError::Platform)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn parse_acf_extracts_installed_timestamps() {
        let dir = tempdir().unwrap();
        let acf = dir.path().join("appworkshop_294100.acf");
        std::fs::write(
            &acf,
            r#""AppWorkshop"
{
    "WorkshopItemsInstalled"
    {
        "2009463077"
        {
            "size" "12345"
            "timeupdated" "1700000000"
        }
    }
}"#,
        )
        .unwrap();
        let map = parse_appworkshop_acf(&acf).unwrap();
        assert_eq!(map.get("2009463077"), Some(&1700000000));
        assert_eq!(
            detect_steam_integration_tier(Some(&acf), false),
            SteamIntegrationTier::LocalAcfFallback
        );
        assert_eq!(
            detect_steam_integration_tier(None, false),
            SteamIntegrationTier::WebApiAndSteamCmd
        );
    }
}
