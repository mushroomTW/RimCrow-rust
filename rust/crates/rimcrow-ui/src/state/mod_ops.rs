//! 模組掃描、排序、載入順序儲存、備份還原、分享碼與遊戲啟動操作。

use super::RimCrowState;
use super::external_data::CacheSource;
use rimcrow_core::package_tokens::normalize_package_id;
use rimcrow_core::path_utils::{TargetOs, resolve_rimworld_layout};
use rimcrow_core::{ModAssetState, ModInterlock, ModUserMeta};
use rimcrow_engine::load_order::import_check::{
    ImportCheckLookups, ImportCheckReport, InstalledModRef, build_import_check_report,
};
use rimcrow_engine::load_order::{
    ParsedLoadOrderData, build_share_code, create_backup_and_rotate, list_backups,
    parse_mods_config_xml, parse_share_code, write_mods_config_xml_atomic,
};
use rimcrow_engine::rules::{RuleContext, resolve_mod_rules};
use rimcrow_engine::rules_store::load_rule_context;
use rimcrow_engine::scanner::{ScanSource, analyze_load_order, scan_mods_parallel};
use rimcrow_engine::sorter::sort_mods;
use rimcrow_engine::workshop_lookup::{
    install_sources_by_package_ids, replacements_by_old_workshop_id,
    workshop_details_by_package_ids, workshop_details_by_workshop_ids,
};
use rimcrow_services::game::launch_rimworld;
use rimcrow_services::mod_links::{DeployRoots, plan_deploy_paths, sync_managed_links};
use rimcrow_storage::WorkshopCacheDb;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

impl RimCrowState {
    pub fn scan_mods(&mut self) {
        let Some(profile) = self.current_profile().cloned() else {
            self.status_message = "尚未設定遊戲環境 Profile，請先於設定頁或匯入舊資料建立".into();
            return;
        };
        let layout = resolve_rimworld_layout(&profile.game_install_path, TargetOs::current());
        let mut sources = vec![ScanSource {
            root: PathBuf::from(&layout.local_mods_root),
            source_kind: "local".into(),
            store_kind: "local".into(),
        }];
        let library_dir = self.effective_library_dir();
        if let Some(lib) = library_dir.clone() {
            sources.push(ScanSource {
                root: lib,
                source_kind: "library".into(),
                store_kind: "self".into(),
            });
        }
        // 自動納入 Steam 工坊目錄（若環境啟用工坊且存在）
        let workshop_dir = rimcrow_platform::detect_default_rimworld_paths().workshop_dir;
        if profile.use_workshop_mods
            && let Some(ws_dir) = workshop_dir.clone()
        {
            sources.push(ScanSource {
                root: ws_dir,
                source_kind: "workshop".into(),
                store_kind: "workshop".into(),
            });
        }

        let scanned =
            scan_mods_parallel(Some(&PathBuf::from(&layout.official_data_root)), &sources);

        // 同原版 runtime capabilities：Steam 啟動時工坊由 Steam 載入，不部署連結
        let has_ws = workshop_dir.is_some();
        let prefer_steam = profile.prefer_steam_launch;
        let use_ws = profile.use_workshop_mods && !prefer_steam;
        self.deploy_paths = plan_deploy_paths(
            &scanned,
            &DeployRoots {
                dlc_root: layout.official_data_root.clone(),
                local_root: layout.local_mods_root.clone(),
                self_root: library_dir
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_default(),
                workshop_root: workshop_dir
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_default(),
                use_self_mods: profile.use_self_mods,
                detect_workshop: has_ws && (prefer_steam || use_ws),
                deploy_workshop: has_ws && use_ws,
            },
        );
        let link_result = self.sync_runtime_links();

        self.assets_by_id.clear();
        for asset in scanned {
            if let Some(db) = &self.db {
                let _ = db.upsert_mod_asset(&asset);
            }
            self.assets_by_id
                .insert(normalize_package_id(&asset.package_id), asset);
        }

        self.reload_mp_index();

        let mods_cfg = PathBuf::from(&profile.user_data_path)
            .join("Config")
            .join("ModsConfig.xml");
        if let Ok((_, active)) = parse_mods_config_xml(&mods_cfg) {
            self.active_ids = active;
        } else if self.active_ids.is_empty() && self.assets_by_id.contains_key("ludeon.rimworld") {
            self.active_ids = vec!["ludeon.rimworld".into()];
        }

        self.is_dirty = false;
        self.rebuild_inactive_and_issues();
        self.status_message = format!("掃描完成：共 {} 個 Mod 資產", self.assets_by_id.len());
        if let Err(e) = link_result {
            self.status_message = format!("{}；{e}", self.status_message);
        }
    }

    /// 依最近的部署計畫同步遊戲 Mods 目錄中的 `_Link_` 連結。
    pub fn sync_runtime_links(&self) -> Result<(), String> {
        let Some(profile) = self.current_profile() else {
            return Err("目標環境沒有有效的遊戲模組目錄。".into());
        };
        let layout = resolve_rimworld_layout(&profile.game_install_path, TargetOs::current());
        if layout.local_mods_root.trim().is_empty() {
            return Err("目標環境沒有有效的遊戲模組目錄。".into());
        }
        sync_managed_links(
            Path::new(&layout.local_mods_root),
            &self.deploy_paths,
            false,
        )
        .map(|_| ())
    }

    pub fn rebuild_inactive_and_issues(&mut self) {
        let active_set: HashSet<String> = self
            .active_ids
            .iter()
            .map(|id| normalize_package_id(id))
            .collect();
        let mut inactive: Vec<String> = self
            .assets_by_id
            .keys()
            .filter(|k| !active_set.contains(*k))
            .cloned()
            .collect();
        inactive.sort();
        self.inactive_ids = inactive;

        let game_ver = self
            .current_profile()
            .and_then(|p| p.game_version.as_deref());
        self.issues = analyze_load_order(&self.active_ids, &self.assets_by_id, game_ver);
    }

    pub fn auto_sort(&mut self) {
        if self.active_ids.is_empty() {
            self.status_message = "啟用清單為空，無須排序".into();
            return;
        }
        let game_version = self.current_profile().and_then(|p| p.game_version.clone());
        let (ctx, mut load_errors) = match &self.paths {
            Some(paths) => load_rule_context(
                &paths.community_rules_path(),
                &paths.user_rules_path(),
                game_version,
            ),
            None => (
                RuleContext {
                    game_version,
                    ..Default::default()
                },
                Vec::new(),
            ),
        };

        let (metas, all_interlocks) = match &self.db {
            Some(db) => {
                let metas = db.list_user_meta().unwrap_or_else(|e| {
                    load_errors.push(format!("讀取 Mod 使用者資料失敗：{e}"));
                    Vec::new()
                });
                let locks = db.list_interlocks().unwrap_or_else(|e| {
                    load_errors.push(format!("讀取聯鎖失敗：{e}"));
                    Vec::new()
                });
                (metas, locks)
            }
            None => (Vec::new(), Vec::new()),
        };
        let meta_by_id: HashMap<String, ModUserMeta> = metas
            .into_iter()
            .map(|m| (normalize_package_id(&m.mod_id), m))
            .collect();
        let rules_by_id = self
            .assets_by_id
            .iter()
            .map(|(k, a)| (k.clone(), resolve_mod_rules(a, meta_by_id.get(k), &ctx)))
            .collect();

        // 對齊原版 build_atomic_groups：只取啟用 Mod 的 interlock_id 所指的聯鎖。
        let involved: HashSet<&str> = self
            .active_ids
            .iter()
            .filter_map(|id| meta_by_id.get(&normalize_package_id(id)))
            .filter_map(|m| m.interlock_id.as_deref())
            .collect();
        let interlocks: Vec<ModInterlock> = all_interlocks
            .into_iter()
            .filter(|il| involved.contains(il.id.as_str()))
            .collect();

        let res = sort_mods(
            &self.active_ids,
            &self.assets_by_id,
            &rules_by_id,
            &interlocks,
            &self.sort_config,
        );
        self.active_ids = res.sorted_ids;
        self.sort_warnings = res.warnings;
        self.is_dirty = true;
        self.rebuild_inactive_and_issues();
        self.status_message = format!("自動排序完成（{} 條警告）", self.sort_warnings.len());
        if !load_errors.is_empty() {
            self.status_message = format!("{}；{}", self.status_message, load_errors.join("；"));
        }
    }

    pub fn save_load_order(&mut self) {
        let Some(profile) = self.current_profile().cloned() else {
            self.status_message = "無作用中 Profile，無法儲存 ModsConfig.xml".into();
            return;
        };
        let cfg_path = PathBuf::from(&profile.user_data_path)
            .join("Config")
            .join("ModsConfig.xml");
        if cfg_path.is_file()
            && let Some(paths) = &self.paths
        {
            let bdir = paths.data_dir.join("backups").join(&profile.id);
            let _ = create_backup_and_rotate(&cfg_path, &bdir, "manual", 20);
        }
        // 與原版相同直接寫入 Profile 的遊戲版本，未知時留空。
        let ver = profile.game_version.unwrap_or_default();
        match write_mods_config_xml_atomic(&cfg_path, &ver, &self.active_ids, &[]) {
            Ok(()) => {
                self.is_dirty = false;
                self.reload_backups();
                self.status_message =
                    format!("已儲存 ModsConfig.xml（{} 個啟用）", self.active_ids.len());
            }
            Err(e) => self.status_message = format!("儲存失敗: {e}"),
        }
    }

    pub fn toggle_mod(&mut self, pid: &str, activate: bool) {
        let norm = normalize_package_id(pid);
        if activate {
            if !self
                .active_ids
                .iter()
                .any(|x| normalize_package_id(x) == norm)
            {
                self.active_ids.push(norm);
            }
        } else {
            self.active_ids.retain(|x| normalize_package_id(x) != norm);
        }
        self.is_dirty = true;
        self.rebuild_inactive_and_issues();
    }

    pub fn move_active_mod(&mut self, pid: &str, delta: isize) {
        let norm = normalize_package_id(pid);
        let Some(pos) = self
            .active_ids
            .iter()
            .position(|x| normalize_package_id(x) == norm)
        else {
            return;
        };
        let target = (pos as isize + delta)
            .clamp(0, self.active_ids.len().saturating_sub(1) as isize)
            as usize;
        if target != pos {
            let item = self.active_ids.remove(pos);
            self.active_ids.insert(target, item);
            self.is_dirty = true;
            self.rebuild_inactive_and_issues();
        }
    }

    /// 依關鍵字定位並選中清單中的第一個符合模組。
    pub fn locate_mod(&mut self, query: &str, ids: &[String]) {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return;
        }
        for pid in ids {
            let norm = normalize_package_id(pid);
            let matched = norm.contains(&q)
                || self.assets_by_id.get(&norm).is_some_and(|a| {
                    a.name.to_ascii_lowercase().contains(&q)
                        || a.authors
                            .iter()
                            .any(|au| au.to_ascii_lowercase().contains(&q))
                });
            if matched {
                self.selected_mod_id = Some(norm.clone());
                self.status_message = format!("已定位：{norm}");
                return;
            }
        }
        self.status_message = format!("未找到符合「{query}」的模組");
    }

    /// 切換模組是否加入右側「臨時」清單。
    pub fn toggle_temp_mod(&mut self, pid: &str) {
        let norm = normalize_package_id(pid);
        if let Some(pos) = self
            .temp_ids
            .iter()
            .position(|x| normalize_package_id(x) == norm)
        {
            self.temp_ids.remove(pos);
        } else {
            self.temp_ids.push(norm);
        }
    }

    pub fn launch_game(&mut self) {
        let Some(profile) = self.current_profile() else {
            self.status_message = "無作用中 Profile".into();
            return;
        };
        let layout = resolve_rimworld_layout(&profile.game_install_path, TargetOs::current());
        let exe = PathBuf::from(&layout.executable_path);
        if let Err(e) = self.sync_runtime_links() {
            self.status_message = format!("啟動前{e}");
            return;
        }
        match launch_rimworld(&exe, &profile.run_commands, profile.prefer_steam_launch) {
            Ok(_) => self.status_message = "已送出 RimWorld 啟動指令".into(),
            Err(e) => self.status_message = format!("啟動失敗: {e}"),
        }
    }

    pub fn generate_share_code(&mut self) {
        let mut names = Vec::new();
        let mut wids = Vec::new();
        for id in &self.active_ids {
            let asset = self.assets_by_id.get(&normalize_package_id(id));
            names.push(asset.map(|a| a.name.clone()).unwrap_or_default());
            wids.push(
                asset
                    .and_then(|a| a.workshop_id.clone())
                    .unwrap_or_default(),
            );
        }
        // 與原版相同帶入目前 Profile 的遊戲版本，未知時留空。
        let game_version = self
            .current_profile()
            .and_then(|p| p.game_version.clone())
            .unwrap_or_default();
        match build_share_code(
            &self.active_ids,
            &names,
            &wids,
            "RimCrow List",
            &game_version,
        ) {
            Ok(code) => {
                self.share_code_output = code;
                self.status_message = "已產生分享碼".into();
            }
            Err(e) => self.status_message = format!("產生分享碼失敗: {e}"),
        }
    }

    /// 匯入 `RC-` / `RMM1-` 分享碼並套用為目前啟用清單。
    pub fn import_share_code(&mut self, code: &str) {
        match parse_share_code(code.trim()) {
            Ok(parsed) => {
                let report = self.build_import_check(&parsed);
                self.active_ids = parsed
                    .package_ids
                    .into_iter()
                    .map(|id| normalize_package_id(&id))
                    .collect();
                self.is_dirty = true;
                self.rebuild_inactive_and_issues();
                let missing = report
                    .as_ref()
                    .map(|r| r.items.iter().filter(|i| i.status != "exact_match").count())
                    .unwrap_or(0);
                self.import_check_report = report;
                self.status_message = format!(
                    "已匯入分享碼「{}」（{} 個模組，{} 項需留意）",
                    parsed.list_name,
                    self.active_ids.len(),
                    missing
                );
            }
            Err(e) => {
                self.status_message = format!("分享碼解析失敗: {e}");
            }
        }
    }

    /// 以目前環境實際存在的 Mod 建立匯入檢查報告（對應原版 `_build_import_check`）。
    /// 工坊資料集尚未同步到 Rust 版，補全查詢先留空，只依已安裝 Mod 比對。
    fn build_import_check(&self, parsed: &ParsedLoadOrderData) -> Option<ImportCheckReport> {
        let installed: Vec<InstalledModRef> = self
            .assets_by_id
            .values()
            .filter(|a| a.state == ModAssetState::Present)
            .map(|a| InstalledModRef {
                package_id: a.package_id.clone(),
                workshop_id: a.workshop_id.clone().unwrap_or_default(),
                name: a.name.clone(),
                path: a.path.clone(),
                store: a.store.clone(),
            })
            .collect();
        let game_version = self
            .current_profile()
            .and_then(|p| p.game_version.clone())
            .unwrap_or_default();
        let lookups = self.import_check_lookups(parsed, &game_version);
        build_import_check_report(parsed, &installed, &lookups, &game_version).ok()
    }

    /// 原版 `_build_import_check` 的查表：任一查詢失敗時該項退回空表，不影響其餘檢查。
    fn import_check_lookups(
        &self,
        parsed: &ParsedLoadOrderData,
        game_version: &str,
    ) -> ImportCheckLookups {
        let Some(db) = self
            .paths
            .as_ref()
            .and_then(|p| WorkshopCacheDb::open(&p.workshop_cache_db_path()).ok())
        else {
            return ImportCheckLookups::default();
        };
        let src = CacheSource(&db);
        let assets: Vec<_> = self
            .assets_by_id
            .values()
            .map(|a| {
                json!({
                    "package_id": a.package_id,
                    "workshop_id": a.workshop_id,
                    "url": a.url,
                    "name": a.name,
                    "supported_versions": a.supported_versions,
                    "state": a.state.as_str(),
                })
            })
            .collect();
        ImportCheckLookups {
            details_by_package_id: workshop_details_by_package_ids(
                &src,
                &parsed.package_ids,
                game_version,
            )
            .unwrap_or_default(),
            install_sources_by_package_id: install_sources_by_package_ids(
                &src,
                &parsed.package_ids,
                &assets,
                game_version,
            )
            .unwrap_or_default(),
            details_by_workshop_id: workshop_details_by_workshop_ids(&src, &parsed.workshop_ids)
                .unwrap_or_default(),
            replacements_by_old_workshop_id: replacements_by_old_workshop_id(
                &src,
                &parsed.workshop_ids,
            )
            .unwrap_or_default(),
        }
    }

    pub fn reload_backups(&mut self) {
        let Some(paths) = &self.paths else {
            return;
        };
        let pid = self
            .current_profile()
            .map(|p| p.id.as_str())
            .unwrap_or("default");
        let bdir = paths.data_dir.join("backups").join(pid);
        self.backups = list_backups(&bdir).unwrap_or_default();
    }

    /// 從指定備份檔案還原 `ModsConfig.xml`（還原前自動備份現有設定防呆）。
    pub fn restore_backup(&mut self, backup_path: &Path) {
        let Some(profile) = self.current_profile().cloned() else {
            self.status_message = "無作用中 Profile，無法還原備份".into();
            return;
        };
        let cfg_path = PathBuf::from(&profile.user_data_path)
            .join("Config")
            .join("ModsConfig.xml");
        if cfg_path.is_file()
            && let Some(paths) = &self.paths
        {
            let bdir = paths.data_dir.join("backups").join(&profile.id);
            let _ = create_backup_and_rotate(&cfg_path, &bdir, "pre_restore", 20);
        }
        match parse_mods_config_xml(backup_path) {
            Ok((ver, active)) => {
                if let Err(e) = write_mods_config_xml_atomic(&cfg_path, &ver, &active, &[]) {
                    self.status_message = format!("還原寫入失敗: {e}");
                    return;
                }
                self.active_ids = active;
                self.is_dirty = false;
                self.rebuild_inactive_and_issues();
                self.reload_backups();
                self.status_message = format!(
                    "已還原備份 {}（{} 個啟用）",
                    backup_path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("backup"),
                    self.active_ids.len()
                );
            }
            Err(e) => self.status_message = format!("備份檔解析失敗: {e}"),
        }
    }

    /// 停用除 `ludeon.rimworld` 外的全部模組。
    pub fn deactivate_all_non_core(&mut self) {
        self.active_ids
            .retain(|id| normalize_package_id(id) == "ludeon.rimworld");
        self.is_dirty = true;
        self.rebuild_inactive_and_issues();
        self.status_message = "已停用所有非 Core 模組".into();
    }
}
