//! Profile CRUD、舊版匯入、全文搜尋、貼圖／殘留掃描、推薦清單匯出、日誌與系統設定操作。

use super::{AI_KEYRING_ACCOUNT, RimCrowState};
use rimcrow_core::GameProfile;
use rimcrow_core::package_tokens::normalize_package_id;
use rimcrow_legacy_import::{
    ImportReport, import_legacy_main_db, import_legacy_settings_json, import_legacy_workshop_cache,
};
use rimcrow_platform::{load_secret, open_in_system, store_secret};
use rimcrow_services::export::{ExportFormat, ExportModItem, export_recommendation_list};
use rimcrow_services::game::{parse_player_log_errors, read_game_version};
use rimcrow_services::maintenance::find_orphaned_mod_configs;
use rimcrow_services::text_search::{TextSearchQuery, search_in_directory};
use rimcrow_services::texture_opt::{
    TextureExclusions, TextureOptions, TextureOutputFormat, TextureProcessMode,
    list_result_history, scan_mod_textures,
};
use rimcrow_storage::{WorkshopCacheDb, settings::save_settings_atomic};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// 在資料目錄或其 `data` 子目錄（原版安裝目錄）找舊版主資料庫；原版檔名為 `mod_manager.db`。
/// 回傳（資料目錄, 主資料庫路徑）。
fn locate_legacy_main_db(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    [dir.to_path_buf(), dir.join("data")]
        .into_iter()
        .flat_map(|d| {
            ["mod_manager.db", "rimcrow.db"]
                .into_iter()
                .map(move |name| (d.clone(), d.join(name)))
        })
        .find(|(_, db)| db.is_file())
}

impl RimCrowState {
    pub fn run_text_search(&mut self, pattern: &str) {
        let mut hits = Vec::new();
        for id in &self.active_ids {
            if let Some(asset) = self.assets_by_id.get(&normalize_package_id(id))
                && let Ok(mut found) = search_in_directory(
                    &PathBuf::from(&asset.path),
                    &TextSearchQuery {
                        pattern: pattern.to_string(),
                        max_results: 100,
                        ..Default::default()
                    },
                )
            {
                hits.append(&mut found);
            }
        }
        self.search_hits = hits;
        self.status_message = format!("全文搜尋命中 {} 筆", self.search_hits.len());
    }

    /// 原版 `texture_opt_exclusions.json`。
    pub fn texture_exclusions_path(&self) -> Option<PathBuf> {
        self.paths
            .as_ref()
            .map(|p| p.data_dir.join("texture_opt_exclusions.json"))
    }

    /// 原版 `logs/texture-opt/results`。
    pub fn texture_results_dir(&self) -> Option<PathBuf> {
        self.paths
            .as_ref()
            .map(|p| p.data_dir.join("logs").join("texture-opt").join("results"))
    }

    pub fn reload_texture_history(&mut self) {
        if let Some(dir) = self.texture_results_dir() {
            self.texture_history = list_result_history(&dir);
        }
    }

    /// 由設定組出貼圖選項。
    pub fn texture_options(&self, format: TextureOutputFormat) -> TextureOptions {
        let t = &self.settings.texture;
        TextureOptions {
            format,
            process_mode: TextureProcessMode::from_str_lossy(&t.process_mode),
            generate_mipmaps: t.generate_mipmaps,
            scale_percent: TextureOptions::normalize_scale(t.scale_percent),
            min_output_size: t.min_output_size,
            skip_out_of_range: t.skip_small_textures,
            min_dimension: t.min_dimension,
            max_source_dimension: t.max_source_dimension,
        }
    }

    /// 切換模組或單一檔案的貼圖排除（`rel_path` 為 None 時是整個模組）。
    pub fn set_texture_exclusion(
        &mut self,
        package_id: &str,
        mod_path: &str,
        rel_path: Option<&str>,
        excluded: bool,
    ) {
        let Some(path) = self.texture_exclusions_path() else {
            return;
        };
        let mut excl = TextureExclusions::load(&path);
        match rel_path {
            Some(rel) => excl.set_file(mod_path, rel, excluded),
            None => excl.set_mod(package_id, excluded),
        }
        self.status_message = match excl.save(&path) {
            Ok(()) => {
                if rel_path.is_none() {
                    for stat in &mut self.texture_analysis {
                        if stat.package_id.eq_ignore_ascii_case(package_id) {
                            stat.mod_excluded = excluded;
                        }
                    }
                }
                let what = rel_path.unwrap_or(package_id);
                if excluded {
                    format!("已排除貼圖處理：{what}")
                } else {
                    format!("已取消排除：{what}")
                }
            }
            Err(e) => format!("儲存排除清單失敗：{e}"),
        };
    }

    pub fn scan_textures_and_residue(&mut self) {
        self.texture_summaries = self
            .active_ids
            .iter()
            .filter_map(|id| self.assets_by_id.get(&normalize_package_id(id)))
            .map(|a| scan_mod_textures(&PathBuf::from(&a.path)))
            .filter(|s| s.png_count + s.dds_count + s.zstd_count > 0)
            .collect();
        if let Some(profile) = self.current_profile() {
            let cfg_dir = PathBuf::from(&profile.user_data_path).join("Config");
            let known: HashSet<String> = self.assets_by_id.keys().cloned().collect();
            self.orphaned_configs =
                find_orphaned_mod_configs(&cfg_dir, &known).orphaned_config_files;
        }
        self.status_message = format!(
            "貼圖掃描完成（{} 個含貼圖 Mod，{} 筆殘留設定）",
            self.texture_summaries.len(),
            self.orphaned_configs.len()
        );
    }

    pub fn export_recommendations(&mut self, format: ExportFormat) {
        let Some(paths) = &self.paths else {
            return;
        };
        let ext = match format {
            ExportFormat::Txt => "txt",
            ExportFormat::Markdown => "md",
            ExportFormat::Docx => "docx",
            ExportFormat::Pdf => "pdf",
        };
        let dest = paths
            .data_dir
            .join("exports")
            .join(format!("rimcrow_list.{ext}"));
        let items: Vec<ExportModItem> = self
            .active_ids
            .iter()
            .enumerate()
            .map(|(idx, id)| {
                let norm = normalize_package_id(id);
                let a = self.assets_by_id.get(&norm);
                ExportModItem {
                    sequence: idx + 1,
                    package_id: norm,
                    display_name: a.map(|m| m.name.clone()).unwrap_or_else(|| id.clone()),
                    authors: a.map(|m| m.authors.clone()).unwrap_or_default(),
                    supported_versions: a.map(|m| m.supported_versions.clone()).unwrap_or_default(),
                    description: a.and_then(|m| m.description.clone()).unwrap_or_default(),
                    url: a.and_then(|m| m.url.clone()),
                    tags: vec![],
                }
            })
            .collect();
        match export_recommendation_list("RimCrow Mod 推薦清單", &items, format, &dest) {
            Ok(()) => self.status_message = format!("已匯出至 {}", dest.display()),
            Err(e) => self.status_message = format!("匯出失敗: {e}"),
        }
    }

    pub fn reload_player_log(&mut self) {
        let Some(profile) = self.current_profile() else {
            self.status_message = "無作用中 Profile".into();
            return;
        };
        let log_path = PathBuf::from(&profile.user_data_path).join("Player.log");
        match parse_player_log_errors(&log_path) {
            Ok(groups) => {
                self.log_groups = groups;
                self.status_message =
                    format!("日誌解析完成（{} 組錯誤/警告）", self.log_groups.len());
            }
            Err(e) => self.status_message = format!("日誌讀取失敗: {e}"),
        }
    }

    pub fn save_settings(&mut self) {
        let Some(paths) = &self.paths else {
            return;
        };
        match save_settings_atomic(&paths.settings_toml_path(), &self.settings) {
            Ok(()) => {
                self.status_message =
                    format!("設定已儲存至 {}", paths.settings_toml_path().display())
            }
            Err(e) => self.status_message = format!("設定儲存失敗: {e}"),
        }
    }

    pub fn open_target_externally(&mut self, target: &str) {
        if let Err(e) = open_in_system(target) {
            self.status_message = format!("開啟失敗: {e}");
        }
    }

    /// 新增或更新目前選取的遊戲環境 Profile，並持久化至 `MainDatabase`。
    pub fn create_or_update_profile(
        &mut self,
        name: &str,
        game_install_path: &str,
        user_data_path: &str,
        game_version: &str,
    ) {
        let trimmed_name = name.trim();
        let install = game_install_path.trim();
        let user_data = user_data_path.trim();
        if trimmed_name.is_empty() || install.is_empty() || user_data.is_empty() {
            self.status_message = "Profile 名稱、遊戲安裝路徑與使用者資料路徑皆不可為空".into();
            return;
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        // 版本欄留空時與原版相同，改讀遊戲目錄的 Version.txt。
        let ver = game_version.trim();
        let game_version = if ver.is_empty() {
            read_game_version(install)
        } else {
            Some(ver.to_string())
        };
        let profile = if let Some(existing) = self.current_profile() {
            let mut updated = existing.clone();
            updated.name = trimmed_name.to_string();
            updated.game_install_path = install.to_string();
            updated.user_data_path = user_data.to_string();
            updated.game_version = game_version;
            updated
        } else {
            GameProfile {
                id: format!("profile_{now}"),
                name: trimmed_name.to_string(),
                description: None,
                game_version,
                game_install_path: install.to_string(),
                user_data_path: user_data.to_string(),
                run_commands: Vec::new(),
                prefer_steam_launch: false,
                use_workshop_mods: true,
                use_self_mods: true,
                is_steam: true,
                inactive_mods_order: Vec::new(),
                temp_mods_order: Vec::new(),
                last_played_time: 0,
                created_time: now,
            }
        };

        if let Some(db) = &self.db {
            if let Err(e) = db.upsert_profile(&profile) {
                self.status_message = format!("儲存 Profile 失敗: {e}");
                return;
            }
            if let Ok(list) = db.list_profiles() {
                self.profiles = list;
            }
        } else {
            self.profiles.push(profile.clone());
        }

        if let Some(idx) = self.profiles.iter().position(|p| p.id == profile.id) {
            self.active_profile_idx = idx;
        }
        self.settings.general.active_profile_id = Some(profile.id.clone());
        self.reload_backups();
        self.status_message = format!("已儲存 Profile：{}", profile.name);
    }

    /// 刪除目前作用中的 Profile。
    pub fn delete_current_profile(&mut self) {
        let Some(profile) = self.current_profile().cloned() else {
            self.status_message = "目前無可刪除的 Profile".into();
            return;
        };
        if let Some(db) = &self.db {
            if let Err(e) = db.delete_profile(&profile.id) {
                self.status_message = format!("刪除 Profile 失敗: {e}");
                return;
            }
            self.profiles = db.list_profiles().unwrap_or_default();
        } else {
            self.profiles.retain(|p| p.id != profile.id);
        }
        self.active_profile_idx = 0;
        self.settings.general.active_profile_id = self.current_profile().map(|p| p.id.clone());
        self.reload_backups();
        self.status_message = format!("已刪除 Profile：{}", profile.name);
    }

    /// 依 `Version.txt` 更新目前 Profile 的遊戲版本（對齊原版 `update_version`，
    /// 於啟動與切換 Profile 時執行）。寫入資料庫失敗時回傳錯誤訊息，由呼叫端顯示。
    pub fn refresh_game_version(&mut self) -> Result<(), String> {
        let Some(profile) = self.profiles.get_mut(self.active_profile_idx) else {
            return Ok(());
        };
        let detected = read_game_version(&profile.game_install_path);
        if profile.game_version == detected {
            return Ok(());
        }
        profile.game_version = detected;
        match &self.db {
            Some(db) => db
                .upsert_profile(profile)
                .map_err(|e| format!("儲存遊戲版本失敗: {e}")),
            None => Ok(()),
        }
    }

    /// 切換作用中 Profile。
    pub fn select_profile(&mut self, idx: usize) {
        if idx < self.profiles.len() {
            self.active_profile_idx = idx;
            self.settings.general.active_profile_id = Some(self.profiles[idx].id.clone());
            let refreshed = self.refresh_game_version();
            self.reload_backups();
            // 依新 Profile 的路徑與遊戲版本重新掃描，問題標記才不會停在上一個環境。
            self.scan_mods();
            let name = &self.profiles[idx].name;
            self.status_message = match refreshed {
                Ok(()) => format!("已切換至 Profile：{name}"),
                Err(e) => format!("已切換至 Profile：{name}（{e}）"),
            };
        }
    }

    /// 單向唯讀匯入舊版 RimCrow 資料目錄（或其主資料庫檔 `mod_manager.db`）。
    pub fn import_legacy_data(&mut self, legacy_input: &str) {
        let input = PathBuf::from(legacy_input.trim());
        if legacy_input.trim().is_empty() || !input.exists() {
            self.status_message = "請輸入有效的舊版 RimCrow 資料目錄或 mod_manager.db 路徑".into();
            return;
        }
        let (base_dir, db_path) = if input.is_file() {
            (
                input.parent().unwrap_or(Path::new(".")).to_path_buf(),
                input.clone(),
            )
        } else {
            match locate_legacy_main_db(&input) {
                Some(found) => found,
                None => {
                    self.status_message = format!(
                        "在 {} 與其 data 子目錄找不到舊版主資料庫 mod_manager.db",
                        input.display()
                    );
                    return;
                }
            }
        };
        let Some(db) = self.db.as_mut() else {
            self.status_message = "主資料庫尚未開啟，無法執行匯入".into();
            return;
        };

        let mut report = ImportReport::default();
        if db_path.is_file()
            && let Err(e) = import_legacy_main_db(&db_path, db, &mut report)
        {
            self.status_message = format!("匯入舊版主資料庫失敗: {e}");
            return;
        }
        if let Some(paths) = &self.paths {
            let ext_db = base_dir.join("workshop_cache.db");
            if ext_db.is_file()
                && let Ok(cache) = WorkshopCacheDb::open(&paths.workshop_cache_db_path())
            {
                let _ = import_legacy_workshop_cache(&ext_db, &cache, &mut report);
            }
        }
        for cfg_name in ["config.json", "settings.json"] {
            let cfg_file = base_dir.join(cfg_name);
            if cfg_file.is_file()
                && let Ok(imported_settings) = import_legacy_settings_json(&cfg_file, &mut report)
            {
                self.settings = imported_settings;
                self.dark_mode = self.settings.theme.mode != "light";
                self.locales.current_lang = self.settings.general.language.clone();
                break;
            }
        }

        if let Ok(list) = db.list_profiles() {
            self.profiles = list;
            if let Some(active_id) = &self.settings.general.active_profile_id
                && let Some(pos) = self.profiles.iter().position(|p| &p.id == active_id)
            {
                self.active_profile_idx = pos;
            }
        }
        self.reload_backups();
        let summary = format!(
            "匯入完成：Profiles {}、Mods {}、群組 {}、快取 {}（原檔未修改）",
            report.profiles_imported,
            report.mod_assets_imported,
            report.groups_imported,
            report.workshop_manifest_imported
        );
        self.legacy_import_summary = summary.clone();
        self.status_message = summary;
    }

    /// 儲存 AI API Key 至系統憑證管理員（不明文落盤）。
    pub fn save_ai_api_key(&mut self, key: &str) {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            self.status_message = "API Key 為空，未更新系統憑證".into();
            return;
        }
        match store_secret(AI_KEYRING_ACCOUNT, trimmed) {
            Ok(()) => self.status_message = "AI API Key 已安全儲存至系統 Keyring".into(),
            Err(e) => self.status_message = format!("儲存 Keyring 失敗: {e}"),
        }
    }

    /// 從系統憑證管理員讀取 AI API Key。
    pub fn load_ai_api_key(&self) -> String {
        load_secret(AI_KEYRING_ACCOUNT)
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    /// 彙整目前環境、模組衝突與 `Player.log` 錯誤摘要供 AI 診斷。
    pub fn build_diagnostic_context_prompt(&self) -> String {
        let profile_info = self
            .current_profile()
            .map(|p| {
                format!(
                    "{} (版本: {})",
                    p.name,
                    p.game_version.as_deref().unwrap_or("未知")
                )
            })
            .unwrap_or_else(|| "未設定 Profile".into());
        let issue_lines: Vec<String> = self
            .issues
            .iter()
            .take(15)
            .map(|i| format!("- [{}] {}", i.package_id, i.message))
            .collect();
        let log_lines: Vec<String> = self
            .log_groups
            .iter()
            .take(15)
            .map(|g| format!("- [{} x{}] {}", g.level.as_str(), g.count, g.signature))
            .collect();
        format!(
            "請協助診斷以下 RimWorld 模組與遊戲日誌狀態，並以繁體中文給出具體排查與排序建議：\n\
            環境：{profile_info}\n\
            啟用模組數：{}\n\
            載入順序診斷問題（前 15 筆）：\n{}\n\
            Player.log 錯誤分組（前 15 筆）：\n{}",
            self.active_ids.len(),
            if issue_lines.is_empty() {
                "無".into()
            } else {
                issue_lines.join("\n")
            },
            if log_lines.is_empty() {
                "無".into()
            } else {
                log_lines.join("\n")
            }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn locate_legacy_db_in_data_dir_or_install_dir() {
        let dir = tempdir().unwrap();
        assert!(locate_legacy_main_db(dir.path()).is_none());

        // 原版安裝目錄：主資料庫在 data 子目錄。
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("mod_manager.db"), b"").unwrap();
        assert_eq!(
            locate_legacy_main_db(dir.path()),
            Some((data.clone(), data.join("mod_manager.db")))
        );
        // 直接給原版 data 目錄。
        assert_eq!(
            locate_legacy_main_db(&data),
            Some((data.clone(), data.join("mod_manager.db")))
        );
    }
}
