//! RimCrow GPUI 視圖模組、四欄常駐工作區與彈窗覆蓋層狀態定義。

pub mod ai_jobs;
pub mod logs_ai_view;
pub mod rules_backups_view;
pub mod settings_view;
pub mod tasks;
pub mod thumbs;
pub mod tools_view;
pub mod translation_view;
pub mod workshop_view;
pub mod workspace_columns;

use crate::state::RimCrowState;
use gpui::{AppContext as _, Context, Entity, Window};
use gpui_component::input::InputState;

/// 右側輔助欄分頁（對齊原版 `App.vue` SIDEBAR_TABS）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarTab {
    Temp,
    Disabled,
    Group,
    Backup,
}

impl SidebarTab {
    pub const ALL: &[SidebarTab] = &[
        SidebarTab::Temp,
        SidebarTab::Disabled,
        SidebarTab::Group,
        SidebarTab::Backup,
    ];

    pub fn locale_key(&self) -> (&'static str, &'static str) {
        match self {
            Self::Temp => ("ui.app.sidebar.temp", "臨時"),
            Self::Disabled => ("ui.app.sidebar.disabled", "禁用"),
            Self::Group => ("ui.app.sidebar.group", "分組"),
            Self::Backup => ("ui.app.sidebar.backup", "備份"),
        }
    }
}

/// 頂部機能觸發的彈窗 / 抽屜覆蓋層。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveModal {
    None,
    WorkspaceHub,
    TextureOpt,
    FileSearch,
    ResidueCleanup,
    LogAi,
    LoadOrderShare,
    Folders,
    Rules,
    Settings,
    Translation,
}

impl ActiveModal {
    pub fn locale_key(&self) -> (&'static str, &'static str) {
        match self {
            Self::None => ("", ""),
            Self::WorkspaceHub => ("ui.header.workspace_hub", "庫存樞紐與創意工坊"),
            Self::TextureOpt => ("ui.modal.texture_opt", "貼圖優化與匯出工具"),
            Self::FileSearch => ("ui.modal.file_search", "檔案內容全文搜尋"),
            Self::ResidueCleanup => ("ui.modal.residue_cleanup", "卸載殘留設定清理"),
            Self::LogAi => ("ui.modal.log_ai", "遊戲日誌與 AI 診斷助手"),
            Self::LoadOrderShare => ("ui.modal.load_order_share", "載入順序分享碼與匯出"),
            Self::Folders => ("ui.modal.folders", "快速開啟遊戲與系統目錄"),
            Self::Rules => ("ui.modal.rules", "排序規則與備份管理"),
            Self::Settings => ("ui.modal.settings", "系統與環境設定"),
            Self::Translation => ("ui.modal.translation_manager", "介面翻譯管理"),
        }
    }
}

/// 單一模組清單欄的定位與篩選輸入框群組。
pub struct ColumnInputs {
    pub locate: Entity<InputState>,
    pub filter: Entity<InputState>,
}

/// 三組主工作區清單輸入框集合。
pub struct ListFilterInputs {
    pub inactive: ColumnInputs,
    pub active: ColumnInputs,
    pub temp: ColumnInputs,
}

/// 各彈窗面板使用的表單輸入框集合。
pub struct ModalInputs {
    pub share_code: Entity<InputState>,
    pub text_search: Entity<InputState>,
    pub workshop_query: Entity<InputState>,
    /// Git / zip 安裝的壓縮包內部路徑（多模組倉庫時指定）。
    pub remote_subpath: Entity<InputState>,
    pub ai_prompt: Entity<InputState>,
    /// 翻譯管理的篩選與編輯輸入框。
    pub translation_filter: Entity<InputState>,
    /// 詳情面板手動編輯的別名與備註。
    pub meta_alias: Entity<InputState>,
    pub meta_notes: Entity<InputState>,
    pub translation_edit: Entity<InputState>,
    /// 外部資料下載網址（順序同 `ExternalDataKind::ALL`）。
    pub external_urls: Vec<Entity<InputState>>,
    pub profile_name: Entity<InputState>,
    pub game_path: Entity<InputState>,
    pub user_data_path: Entity<InputState>,
    pub game_version: Entity<InputState>,
    pub legacy_dir: Entity<InputState>,
    pub ai_base_url: Entity<InputState>,
    pub ai_model: Entity<InputState>,
    pub ai_api_key: Entity<InputState>,
}

fn new_column_inputs(window: &mut Window, cx: &mut Context<RimCrowApp>) -> ColumnInputs {
    ColumnInputs {
        locate: cx.new(|cx| InputState::new(window, cx).placeholder("輸入關鍵字定位Mod位置……")),
        filter: cx.new(|cx| InputState::new(window, cx).placeholder("輸入關鍵字篩選Mod……")),
    }
}

/// 主應用程式 GPUI 根視圖。
pub struct RimCrowApp {
    pub state: RimCrowState,
    pub sidebar_tab: SidebarTab,
    pub active_modal: ActiveModal,
    pub list_inputs: ListFilterInputs,
    pub modal_inputs: ModalInputs,
    /// 清單縮圖快取：來源圖路徑 → 縮圖（None 表示產生中或失敗）。
    pub thumbs: std::collections::HashMap<String, Option<std::path::PathBuf>>,
}

impl RimCrowApp {
    pub fn new(state: RimCrowState, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let initial_profile = state.current_profile().cloned();
        let initial_api_key = state.load_ai_api_key();
        let initial_base_url = state.settings.ai.base_url.clone();
        let initial_model = state.settings.ai.model.clone();

        let list_inputs = ListFilterInputs {
            inactive: new_column_inputs(window, cx),
            active: new_column_inputs(window, cx),
            temp: new_column_inputs(window, cx),
        };

        let modal_inputs = ModalInputs {
            share_code: cx
                .new(|cx| InputState::new(window, cx).placeholder("貼上 RC- 或 RMM1- 分享碼...")),
            text_search: cx.new(|cx| {
                let mut st = InputState::new(window, cx).placeholder("輸入關鍵字或正規表示式...");
                st.set_value("defName", window, cx);
                st
            }),
            workshop_query: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("輸入工坊 ID / Steam 網址 / GitHub / 藍奏雲網址...")
            }),
            remote_subpath: cx.new(|cx| {
                InputState::new(window, cx).placeholder("壓縮包內部路徑（可選，多模組倉庫時填寫）")
            }),
            ai_prompt: cx
                .new(|cx| InputState::new(window, cx).placeholder("輸入問題詢問 AI 診斷助手...")),
            meta_alias: cx.new(|cx| InputState::new(window, cx).placeholder("別名（留空清除）")),
            meta_notes: cx.new(|cx| InputState::new(window, cx).placeholder("備註（留空清除）")),
            translation_filter: cx
                .new(|cx| InputState::new(window, cx).placeholder("搜尋 key、原文或譯文...")),
            translation_edit: cx
                .new(|cx| InputState::new(window, cx).placeholder("譯文（留空儲存＝重設）")),
            external_urls: crate::state::external_data::ExternalDataKind::ALL
                .into_iter()
                .map(|kind| {
                    let url = kind.url(&state.settings);
                    cx.new(|cx| {
                        let mut st = InputState::new(window, cx)
                            .placeholder(format!("{} 下載網址（空白為預設）", kind.label()));
                        st.set_value(url, window, cx);
                        st
                    })
                })
                .collect(),
            profile_name: cx.new(|cx| {
                let mut st =
                    InputState::new(window, cx).placeholder("Profile 名稱（例如：預設環境）");
                if let Some(p) = &initial_profile {
                    st.set_value(p.name.clone(), window, cx);
                }
                st
            }),
            game_path: cx.new(|cx| {
                let mut st = InputState::new(window, cx).placeholder("RimWorld 遊戲安裝目錄");
                if let Some(p) = &initial_profile {
                    st.set_value(p.game_install_path.clone(), window, cx);
                }
                st
            }),
            user_data_path: cx.new(|cx| {
                let mut st =
                    InputState::new(window, cx).placeholder("RimWorld 使用者資料目錄（含 Config）");
                if let Some(p) = &initial_profile {
                    st.set_value(p.user_data_path.clone(), window, cx);
                }
                st
            }),
            game_version: cx.new(|cx| {
                let mut st = InputState::new(window, cx).placeholder("遊戲版本（如 1.5）");
                st.set_value(
                    initial_profile
                        .as_ref()
                        .and_then(|p| p.game_version.clone())
                        .unwrap_or_else(|| "1.5".into()),
                    window,
                    cx,
                );
                st
            }),
            legacy_dir: cx.new(|cx| {
                InputState::new(window, cx).placeholder("舊版 RimCrow 資料目錄或 rimcrow.db 路徑")
            }),
            ai_base_url: cx.new(|cx| {
                let mut st = InputState::new(window, cx).placeholder("AI Base URL");
                st.set_value(initial_base_url, window, cx);
                st
            }),
            ai_model: cx.new(|cx| {
                let mut st =
                    InputState::new(window, cx).placeholder("模型名稱（例如 gpt-4o-mini）");
                st.set_value(initial_model, window, cx);
                st
            }),
            ai_api_key: cx.new(|cx| {
                let mut st =
                    InputState::new(window, cx).placeholder("API Key（安全存於系統 Keyring）");
                if !initial_api_key.is_empty() {
                    st.set_value(initial_api_key, window, cx);
                }
                st
            }),
        };

        Self {
            state,
            sidebar_tab: SidebarTab::Temp,
            active_modal: ActiveModal::None,
            list_inputs,
            modal_inputs,
            thumbs: Default::default(),
        }
    }

    pub fn open_modal(&mut self, modal: ActiveModal, cx: &mut Context<Self>) {
        self.active_modal = if self.active_modal == modal {
            ActiveModal::None
        } else {
            modal
        };
        cx.notify();
    }

    /// 將目前作用中 Profile 內容同步至設定頁輸入框。
    pub fn sync_profile_inputs(&self, window: &mut Window, cx: &mut Context<Self>) {
        let profile = self.state.current_profile().cloned();
        let (name, install, user_data, ver) = if let Some(p) = profile {
            (
                p.name,
                p.game_install_path,
                p.user_data_path,
                p.game_version.unwrap_or_default(),
            )
        } else {
            (String::new(), String::new(), String::new(), String::new())
        };
        self.modal_inputs
            .profile_name
            .update(cx, |s, cx| s.set_value(name, window, cx));
        self.modal_inputs
            .game_path
            .update(cx, |s, cx| s.set_value(install, window, cx));
        self.modal_inputs
            .user_data_path
            .update(cx, |s, cx| s.set_value(user_data, window, cx));
        self.modal_inputs
            .game_version
            .update(cx, |s, cx| s.set_value(ver, window, cx));
    }
}
