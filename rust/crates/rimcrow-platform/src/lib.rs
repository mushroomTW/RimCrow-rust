//! RimCrow 跨平台系統抽象層：預設路徑偵測、憑證 Keyring、Hosts 提權、資源回收桶、捷徑與程序監控。

use directories::BaseDirs;
use hmac::{Hmac, Mac};
use keyring::Entry;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use sysinfo::System;
use thiserror::Error;

const KEYRING_SERVICE: &str = "RimCrow";
const HOSTS_START_MARKER: &str = "# --- RimCrow Hosts Start ---";
const HOSTS_END_MARKER: &str = "# --- RimCrow Hosts End ---";

/// 平台層統一錯誤型別。
#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("I/O 錯誤: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON 錯誤: {0}")]
    Json(#[from] serde_json::Error),

    #[error("憑證儲存錯誤: {0}")]
    Keyring(#[from] keyring::Error),

    #[error("平台操作錯誤: {0}")]
    Other(String),
}

/// 偵測到的本機 RimWorld 預設路徑集合。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedRimWorldPaths {
    pub game_dir: Option<PathBuf>,
    pub config_dir: Option<PathBuf>,
    pub workshop_dir: Option<PathBuf>,
}

/// 跨平台偵測本機 RimWorld 遊戲目錄、設定目錄與 Steam 工坊目錄（僅唯讀檢查，不修改檔案）。
pub fn detect_default_rimworld_paths() -> DetectedRimWorldPaths {
    let base_dirs = BaseDirs::new();
    let home = base_dirs.as_ref().map(|b| b.home_dir().to_path_buf());

    let mut game_candidates: Vec<PathBuf> = Vec::new();
    let mut config_candidates: Vec<PathBuf> = Vec::new();
    let mut workshop_candidates: Vec<PathBuf> = Vec::new();

    if cfg!(target_os = "windows") {
        let steam_roots = [
            PathBuf::from(r"C:\Program Files (x86)\Steam"),
            PathBuf::from(r"C:\Program Files\Steam"),
            PathBuf::from(r"D:\SteamLibrary"),
            PathBuf::from(r"E:\SteamLibrary"),
            PathBuf::from(r"D:\Steam"),
            PathBuf::from(r"E:\Steam"),
        ];
        for root in &steam_roots {
            game_candidates.push(root.join(r"steamapps\common\RimWorld"));
            workshop_candidates.push(root.join(r"steamapps\workshop\content\294100"));
        }
        if let Some(h) = &home {
            config_candidates.push(
                h.join("AppData")
                    .join("LocalLow")
                    .join("Ludeon Studios")
                    .join("RimWorld by Ludeon Studios")
                    .join("Config"),
            );
        }
    } else if cfg!(target_os = "macos") {
        if let Some(b) = &base_dirs {
            let app_support = b.data_dir();
            game_candidates
                .push(app_support.join("Steam/steamapps/common/RimWorld/RimWorldMac.app"));
            game_candidates.push(app_support.join("Steam/steamapps/common/RimWorld"));
            workshop_candidates.push(app_support.join("Steam/steamapps/workshop/content/294100"));
            config_candidates.push(app_support.join("RimWorld/Config"));
        }
    } else if let Some(h) = &home {
        let steam_roots = [h.join(".local/share/Steam"), h.join(".steam/steam")];
        for root in &steam_roots {
            game_candidates.push(root.join("steamapps/common/RimWorld"));
            workshop_candidates.push(root.join("steamapps/workshop/content/294100"));
        }
        if let Some(b) = &base_dirs {
            config_candidates.push(
                b.config_dir()
                    .join("unity3d/Ludeon Studios/RimWorld by Ludeon Studios/Config"),
            );
        }
    }

    let game_dir = game_candidates.into_iter().find(|p| p.is_dir());
    let config_dir = config_candidates.into_iter().find(|p| p.is_dir());
    // 若已找到遊戲目錄，優先檢查同一個 steamapps 下的工坊目錄
    let mut workshop_dir = game_dir.as_ref().and_then(|g| {
        let steamapps = g.parent()?.parent()?;
        let sibling = steamapps.join("workshop").join("content").join("294100");
        sibling.is_dir().then_some(sibling)
    });
    if workshop_dir.is_none() {
        workshop_dir = workshop_candidates.into_iter().find(|p| p.is_dir());
    }

    DetectedRimWorldPaths {
        game_dir,
        config_dir,
        workshop_dir,
    }
}

/// 遊戲程序監控狀態。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessMonitorStatus {
    pub rimworld_running: bool,
    pub steam_running: bool,
}

/// 偵測 RimWorld 與 Steam 是否正在執行。
pub fn check_running_processes() -> ProcessMonitorStatus {
    let mut rimworld_running = false;
    let mut steam_running = false;
    if let Ok(mut sys) = System::new() {
        sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
        for proc_info in sys.processes().values() {
            let name = proc_info.name().to_string_lossy().to_ascii_lowercase();
            if name.contains("rimworld") {
                rimworld_running = true;
            }
            if name == "steam.exe" || name == "steam" || name == "steam_osx" {
                steam_running = true;
            }
        }
    }
    ProcessMonitorStatus {
        rimworld_running,
        steam_running,
    }
}

/// 儲存敏感憑證至作業系統原生憑證管理員（Win Credential / macOS Keychain / Linux Secret Service）。
pub fn store_secret(account: &str, secret: &str) -> Result<(), PlatformError> {
    let entry = Entry::new(KEYRING_SERVICE, account)?;
    entry.set_password(secret)?;
    Ok(())
}

/// 從系統憑證管理員讀取敏感憑證。
pub fn load_secret(account: &str) -> Result<Option<String>, PlatformError> {
    let entry = Entry::new(KEYRING_SERVICE, account)?;
    match entry.get_password() {
        Ok(s) => Ok(Some(s)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(PlatformError::Keyring(e)),
    }
}

/// 計算 Hosts 提權交握用 HMAC-SHA256 驗證碼。
pub fn compute_hosts_hmac(token_hex: &str, message: &str) -> Result<String, PlatformError> {
    let mut mac = Hmac::<Sha256>::new_from_slice(token_hex.as_bytes())
        .map_err(|e| PlatformError::Other(format!("HMAC 初始化失敗: {e}")))?;
    mac.update(message.as_bytes());
    Ok(hex::encode(mac.finalize().into_bytes()))
}

/// 系統 hosts 檔案預設路徑。
pub fn system_hosts_path() -> PathBuf {
    if cfg!(target_os = "windows") {
        PathBuf::from(r"C:\Windows\System32\drivers\etc\hosts")
    } else {
        PathBuf::from("/etc/hosts")
    }
}

/// 安全更新系統 `hosts` 檔案內容中的 RimCrow 區塊（保留其餘所有內容）。
pub fn render_updated_hosts_content(
    existing: &str,
    entries: &BTreeMap<String, String>,
) -> Result<String, PlatformError> {
    let start_count = existing
        .lines()
        .filter(|l| l.trim() == HOSTS_START_MARKER)
        .count();
    let end_count = existing
        .lines()
        .filter(|l| l.trim() == HOSTS_END_MARKER)
        .count();
    if start_count != end_count || start_count > 1 {
        return Err(PlatformError::Other(
            "hosts 檔案中的 RimCrow 標記不成對或重複，拒絕覆寫".to_string(),
        ));
    }

    let mut preserved_lines = Vec::new();
    let mut inside_block = false;
    for line in existing.lines() {
        let trimmed = line.trim();
        if trimmed == HOSTS_START_MARKER {
            inside_block = true;
            continue;
        }
        if trimmed == HOSTS_END_MARKER {
            if !inside_block {
                return Err(PlatformError::Other("hosts 標記順序異常".to_string()));
            }
            inside_block = false;
            continue;
        }
        if !inside_block {
            preserved_lines.push(line.to_string());
        }
    }

    let mut out = preserved_lines.join("\n");
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    if !entries.is_empty() {
        out.push_str(HOSTS_START_MARKER);
        out.push('\n');
        for (domain, ip) in entries {
            out.push_str(&format!("{ip} {domain}\n"));
        }
        out.push_str(HOSTS_END_MARKER);
        out.push('\n');
    }
    Ok(out)
}

/// Hosts 提權 Helper 讀取之簽章荷載。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostsHelperPayload {
    pub entries: BTreeMap<String, String>,
    pub hmac_hex: String,
}

/// 執行 `--system-hosts-helper <payload_path> <token>`，驗證 HMAC 後原子更新系統 hosts 檔。
pub fn run_system_hosts_helper(payload_path: &Path, token: &str) -> Result<(), PlatformError> {
    let raw = std::fs::read_to_string(payload_path)?;
    let payload: HostsHelperPayload = serde_json::from_str(&raw)?;
    let canonical = serde_json::to_string(&payload.entries)?;
    let expected = compute_hosts_hmac(token, &canonical)?;
    if expected != payload.hmac_hex {
        return Err(PlatformError::Other(
            "Hosts Helper HMAC 驗證失敗".to_string(),
        ));
    }
    let hosts_path = system_hosts_path();
    let existing = std::fs::read_to_string(&hosts_path).unwrap_or_default();
    let updated = render_updated_hosts_content(&existing, &payload.entries)?;
    std::fs::write(&hosts_path, updated)?;
    Ok(())
}

/// 跨平台建構 Hosts 提權 Helper 呼叫描述（Windows 透過 UAC `Start-Process -Verb RunAs`、macOS `osascript`、Linux `pkexec`）。
pub fn build_elevation_command_spec(
    helper_exe: &Path,
    payload_path: &Path,
    token: &str,
) -> (String, Vec<String>) {
    let exe = helper_exe.to_string_lossy().into_owned();
    let payload = payload_path.to_string_lossy().into_owned();
    if cfg!(target_os = "macos") {
        (
            "osascript".to_string(),
            vec![
                "-e".into(),
                "on run argv\ndo shell script (quoted form of item 1 of argv) & \" --system-hosts-helper \" & (quoted form of item 2 of argv) & \" \" & (quoted form of item 3 of argv) with administrator privileges\nend run".into(),
                exe,
                payload,
                token.to_string(),
            ],
        )
    } else if cfg!(target_os = "linux") {
        (
            "pkexec".to_string(),
            vec![
                exe,
                "--system-hosts-helper".into(),
                payload,
                token.to_string(),
            ],
        )
    } else {
        // Windows：透過 PowerShell Start-Process -Verb RunAs 觸發 UAC 提權
        let ps_exe = exe.replace('\'', "''");
        let ps_payload = payload.replace('\'', "''");
        let ps_token = token.replace('\'', "''");
        let script = format!(
            "Start-Process -FilePath '{ps_exe}' -ArgumentList @('--system-hosts-helper','{ps_payload}','{ps_token}') -Verb RunAs -Wait"
        );
        (
            "powershell".to_string(),
            vec![
                "-NoProfile".into(),
                "-NonInteractive".into(),
                "-Command".into(),
                script,
            ],
        )
    }
}

/// 使用系統預設瀏覽器或檔案總管開啟網址／本機路徑。
pub fn open_in_system(target: &str) -> Result<(), PlatformError> {
    open::that(target).map_err(|e| PlatformError::Other(format!("無法開啟目標: {e}")))
}

/// 將檔案或目錄安全移至系統資源回收桶。
pub fn move_to_trash(path: &Path) -> Result<(), PlatformError> {
    trash::delete(path).map_err(|e| PlatformError::Other(format!("移至資源回收桶失敗: {e}")))
}

/// 跨平台建立桌面啟動捷徑（Windows `.lnk`、Linux `.desktop`、macOS `.command`）。
pub fn create_desktop_shortcut(
    shortcut_name: &str,
    target_exe: &Path,
    dest_dir: &Path,
) -> Result<PathBuf, PlatformError> {
    std::fs::create_dir_all(dest_dir)?;
    if cfg!(target_os = "windows") {
        let lnk_path = dest_dir.join(format!("{shortcut_name}.lnk"));
        let ps_lnk = lnk_path.to_string_lossy().replace('\'', "''");
        let ps_target = target_exe.to_string_lossy().replace('\'', "''");
        let script = format!(
            "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{ps_lnk}');$s.TargetPath='{ps_target}';$s.Save()"
        );
        let status = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .status()?;
        if !status.success() {
            return Err(PlatformError::Other("建立 Windows 捷徑失敗".to_string()));
        }
        Ok(lnk_path)
    } else if cfg!(target_os = "macos") {
        let cmd_path = dest_dir.join(format!("{shortcut_name}.command"));
        let content = format!("#!/bin/sh\nopen \"{}\"\n", target_exe.display());
        std::fs::write(&cmd_path, content)?;
        Ok(cmd_path)
    } else {
        let desktop_path = dest_dir.join(format!("{shortcut_name}.desktop"));
        let content = format!(
            "[Desktop Entry]\nType=Application\nName={shortcut_name}\nExec=\"{}\"\nTerminal=false\n",
            target_exe.display()
        );
        std::fs::write(&desktop_path, content)?;
        Ok(desktop_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_block_replace_preserves_other_lines() {
        let initial = "127.0.0.1 localhost\n# --- RimCrow Hosts Start ---\n1.1.1.1 old.example\n# --- RimCrow Hosts End ---\n::1 localhost\n";
        let mut map = BTreeMap::new();
        map.insert("github.com".into(), "140.82.114.4".into());
        let updated = render_updated_hosts_content(initial, &map).unwrap();
        assert!(updated.contains("127.0.0.1 localhost"));
        assert!(updated.contains("::1 localhost"));
        assert!(updated.contains("140.82.114.4 github.com"));
        assert!(!updated.contains("old.example"));
    }

    #[test]
    fn elevation_command_uses_uac_or_native_elevator() {
        let (bin, args) = build_elevation_command_spec(
            Path::new("rimcrow-ui.exe"),
            Path::new("payload.json"),
            "tok123",
        );
        if cfg!(target_os = "windows") {
            assert_eq!(bin, "powershell");
            assert!(args.iter().any(|a| a.contains("-Verb RunAs")));
        } else if cfg!(target_os = "macos") {
            assert_eq!(bin, "osascript");
        } else {
            assert_eq!(bin, "pkexec");
        }
    }
}
