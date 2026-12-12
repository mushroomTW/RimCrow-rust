//! 外部資料下載與提交（對應原版 `api.update_external_db` 與 `_commit_external_data`）：
//! 下載到暫存檔、驗證結構，通過才取代正式檔；工坊與替代 Mod 資料庫另外匯入工坊快取庫。

use rimcrow_engine::rules_store::prepare_community_rules;
use rimcrow_engine::workshop_lookup::WorkshopDataSource;
use rimcrow_storage::external_data::{
    ExternalDataset, prepare_dataset, prepare_official_compatibility,
};
use rimcrow_storage::{AppPaths, AppSettings, WorkshopCacheDb};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// 可從網路更新的外部資料。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalDataKind {
    CommunityRules,
    WorkshopDb,
    InsteadDb,
    MultiplayerCompatibility,
    MpCompatPackageIds,
}

impl ExternalDataKind {
    pub const ALL: [Self; 5] = [
        Self::CommunityRules,
        Self::WorkshopDb,
        Self::InsteadDb,
        Self::MultiplayerCompatibility,
        Self::MpCompatPackageIds,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::CommunityRules => "社群規則庫",
            Self::WorkshopDb => "社群工坊資料庫",
            Self::InsteadDb => "替代 Mod 資料庫",
            Self::MultiplayerCompatibility => "Multiplayer 相容表",
            Self::MpCompatPackageIds => "MP Compat 適配快取",
        }
    }

    pub fn url(self, settings: &AppSettings) -> String {
        let s = &settings.external_data;
        match self {
            Self::CommunityRules => s.community_rules_url.clone(),
            Self::WorkshopDb => s.community_workshop_db_url.clone(),
            Self::InsteadDb => s.community_instead_db_url.clone(),
            Self::MultiplayerCompatibility => s.multiplayer_compatibility_url.clone(),
            Self::MpCompatPackageIds => s.mp_compat_package_ids_url.clone(),
        }
    }

    /// 寫入自訂下載網址；空白時恢復預設值。
    pub fn set_url(self, settings: &mut AppSettings, value: &str) {
        let defaults = rimcrow_storage::settings::ExternalDataSettings::default();
        let v = value.trim();
        let pick = |d: String| if v.is_empty() { d } else { v.to_string() };
        let s = &mut settings.external_data;
        match self {
            Self::CommunityRules => s.community_rules_url = pick(defaults.community_rules_url),
            Self::WorkshopDb => {
                s.community_workshop_db_url = pick(defaults.community_workshop_db_url)
            }
            Self::InsteadDb => s.community_instead_db_url = pick(defaults.community_instead_db_url),
            Self::MultiplayerCompatibility => {
                s.multiplayer_compatibility_url = pick(defaults.multiplayer_compatibility_url)
            }
            Self::MpCompatPackageIds => {
                s.mp_compat_package_ids_url = pick(defaults.mp_compat_package_ids_url)
            }
        }
    }

    pub fn target(self, paths: &AppPaths) -> PathBuf {
        match self {
            Self::CommunityRules => paths.community_rules_path(),
            Self::WorkshopDb => paths.community_workshop_db_path(),
            Self::InsteadDb => paths.community_instead_db_path(),
            Self::MultiplayerCompatibility => paths.multiplayer_compatibility_path(),
            Self::MpCompatPackageIds => paths.mp_compat_package_ids_path(),
        }
    }

    fn dataset(self) -> Option<ExternalDataset> {
        match self {
            Self::WorkshopDb => Some(ExternalDataset::WorkshopDb),
            Self::InsteadDb => Some(ExternalDataset::InsteadDb),
            _ => None,
        }
    }
}

/// 下載暫存檔路徑（與正式檔同目錄，方便原子取代）。
pub fn staged_path(target: &Path) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".download");
    target.with_file_name(name)
}

/// 驗證暫存檔並提交：驗證失敗時刪除暫存檔、保留舊檔；匯入快取庫失敗時還原舊檔。回傳結果說明。
pub fn commit_external_data(
    kind: ExternalDataKind,
    source_url: &str,
    staged: &Path,
    target: &Path,
    cache_db_path: &Path,
) -> Result<String, String> {
    let validated = validate(kind, source_url, staged);
    let summary = match validated {
        Ok(summary) => summary,
        Err(e) => {
            let _ = std::fs::remove_file(staged);
            return Err(format!("下載內容不是有效的{}: {e}", kind.label()));
        }
    };
    let backup = staged.with_extension("bak");
    let had_previous = target.exists();
    if had_previous {
        std::fs::rename(target, &backup).map_err(|e| format!("備份舊檔失敗: {e}"))?;
    }
    if let Err(e) = std::fs::rename(staged, target) {
        if had_previous {
            let _ = std::fs::rename(&backup, target);
        }
        return Err(format!("取代資料檔失敗: {e}"));
    }
    if let Some(dataset) = kind.dataset()
        && let Err(e) = import_into_cache(dataset, target, cache_db_path)
    {
        if had_previous {
            let _ = std::fs::rename(&backup, target);
        } else {
            let _ = std::fs::remove_file(target);
        }
        return Err(format!("匯入工坊快取庫失敗，已還原舊檔: {e}"));
    }
    let _ = std::fs::remove_file(&backup);
    Ok(summary)
}

fn validate(kind: ExternalDataKind, source_url: &str, staged: &Path) -> Result<String, String> {
    match kind {
        ExternalDataKind::CommunityRules => prepare_community_rules(staged)
            .map(|rules| format!("{} 條規則", rules.len()))
            .map_err(|e| e.to_string()),
        ExternalDataKind::WorkshopDb | ExternalDataKind::InsteadDb => {
            let dataset = kind.dataset().expect("資料集種類");
            prepare_dataset(dataset, staged)
                .map(|p| format!("{} 筆，版本 {}", p.rows.len(), p.version))
        }
        ExternalDataKind::MultiplayerCompatibility => {
            let payload = prepare_official_compatibility(staged)?;
            // 與原版相同，以固定縮排重寫，方便人工檢查與比較差異。
            let text = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())? + "\n";
            std::fs::write(staged, text).map_err(|e| e.to_string())?;
            let count = match &payload {
                Value::Object(map) => map
                    .get("mods")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len),
                Value::Array(list) => list.len(),
                _ => 0,
            };
            Ok(format!("{count} 筆"))
        }
        ExternalDataKind::MpCompatPackageIds => {
            // 暫存檔是原始碼 ZIP；擷取包名後以快取 JSON 覆寫暫存檔再提交。
            let payload =
                rimcrow_services::multiplayer_compat::build_mp_compat_cache(staged, source_url)?;
            let count = payload["package_ids"].as_array().map_or(0, Vec::len);
            let text = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())? + "\n";
            std::fs::write(staged, text).map_err(|e| e.to_string())?;
            Ok(format!("{count} 個可修正模組"))
        }
    }
}

fn import_into_cache(
    dataset: ExternalDataset,
    path: &Path,
    cache_db_path: &Path,
) -> Result<(), String> {
    let prepared = prepare_dataset(dataset, path)?;
    let mut db = WorkshopCacheDb::open(cache_db_path).map_err(|e| e.to_string())?;
    db.import_prepared_dataset(dataset, path, &prepared)
        .map_err(|e| e.to_string())
}

/// 原版啟動時的 `rebuild_workshop_cache`／`rebuild_instead_cache`：資料檔有變動才重新匯入。
pub fn rebuild_external_caches(paths: &AppPaths) {
    let Ok(db) = WorkshopCacheDb::open(&paths.workshop_cache_db_path()) else {
        return;
    };
    let mut db = db;
    for (dataset, path) in [
        (
            ExternalDataset::WorkshopDb,
            paths.community_workshop_db_path(),
        ),
        (
            ExternalDataset::InsteadDb,
            paths.community_instead_db_path(),
        ),
    ] {
        if !path.exists() || !db.should_rebuild_dataset(dataset, &path).unwrap_or(true) {
            continue;
        }
        if let Ok(prepared) = prepare_dataset(dataset, &path) {
            let _ = db.import_prepared_dataset(dataset, &path, &prepared);
        }
    }
}

/// 以工坊快取庫提供匯入檢查查表。
pub struct CacheSource<'a>(pub &'a WorkshopCacheDb);

impl WorkshopDataSource for CacheSource<'_> {
    fn manifests_by_package_ids(&self, lower_ids: &[String]) -> Result<Vec<Value>, String> {
        self.0
            .manifests_by_package_ids(lower_ids)
            .map_err(|e| e.to_string())
    }

    fn manifests_by_workshop_ids(&self, ids: &[String]) -> Result<Vec<Value>, String> {
        self.0
            .manifests_by_workshop_ids(ids)
            .map_err(|e| e.to_string())
    }

    fn online_rows(&self, ids: &[String]) -> Result<Vec<Value>, String> {
        self.0.online_rows(ids).map_err(|e| e.to_string())
    }

    fn author_rows(&self, steam_ids: &[String]) -> Result<Vec<Value>, String> {
        self.0.author_rows(steam_ids).map_err(|e| e.to_string())
    }

    fn replacements_by_package_ids(&self, lower_ids: &[String]) -> Result<Vec<Value>, String> {
        self.0
            .replacements_by_package_ids(lower_ids)
            .map_err(|e| e.to_string())
    }

    fn replacements_by_old_workshop_ids(&self, ids: &[String]) -> Result<Vec<Value>, String> {
        self.0
            .replacements_by_old_workshop_ids(ids)
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn downloaded_rules_replace_only_when_valid() {
        let dir = tempdir().unwrap();
        let cache = dir.path().join("cache.db");
        let target = dir.path().join("communityRules.json");
        let staged = staged_path(&target);
        std::fs::write(&target, r#"{"old.mod": {}}"#).unwrap();

        std::fs::write(&staged, "<html>not json</html>").unwrap();
        let kind = ExternalDataKind::CommunityRules;
        assert!(commit_external_data(kind, "", &staged, &target, &cache).is_err());
        assert!(!staged.exists());
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            r#"{"old.mod": {}}"#
        );

        std::fs::write(
            &staged,
            r#"{"timestamp": 1, "rules": {"a.mod": {}, "b.mod": {}}}"#,
        )
        .unwrap();
        assert_eq!(
            commit_external_data(kind, "", &staged, &target, &cache),
            Ok("2 條規則".to_string())
        );
        assert!(!staged.exists());
        assert!(std::fs::read_to_string(&target).unwrap().contains("a.mod"));
    }

    #[test]
    fn workshop_db_is_imported_into_cache() {
        let dir = tempdir().unwrap();
        let cache = dir.path().join("cache.db");
        let target = dir.path().join("steamDB.json");
        let staged = staged_path(&target);
        std::fs::write(
            &staged,
            r#"{"version": 3, "database": {"123": {"packageId": "A.B", "name": "AB"}}}"#,
        )
        .unwrap();
        let kind = ExternalDataKind::WorkshopDb;
        assert_eq!(
            commit_external_data(kind, "", &staged, &target, &cache),
            Ok("1 筆，版本 3".to_string())
        );
        let db = WorkshopCacheDb::open(&cache).unwrap();
        assert_eq!(
            db.manifests_by_package_ids(&["a.b".into()]).unwrap().len(),
            1
        );
        assert!(
            !db.should_rebuild_dataset(ExternalDataset::WorkshopDb, &target)
                .unwrap()
        );
    }
}
