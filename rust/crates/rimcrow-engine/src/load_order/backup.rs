//! `ModsConfig.xml` 備份建立與輪換管理。

use crate::EngineError;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// 單一載入順序備份檔案中繼資料。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadOrderBackupInfo {
    pub name: String,
    pub path: PathBuf,
    pub size_bytes: u64,
}

/// 建立 `ModsConfig.xml` 備份並保留最新 `max_backups` 份。
pub fn create_backup_and_rotate(
    source_xml: &Path,
    backup_dir: &Path,
    label: &str,
    max_backups: usize,
) -> Result<LoadOrderBackupInfo, EngineError> {
    fs::create_dir_all(backup_dir)?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let clean_label: String = label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let suffix = if clean_label.is_empty() {
        "backup".to_string()
    } else {
        clean_label
    };
    let filename = format!("ModsConfig_{ts}_{suffix}.xml");
    let dest = backup_dir.join(&filename);
    fs::copy(source_xml, &dest)?;
    let size_bytes = fs::metadata(&dest)?.len();

    if max_backups > 0 {
        let mut all = list_backups(backup_dir)?;
        while all.len() > max_backups {
            if let Some(oldest) = all.pop() {
                let _ = fs::remove_file(&oldest.path);
            }
        }
    }

    Ok(LoadOrderBackupInfo {
        name: filename,
        path: dest,
        size_bytes,
    })
}

/// 列出備份目錄內所有備份檔（依檔名新到舊排序）。
pub fn list_backups(backup_dir: &Path) -> Result<Vec<LoadOrderBackupInfo>, EngineError> {
    if !backup_dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut list = Vec::new();
    for entry in fs::read_dir(backup_dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("xml") {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            let size_bytes = entry.metadata()?.len();
            list.push(LoadOrderBackupInfo {
                name,
                path,
                size_bytes,
            });
        }
    }
    list.sort_by(|a, b| b.name.cmp(&a.name));
    Ok(list)
}
