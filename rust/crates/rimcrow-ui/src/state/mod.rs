//! RimCrow GPUI 應用程式核心狀態模組（拆分為核心狀態、Mod 操作與工具／設定操作）。

pub mod ai_tasks;
pub mod external_data;
pub mod installs;
mod mod_ops;
mod tools_ops;

use crate::i18n::LocaleCatalog;
use rimcrow_core::{GameProfile, ModAsset};
use rimcrow_engine::load_order::LoadOrderBackupInfo;
use rimcrow_engine::load_order::import_check::ImportCheckReport;
use rimcrow_engine::scanner::ModIssue;
use rimcrow_engine::sorter::{SortConfig, SortStrategy, SortWarning};
use rimcrow_services::game::LogErrorGroup;
use rimcrow_services::text_search::TextSearchHit;
use rimcrow_services::texture_opt::TextureScanSummary;
use rimcrow_storage::settings::{SortSettings, load_settings};
use rimcrow_storage::{AppPaths, AppSettings, MainDatabase};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub(super) const AI_KEYRING_ACCOUNT: &str = "ai_api_key";

/// 取得共用的 Tokio Multi-Thread Runtime，供背景非同步網路與 AI 呼叫使用。
pub fn shared_runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("建立 Tokio Runtime 失敗")
    })
}

/// 清單顯示排序模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListSortMode {
    Default,
    Name,
    Author,
    /// 依 Multiplayer 聯機相容狀態（原版 `sort_rank`）。
    MpCompat,
}

impl ListSortMode {
    pub fn next(self) -> Self {
        match self {
            Self::Default => Self::Name,
            Self::Name => Self::Author,
            Self::Author => Self::MpCompat,
            Self::MpCompat => Self::Default,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "預設",
            Self::Name => "名稱",
            Self::Author => "作者",
            Self::MpCompat => "聯機相容",
        }
    }
}

/// AI 對話角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatRole {
    User,
    Assistant,
}

impl ChatRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Assistant => "assistant",
        }
    }
}

/// UI 對話訊息結構。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiChatMessage {
    pub role: ChatRole,
    pub content: String,
}

impl UiChatMessage {
    pub fn new(role: ChatRole, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
        }
    }
}

/// 主應用程式狀態。
pub struct RimCrowState {
    pub paths: Option<AppPaths>,
    pub settings: AppSettings,
    pub db: Option<MainDatabase>,
    pub locales: LocaleCatalog,
    pub profiles: Vec<GameProfile>,
    pub active_profile_idx: usize,
    pub assets_by_id: HashMap<String, ModAsset>,
    /// 最近一次掃描產生的模組庫連結部署計畫（同原版 deploy_paths）。
    pub deploy_paths: Vec<String>,
    pub active_ids: Vec<String>,
    pub inactive_ids: Vec<String>,
    pub temp_ids: Vec<String>,
    pub selected_mod_id: Option<String>,
    pub is_dirty: bool,
    pub simple_view: bool,
    pub inactive_sort_mode: ListSortMode,
    pub inactive_sort_asc: bool,
    pub active_sort_mode: ListSortMode,
    pub active_sort_asc: bool,
    pub issues: Vec<ModIssue>,
    pub sort_config: SortConfig,
    pub sort_warnings: Vec<SortWarning>,
    pub backups: Vec<LoadOrderBackupInfo>,
    pub search_hits: Vec<TextSearchHit>,
    pub texture_summaries: Vec<TextureScanSummary>,
    /// 最近一次貼圖分析結果。
    pub texture_analysis: Vec<rimcrow_services::texture_opt::TextureModStat>,
    /// 最近的貼圖任務結果紀錄（新到舊）。
    pub texture_history: Vec<rimcrow_services::texture_opt::TextureResultRecord>,
    pub orphaned_configs: Vec<PathBuf>,
    pub log_groups: Vec<LogErrorGroup>,
    pub ai_messages: Vec<UiChatMessage>,
    pub ai_busy: bool,
    pub share_code_output: String,
    pub import_check_report: Option<ImportCheckReport>,
    pub workshop_lookup_result: String,
    /// 目前背景長任務的取消旗標（None 表示沒有任務）。
    pub task_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// 最近解析的工坊合集（合集 ID, 子項目 ID）；操作時合集 ID 會展開成子項目。
    pub parsed_collection: Option<(String, Vec<String>)>,
    /// Git 倉庫與 zip 直連的訂閱紀錄。
    pub remote_sources: Vec<rimcrow_core::RemoteSource>,
    /// GitHub 動態鏡像目錄（快取於 `cache/github_mirror_catalog.json`）。
    pub mirror_catalog: rimcrow_services::mirror_catalog::MirrorCatalog,
    /// Multiplayer 相容表索引；功能關閉或未安裝 Multiplayer 時為 None。
    pub mp_index: Option<rimcrow_services::multiplayer_compat::MpCompatIndex>,
    /// 模組使用者資料（別名、備註等），鍵為正規化 packageId。
    pub user_meta: HashMap<String, rimcrow_core::ModUserMeta>,
    /// 最近一次 AI 翻譯的模組簡介（packageId, 譯文）。
    pub translated_description: Option<(String, String)>,
    /// 介面翻譯管理面板狀態。
    pub translation_ui: crate::views::translation_view::TranslationUiState,
    /// 正在詳情面板手動編輯別名的模組（正規化 packageId）。
    pub meta_editing: Option<String>,
    pub legacy_import_summary: String,
    pub status_message: String,
    pub dark_mode: bool,
}

impl RimCrowState {
    pub fn bootstrap() -> Self {
        let paths = AppPaths::resolve(None).ok();
        if let Some(p) = paths.clone() {
            // 與原版啟動時的背景預熱相同：資料檔有變動才重新匯入工坊快取庫。
            std::thread::spawn(move || external_data::rebuild_external_caches(&p));
        }
        let settings = paths
            .as_ref()
            .and_then(|p| load_settings(&p.settings_toml_path()).ok())
            .unwrap_or_default();
        let db = paths
            .as_ref()
            .and_then(|p| MainDatabase::open(&p.main_db_path()).ok());
        let profiles = db
            .as_ref()
            .and_then(|d| d.list_profiles().ok())
            .unwrap_or_default();
        let dark_mode = settings.theme.mode != "light";
        let mut locales = LocaleCatalog::load(&settings.general.language);
        if let Some(p) = &paths {
            locales.load_user_overrides(&p.data_dir.join("locales"));
        }
        let sort_config = sort_config_from_settings(&settings.sort);

        let mut state = Self {
            paths,
            settings,
            db,
            locales,
            profiles,
            active_profile_idx: 0,
            assets_by_id: HashMap::new(),
            deploy_paths: Vec::new(),
            active_ids: Vec::new(),
            inactive_ids: Vec::new(),
            temp_ids: Vec::new(),
            selected_mod_id: None,
            is_dirty: false,
            simple_view: true,
            inactive_sort_mode: ListSortMode::Default,
            inactive_sort_asc: true,
            active_sort_mode: ListSortMode::Default,
            active_sort_asc: true,
            issues: Vec::new(),
            sort_config,
            sort_warnings: Vec::new(),
            backups: Vec::new(),
            search_hits: Vec::new(),
            texture_summaries: Vec::new(),
            texture_analysis: Vec::new(),
            texture_history: Vec::new(),
            orphaned_configs: Vec::new(),
            log_groups: Vec::new(),
            ai_messages: vec![UiChatMessage::new(
                ChatRole::Assistant,
                "歡迎使用 RimCrow Rust 原生診斷助手。請先於主頁掃描 Mod 或載入 Player.log。",
            )],
            ai_busy: false,
            share_code_output: String::new(),
            import_check_report: None,
            workshop_lookup_result: String::new(),
            task_cancel: None,
            parsed_collection: None,
            remote_sources: Vec::new(),
            mirror_catalog: Default::default(),
            mp_index: None,
            user_meta: HashMap::new(),
            translated_description: None,
            translation_ui: Default::default(),
            meta_editing: None,
            legacy_import_summary: String::new(),
            status_message: "就緒".into(),
            dark_mode,
        };
        state.reload_backups();
        state.reload_remote_sources();
        state.reload_user_meta();
        state.reload_mirror_catalog();
        state.reload_texture_history();
        if state.profiles.is_empty() {
            let (def_install, def_user) = Self::detect_default_rimworld_paths();
            if Path::new(&def_install).is_dir() && Path::new(&def_user).is_dir() {
                state.create_or_update_profile("Default", &def_install, &def_user, "");
                state.scan_mods();
            }
        } else {
            let refreshed = state.refresh_game_version();
            state.scan_mods();
            if let Err(e) = refreshed {
                state.status_message = e;
            }
        }
        state
    }

    /// 把目前排序設定寫回設定檔，讓下次啟動沿用。
    pub fn persist_sort_config(&mut self) {
        let c = &self.sort_config;
        self.settings.sort = SortSettings {
            auto_sort_strategy: match c.strategy {
                SortStrategy::Classic => "classic_sort_logic",
                SortStrategy::EdgeEnhanced => "edge_enhanced_sort_logic",
            }
            .to_string(),
            regular_mods_follow_dependencies: c.regular_mods_follow_dependencies,
            language_packs_follow_targets: c.language_packs_follow_targets,
            wide_language_pack_detection: c.wide_language_pack_detection,
        };
        self.save_settings();
    }

    pub fn current_profile(&self) -> Option<&GameProfile> {
        self.profiles.get(self.active_profile_idx)
    }

    /// 透過 `rimcrow-platform` 跨平台偵測本機 RimWorld 預設安裝與使用者資料目錄。
    pub fn detect_default_rimworld_paths() -> (String, String) {
        let detected = rimcrow_platform::detect_default_rimworld_paths();
        let install = detected
            .game_dir
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let user_data = detected
            .config_dir
            .and_then(|c| c.parent().map(|p| p.display().to_string()))
            .unwrap_or_default();
        (install, user_data)
    }
}

/// 依設定檔建立排序設定；與原版 mgr_sorter 相同，策略值去頭尾空白後若不認得就退回經典策略。
fn sort_config_from_settings(s: &SortSettings) -> SortConfig {
    SortConfig {
        strategy: if s.auto_sort_strategy.trim() == "edge_enhanced_sort_logic" {
            SortStrategy::EdgeEnhanced
        } else {
            SortStrategy::Classic
        },
        regular_mods_follow_dependencies: s.regular_mods_follow_dependencies,
        language_packs_follow_targets: s.language_packs_follow_targets,
        wide_language_pack_detection: s.wide_language_pack_detection,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rimcrow_engine::load_order::{parse_mods_config_xml, write_mods_config_xml_atomic};
    use tempfile::tempdir;

    fn dummy_state() -> RimCrowState {
        RimCrowState {
            paths: None,
            settings: AppSettings::default(),
            db: Some(MainDatabase::open_in_memory().unwrap()),
            locales: LocaleCatalog::load("zh-TW"),
            profiles: Vec::new(),
            active_profile_idx: 0,
            assets_by_id: HashMap::new(),
            deploy_paths: Vec::new(),
            active_ids: Vec::new(),
            inactive_ids: Vec::new(),
            temp_ids: Vec::new(),
            selected_mod_id: None,
            is_dirty: false,
            simple_view: true,
            inactive_sort_mode: ListSortMode::Default,
            inactive_sort_asc: true,
            active_sort_mode: ListSortMode::Default,
            active_sort_asc: true,
            issues: Vec::new(),
            sort_config: SortConfig::default(),
            sort_warnings: Vec::new(),
            backups: Vec::new(),
            search_hits: Vec::new(),
            texture_summaries: Vec::new(),
            texture_analysis: Vec::new(),
            texture_history: Vec::new(),
            orphaned_configs: Vec::new(),
            log_groups: Vec::new(),
            ai_messages: Vec::new(),
            ai_busy: false,
            share_code_output: String::new(),
            import_check_report: None,
            workshop_lookup_result: String::new(),
            task_cancel: None,
            parsed_collection: None,
            remote_sources: Vec::new(),
            mirror_catalog: Default::default(),
            mp_index: None,
            user_meta: HashMap::new(),
            translated_description: None,
            translation_ui: Default::default(),
            meta_editing: None,
            legacy_import_summary: String::new(),
            status_message: String::new(),
            dark_mode: true,
        }
    }

    #[test]
    fn sort_config_defaults_match_original() {
        let c = sort_config_from_settings(&SortSettings::default());
        assert_eq!(c.strategy, SortStrategy::EdgeEnhanced);
        assert!(!c.regular_mods_follow_dependencies);
        assert!(!c.language_packs_follow_targets);
        assert!(!c.wide_language_pack_detection);
        for raw in ["classic_sort_logic", "unknown", ""] {
            let s = SortSettings {
                auto_sort_strategy: raw.into(),
                ..SortSettings::default()
            };
            assert_eq!(
                sort_config_from_settings(&s).strategy,
                SortStrategy::Classic
            );
        }
    }

    #[test]
    fn share_code_roundtrip_and_deactivate_non_core() {
        let mut st = dummy_state();
        st.active_ids = vec!["ludeon.rimworld".into(), "brrainz.harmony".into()];
        st.generate_share_code();
        let code = st.share_code_output.clone();
        assert!(code.starts_with("RC-"));

        st.deactivate_all_non_core();
        assert_eq!(st.active_ids, vec!["ludeon.rimworld".to_string()]);

        st.import_share_code(&code);
        assert_eq!(
            st.active_ids,
            vec!["ludeon.rimworld".to_string(), "brrainz.harmony".to_string()]
        );
        let report = st
            .import_check_report
            .as_ref()
            .expect("匯入後應產生檢查報告");
        assert_eq!(report.items.len(), 2);
    }

    #[test]
    fn profile_crud_and_backup_restore() {
        let dir = tempdir().unwrap();
        let user_data = dir.path().join("UserData");
        let cfg_dir = user_data.join("Config");
        std::fs::create_dir_all(&cfg_dir).unwrap();
        let backup_file = dir.path().join("backup_ModsConfig.xml");
        write_mods_config_xml_atomic(
            &backup_file,
            "1.5.4104",
            &["ludeon.rimworld".into(), "brrainz.harmony".into()],
            &[],
        )
        .unwrap();

        let mut st = dummy_state();
        st.create_or_update_profile(
            "主測試檔",
            "C:\\RimWorld",
            user_data.to_str().unwrap(),
            "1.5",
        );
        assert_eq!(st.profiles.len(), 1);

        st.restore_backup(&backup_file);
        assert_eq!(st.active_ids.len(), 2);
        let (_, saved) = parse_mods_config_xml(&cfg_dir.join("ModsConfig.xml")).unwrap();
        assert_eq!(saved, vec!["ludeon.rimworld", "brrainz.harmony"]);

        st.delete_current_profile();
        assert!(st.profiles.is_empty());
    }
}
