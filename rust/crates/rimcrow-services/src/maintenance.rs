//! 本機檔案維護：資源回收桶刪除、Mod 設定檔掃描、殘留清理與多人相容摘要。

use crate::ServiceError;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

/// 安全將檔案或資料夾移至系統資源回收桶。
pub fn move_paths_to_trash(paths: &[PathBuf]) -> Result<usize, ServiceError> {
    let existing: Vec<&PathBuf> = paths.iter().filter(|p| p.exists()).collect();
    let count = existing.len();
    if count > 0 {
        trash::delete_all(existing)
            .map_err(|e| ServiceError::Other(format!("移至資源回收桶失敗: {e}")))?;
    }
    Ok(count)
}

/// 掃描 RimWorld `Config/` 目錄下所有 Mod XML 設定檔。
pub fn list_mod_config_files(user_data_config_dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(user_data_config_dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("xml"))
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("Mod_"))
        })
        .collect();
    files.sort();
    files
}

/// 殘留檢測結果。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ResidueScanResult {
    pub orphaned_config_files: Vec<PathBuf>,
}

/// 檢查 `Config/Mod_*.xml` 中已無對應 Mod 的殘留設定檔。
pub fn find_orphaned_mod_configs(
    user_data_config_dir: &Path,
    known_package_ids: &HashSet<String>,
) -> ResidueScanResult {
    let mut orphaned = Vec::new();
    for cfg in list_mod_config_files(user_data_config_dir) {
        let stem = cfg.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        // RimWorld Config 檔名慣例為 Mod_<workshopId>_<packageId>.xml 或 Mod_<hash>_<name>.xml
        let matched = known_package_ids.iter().any(|pid| {
            !pid.is_empty()
                && stem
                    .to_ascii_lowercase()
                    .contains(&pid.to_ascii_lowercase())
        });
        if !matched {
            orphaned.push(cfg);
        }
    }
    ResidueScanResult {
        orphaned_config_files: orphaned,
    }
}
