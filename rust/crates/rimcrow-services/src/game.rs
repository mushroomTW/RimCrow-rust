//! 跨平台 RimWorld 遊戲啟動、程序監控與 `Player.log` 錯誤分組分析。

use crate::ServiceError;
use rimcrow_core::path_utils::{TargetOs, resolve_rimworld_layout};
use rimcrow_core::py_text::py_strip;
use rimcrow_core::text_decode::decode_text_bytes;
pub use rimcrow_platform::{ProcessMonitorStatus, check_running_processes};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::{Child, Command};

/// 跨平台啟動 RimWorld（支援直接執行檔或 `steam://rungameid/294100`）。
pub fn launch_rimworld(
    executable_path: &Path,
    args: &[String],
    prefer_steam: bool,
) -> Result<Option<Child>, ServiceError> {
    if prefer_steam {
        rimcrow_platform::open_in_system("steam://rungameid/294100")?;
        return Ok(None);
    }
    #[cfg(target_os = "macos")]
    {
        if executable_path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("app"))
        {
            let mut cmd = Command::new("open");
            cmd.arg(executable_path);
            if !args.is_empty() {
                cmd.arg("--args").args(args);
            }
            return Ok(Some(cmd.spawn()?));
        }
    }
    let child = Command::new(executable_path).args(args).spawn()?;
    Ok(Some(child))
}

/// 日誌嚴重程度等級。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Error,
    Warning,
}

impl LogLevel {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }
}

/// 遊戲日誌錯誤分組項目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogErrorGroup {
    pub signature: String,
    pub level: LogLevel,
    pub count: usize,
    pub sample: String,
}

/// 讀取遊戲安裝目錄的 `Version.txt`（例如 `"1.7.5028 rev893"`），對齊原版
/// `GameManager.get_game_version`：去除 BOM 與前後空白；檔案不存在、無法讀取或內容為空時
/// 回傳 `None`（原版為空字串）。
pub fn read_game_version(game_install_path: &str) -> Option<String> {
    let layout = resolve_rimworld_layout(game_install_path, TargetOs::current());
    let text = fs::read_to_string(Path::new(&layout.install_root).join("Version.txt")).ok()?;
    let version = py_strip(text.trim_start_matches('\u{feff}'));
    (!version.is_empty()).then(|| version.to_string())
}

/// 解析 `Player.log` 並依錯誤簽名分組彙整。
pub fn parse_player_log_errors(log_path: &Path) -> Result<Vec<LogErrorGroup>, ServiceError> {
    if !log_path.is_file() {
        return Ok(Vec::new());
    }
    let bytes = fs::read(log_path)?;
    let (text, _) = decode_text_bytes(&bytes);
    let mut groups: BTreeMap<String, LogErrorGroup> = BTreeMap::new();

    for line in text.lines() {
        let trimmed = line.trim();
        let level = if trimmed.starts_with("Exception")
            || trimmed.contains("Error:")
            || trimmed.starts_with("[RimWorld] Error")
        {
            LogLevel::Error
        } else if trimmed.starts_with("Warning:") || trimmed.contains("[Warning]") {
            LogLevel::Warning
        } else {
            continue;
        };
        let sig: String = trimmed.chars().take(120).collect();
        groups
            .entry(sig.clone())
            .and_modify(|g| g.count += 1)
            .or_insert_with(|| LogErrorGroup {
                signature: sig,
                level,
                count: 1,
                sample: trimmed.chars().take(500).collect(),
            });
    }

    let mut out: Vec<LogErrorGroup> = groups.into_values().collect();
    out.sort_by(|a, b| b.count.cmp(&a.count).then(a.signature.cmp(&b.signature)));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn reads_game_version_like_original() {
        let dir = tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        assert_eq!(read_game_version(root), None);
        fs::write(
            dir.path().join("Version.txt"),
            "\u{feff}1.7.5028 rev893\r\n",
        )
        .unwrap();
        assert_eq!(read_game_version(root).as_deref(), Some("1.7.5028 rev893"));
        fs::write(dir.path().join("Version.txt"), " \r\n").unwrap();
        assert_eq!(read_game_version(root), None);
    }

    #[test]
    fn parse_player_log_groups_errors() {
        let dir = tempdir().unwrap();
        let log = dir.path().join("Player.log");
        fs::write(
            &log,
            "Initialize engine\nError: Missing def Foo\nError: Missing def Foo\nWarning: Deprecated\n",
        )
        .unwrap();
        let groups = parse_player_log_errors(&log).unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].count, 2);
        assert_eq!(groups[0].level, LogLevel::Error);
    }
}
