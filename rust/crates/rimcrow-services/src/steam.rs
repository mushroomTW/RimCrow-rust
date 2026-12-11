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

/// 從 `GetCollectionDetails` 回應取出合集內的一般工坊項目 ID（filetype 0，同原版）。
pub fn parse_collection_children(resp: &Value) -> Result<Vec<String>, ServiceError> {
    let children = resp
        .pointer("/response/collectiondetails/0/children")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ServiceError::Other(
                "Steam CollectionDetails 回應缺少 response.collectiondetails[0].children".into(),
            )
        })?;
    Ok(children
        .iter()
        .filter(|c| c.get("filetype").and_then(Value::as_i64) == Some(0))
        .filter_map(|c| match c.get("publishedfileid") {
            Some(Value::String(s)) => Some(s.clone()),
            Some(Value::Number(n)) => Some(n.to_string()),
            _ => None,
        })
        .collect())
}

/// 解析工坊合集，回傳其中全部一般工坊項目 ID。
pub async fn fetch_collection_children(
    client: &Client,
    collection_id: &str,
) -> Result<Vec<String>, ServiceError> {
    let form = [
        ("collectioncount", "1".to_string()),
        ("publishedfileids[0]", collection_id.to_string()),
    ];
    let resp: Value = client
        .post("https://api.steampowered.com/ISteamRemoteStorage/GetCollectionDetails/v1/")
        .form(&form)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    parse_collection_children(&resp)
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

/// Steamworks worker 執行檔路徑（與主程式同目錄）。
pub fn steam_worker_exe() -> Option<std::path::PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let name = if cfg!(windows) {
        "rimcrow-steam-worker.exe"
    } else {
        "rimcrow-steam-worker"
    };
    let exe = dir.join(name);
    exe.is_file().then_some(exe)
}

/// 透過獨立 Steamworks worker 執行工坊操作（`subscribe` / `unsubscribe` / `download` / `subscribed`），
/// 每批最多 50 個 ID（同原版）；回傳 worker 的標準輸出。
pub fn run_steam_worker(action: &str, workshop_ids: &[String]) -> Result<String, ServiceError> {
    let exe = steam_worker_exe().ok_or_else(|| {
        ServiceError::Other("找不到 rimcrow-steam-worker，無法呼叫 Steam 用戶端".into())
    })?;
    let batches: Vec<&[String]> = if workshop_ids.is_empty() {
        vec![&[]]
    } else {
        workshop_ids.chunks(50).collect()
    };
    let mut output = String::new();
    for batch in batches {
        let mut cmd = Command::new(&exe);
        cmd.arg(action);
        if !batch.is_empty() {
            cmd.arg(batch.join(","));
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let out = cmd.output()?;
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        if !stdout.lines().any(|l| l.starts_with("SUCCESS")) {
            let err = stdout
                .lines()
                .find(|l| l.starts_with("ERROR"))
                .unwrap_or("Steam 用戶端沒有回應（請確認 Steam 已啟動並登入）")
                .to_string();
            return Err(ServiceError::Other(err));
        }
        output.push_str(&stdout);
    }
    Ok(output)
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

    #[test]
    fn collection_children_keep_only_items() {
        let resp = serde_json::json!({"response": {"collectiondetails": [{"children": [
            {"publishedfileid": "111", "filetype": 0},
            {"publishedfileid": "222", "filetype": 1},
            {"publishedfileid": "333", "filetype": 0}
        ]}]}});
        assert_eq!(
            parse_collection_children(&resp).unwrap(),
            vec!["111", "333"]
        );
        assert!(parse_collection_children(&serde_json::json!({})).is_err());
    }
}
