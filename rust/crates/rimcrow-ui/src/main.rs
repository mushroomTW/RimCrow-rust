//! RimCrow GPUI 跨平台原生桌面應用程式入口（1:1 還原原版 RimHeader + 四欄主工作區 + Modal + StatusBar）。

// 發行版不開主控台視窗（Windows GUI 子系統）；除錯版保留主控台以便查看日誌。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod i18n;
mod icons;
mod state;
mod theme;
mod views;

use gpui::{
    App, AppContext as _, Context, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Window,
    WindowOptions, div, img, px, rgb, size,
};
use gpui_component::{Root, StyledExt as _, Theme, ThemeMode, TitleBar};
use icons::RimIcon;
use rimcrow_core::path_utils::{TargetOs, resolve_rimworld_layout};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};

/// 左上角 Logo：與 exe 圖示相同的 Rust 色系 SVG（icon-gen 產生），以原色繪製。
fn rust_logo() -> Arc<gpui::Image> {
    static LOGO: LazyLock<Arc<gpui::Image>> = LazyLock::new(|| {
        Arc::new(gpui::Image::from_bytes(
            gpui::ImageFormat::Svg,
            include_bytes!("../assets/rimcrow.svg").to_vec(),
        ))
    });
    LOGO.clone()
}
use theme::RimPalette;
use views::{
    ActiveModal, RimCrowApp, logs_ai_view::render_logs_ai_view,
    rules_backups_view::render_rules_backups_view, settings_view::render_settings_view,
    tools_view::render_tools_view, workshop_view::render_workshop_view,
    workspace_columns::render_four_columns,
};

fn render_folders_modal(
    app: &RimCrowApp,
    p: &RimPalette,
    cx: &mut Context<RimCrowApp>,
) -> impl IntoElement {
    let mut entries: Vec<(&'static str, String)> = Vec::new();
    if let Some(prof) = app.state.current_profile() {
        let layout = resolve_rimworld_layout(&prof.game_install_path, TargetOs::current());
        let user_data = PathBuf::from(&prof.user_data_path);
        entries.push(("使用者資料目錄", prof.user_data_path.clone()));
        entries.push((
            "遊戲設定目錄 (Config)",
            user_data.join("Config").display().to_string(),
        ));
        entries.push((
            "遊戲存檔目錄 (Saves)",
            user_data.join("Saves").display().to_string(),
        ));
        entries.push(("遊戲安裝目錄", prof.game_install_path.clone()));
        entries.push(("遊戲 DLC 目錄", layout.official_data_root));
        entries.push(("本機 Mod 目錄", layout.local_mods_root));
    }
    if !app
        .state
        .settings
        .general
        .library_mods_dir
        .trim()
        .is_empty()
    {
        entries.push((
            "管理器 Mod 庫",
            app.state.settings.general.library_mods_dir.clone(),
        ));
    }
    if let Some(paths) = &app.state.paths {
        entries.push(("RimCrow 資料目錄", paths.data_dir.display().to_string()));
    }

    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_2()
        .child(
            div()
                .text_xs()
                .text_color(p.text_dim)
                .child("點擊任一目錄以系統檔案總管開啟："),
        )
        .children(entries.into_iter().enumerate().map(|(idx, (label, path))| {
            let target = path.clone();
            div()
                .id(("folder-open", idx))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_between()
                .px_3()
                .py_2()
                .rounded_lg()
                .bg(p.bg_inset)
                .border_1()
                .border_color(p.border_muted)
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(p.text_main)
                        .child(label),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(p.text_dim)
                        .truncate()
                        .child(path),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.open_target_externally(&target);
                    cx.notify();
                }))
        }))
}

impl RimCrowApp {
    fn render_header(&self, p: &RimPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let profile = self.state.current_profile();
        let profile_name = profile.map(|prof| prof.name.as_str()).unwrap_or("Default");
        let game_ver = profile
            .and_then(|prof| prof.game_version.as_deref())
            .filter(|v| !v.is_empty())
            .unwrap_or("未設定");

        let icon_tools: &[(RimIcon, ActiveModal)] = &[
            (RimIcon::Images, ActiveModal::TextureOpt),
            (RimIcon::FileSearch, ActiveModal::FileSearch),
            (RimIcon::Sliders, ActiveModal::Settings),
            (RimIcon::Brush, ActiveModal::ResidueCleanup),
            (RimIcon::LogClock, ActiveModal::LogAi),
            (RimIcon::Bot, ActiveModal::LogAi),
            (RimIcon::Clipboard, ActiveModal::LoadOrderShare),
            (RimIcon::Folder, ActiveModal::Folders),
            (RimIcon::Wrench, ActiveModal::Rules),
            (RimIcon::Settings, ActiveModal::Settings),
        ];

        div()
            .h(px(54.))
            .flex_shrink_0()
            .overflow_hidden()
            .mx_1()
            .mt_1()
            .px_3()
            .rounded_2xl()
            .bg(p.bg_header)
            .border_1()
            .border_color(p.border_muted)
            .flex()
            .items_center()
            .justify_between()
            // 左側：立方體 Logo + RIM CROW + 版本膠囊 + 雙行 ProfileSwitcher
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(img(rust_logo()).size(px(26.)))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_lg()
                                    .font_bold()
                                    .child(div().text_color(rgb(0xE86A2C)).child("RIM"))
                                    .child(div().text_color(p.text_main).child("CROW")),
                            ),
                    )
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .bg(p.bg_inset)
                            .border_1()
                            .border_color(p.border_muted)
                            .text_xs()
                            .text_color(p.text_dim)
                            .child("v 0.24.19"),
                    )
                    .child(
                        div()
                            .id("header-profile-pill")
                            .cursor_pointer()
                            .flex_shrink_0()
                            .px(px(10.))
                            .py_1()
                            .rounded_xl()
                            .bg(p.bg_inset)
                            .border_1()
                            .border_color(p.border_subtle)
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_bold()
                                            .text_color(p.text_soft)
                                            .child(profile_name.to_string()),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                div().text_xs().text_color(p.text_subtle).child(
                                                    self.state
                                                        .locales
                                                        .t("ui.header.current_profile", "目前環境"),
                                                ),
                                            )
                                            .child(
                                                div()
                                                    .px_1()
                                                    .rounded_full()
                                                    .bg(p.accent_success_soft)
                                                    .text_xs()
                                                    .text_color(p.accent_tip)
                                                    .child(game_ver.to_string()),
                                            ),
                                    ),
                            )
                            .child(RimIcon::ChevronDown.into_icon(px(14.), p.text_dim))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_modal(ActiveModal::Settings, cx);
                            })),
                    ),
            )
            // 右側：紫色「庫存樞紐」+ 10 顆無框圓形 SVG 圖示按鈕
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .gap(px(6.))
                    .child(
                        div()
                            .id("header-workspace-hub")
                            .cursor_pointer()
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .px(px(12.))
                            .py(px(6.))
                            .rounded_xl()
                            .bg(p.accent_special_soft)
                            .border_1()
                            .border_color(p.accent_special_border)
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_xs()
                            .font_bold()
                            .text_color(p.accent_special)
                            .child(RimIcon::Layers.into_icon(px(15.), p.accent_special))
                            .child(self.state.locales.t("ui.header.workspace_hub", "庫存樞紐"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_modal(ActiveModal::WorkspaceHub, cx);
                            })),
                    )
                    .children(icon_tools.iter().enumerate().map(|(idx, &(icon, modal))| {
                        let is_open = self.active_modal == modal
                            && !(idx == 2 && modal == ActiveModal::Settings)
                            && !(idx == 4 && modal == ActiveModal::LogAi);
                        let icon_col = if is_open {
                            p.accent_primary
                        } else {
                            p.text_dim
                        };
                        let hover_bg = p.bg_elevated;
                        div()
                            .id(("hdr-icon", idx))
                            .cursor_pointer()
                            .flex_shrink_0()
                            .size(px(32.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(move |s| s.bg(hover_bg))
                            .child(icon.into_icon(px(19.), icon_col))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_modal(modal, cx);
                            }))
                    })),
            )
    }

    fn render_status_bar(&self, p: &RimPalette) -> impl IntoElement {
        let error_count = self
            .state
            .issues
            .iter()
            .filter(|i| matches!(i.severity, rimcrow_engine::scanner::IssueSeverity::Error))
            .count();
        let warn_count = self.state.issues.len().saturating_sub(error_count);
        let game_ver = self
            .state
            .current_profile()
            .and_then(|prof| prof.game_version.as_deref())
            .filter(|v| !v.is_empty())
            .unwrap_or("版本未知");

        div()
            .h(px(24.))
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .text_xs()
            .text_color(p.text_dim)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .size(px(6.))
                                    .rounded_full()
                                    .bg(if self.state.is_dirty {
                                        p.accent_warn
                                    } else {
                                        p.accent_success
                                    }),
                            )
                            .child(if self.state.is_dirty {
                                self.state
                                    .locales
                                    .t("ui.status_bar.unsaved_changes", "未儲存更改")
                            } else {
                                self.state.locales.t("common.status.ready", "就緒")
                            }),
                    )
                    .child(format!(
                        "{}: {}",
                        self.state.locales.t("ui.status_bar.total_mods", "模組總數"),
                        self.state.assets_by_id.len()
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(format!(
                                "{}:",
                                self.state.locales.t("ui.status_bar.active_mods", "已啟用")
                            ))
                            .child(
                                div()
                                    .font_bold()
                                    .text_color(p.accent_success)
                                    .child(format!("{}", self.state.active_ids.len())),
                            ),
                    )
                    .child(format!(
                        "{}: {}",
                        self.state.locales.t("ui.status_bar.history", "歷史狀態"),
                        self.state.locales.t("common.none", "無")
                    ))
                    .child(format!(
                        "{}: {error_count} | {}: {warn_count}",
                        self.state.locales.t("common.severity.error", "錯誤"),
                        self.state.locales.t("common.severity.warning", "警告")
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(self.state.status_message.clone())
                    .child("|")
                    .child(format!("RimWorld {game_ver}")),
            )
    }

    fn render_modal_overlay(&self, p: &RimPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let modal_body = match self.active_modal {
            ActiveModal::None => div().into_any_element(),
            ActiveModal::WorkspaceHub => render_workshop_view(self, cx).into_any_element(),
            ActiveModal::TextureOpt | ActiveModal::FileSearch | ActiveModal::ResidueCleanup => {
                render_tools_view(self, cx).into_any_element()
            }
            ActiveModal::LogAi => render_logs_ai_view(self, cx).into_any_element(),
            ActiveModal::LoadOrderShare | ActiveModal::Rules => {
                render_rules_backups_view(self, cx).into_any_element()
            }
            ActiveModal::Folders => render_folders_modal(self, p, cx).into_any_element(),
            ActiveModal::Settings => render_settings_view(self, cx).into_any_element(),
            ActiveModal::Translation => {
                crate::views::translation_view::render_translation_view(self, cx).into_any_element()
            }
        };

        div()
            .id("modal-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .bg(p.overlay_scrim)
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                div()
                    .w(px(1040.))
                    .max_w_full()
                    .h(px(640.))
                    .max_h_full()
                    .bg(p.bg_surface)
                    .border_1()
                    .border_color(p.border_subtle)
                    .rounded_2xl()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(
                        div()
                            .h(px(44.))
                            .px_4()
                            .bg(p.bg_elevated)
                            .border_b_1()
                            .border_color(p.border_muted)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_sm().font_bold().text_color(p.text_main).child({
                                let (k, def) = self.active_modal.locale_key();
                                self.state.locales.t(k, def)
                            }))
                            .child(
                                div()
                                    .id("modal-close-btn")
                                    .cursor_pointer()
                                    .px(px(10.))
                                    .py_1()
                                    .rounded_lg()
                                    .bg(p.bg_inset)
                                    .border_1()
                                    .border_color(p.border_subtle)
                                    .text_xs()
                                    .font_bold()
                                    .text_color(p.text_dim)
                                    .child(format!(
                                        "✕ {}",
                                        self.state.locales.t("common.action.close", "關閉")
                                    ))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.active_modal = ActiveModal::None;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .child(modal_body),
                    ),
            )
    }
}

impl Render for RimCrowApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = RimPalette::for_mode(self.state.dark_mode);
        let mut root = div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(p.bg_deep)
            .text_color(p.text_main)
            // 與背景融合的跨平台無邊框標題列
            .child(
                TitleBar::new().bg(p.bg_deep).child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .text_color(p.text_dim)
                        .child("RimCrow"),
                ),
            )
            // 原版懸浮圓角 RimHeader
            .child(self.render_header(&p, cx))
            // 原版四欄常駐工作區
            .child(render_four_columns(self, &p, cx))
            // 原版底部 StatusBar
            .child(self.render_status_bar(&p));

        if self.active_modal != ActiveModal::None {
            root = root.child(self.render_modal_overlay(&p, cx));
        }
        root
    }
}

/// 輸出錯誤訊息；發行版沒有主控台，另外附加到資料目錄的 `rimcrow-ui.log`。
fn report_error(message: &str) {
    use std::io::Write as _;
    eprintln!("{message}");
    let Ok(paths) = rimcrow_storage::AppPaths::resolve(None) else {
        return;
    };
    let _ = std::fs::create_dir_all(&paths.data_dir);
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(paths.data_dir.join("rimcrow-ui.log"))
    {
        let _ = writeln!(file, "{message}");
    }
}

fn main() {
    // 支援 --system-hosts-helper <payload_path> <token> 提權寫入系統 hosts 後立即退出
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--system-hosts-helper") {
        let Some(payload) = args.get(2) else {
            report_error("缺少 hosts payload 路徑參數");
            std::process::exit(2);
        };
        let Some(token) = args.get(3) else {
            report_error("缺少 hosts HMAC token 參數");
            std::process::exit(2);
        };
        if let Err(err) =
            rimcrow_platform::run_system_hosts_helper(std::path::Path::new(payload), token)
        {
            report_error(&format!("Hosts Helper 執行失敗: {err}"));
            std::process::exit(1);
        }
        return;
    }

    gpui_platform::application()
        .with_assets(gpui_kit_assets::Assets)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            let initial_state = state::RimCrowState::bootstrap();
            let initial_mode = if initial_state.dark_mode {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            };
            Theme::change(initial_mode, None, cx);

            let options = WindowOptions {
                window_bounds: Some(gpui::WindowBounds::Windowed(gpui::Bounds::centered(
                    None,
                    size(px(1360.), px(820.)),
                    cx,
                ))),
                window_min_size: Some(size(px(1080.), px(680.))),
                ..TitleBar::window_options()
            };

            cx.spawn(async move |cx| {
                if let Err(err) = cx
                    .open_window(options, |window, cx| {
                        let view = cx.new(|cx| RimCrowApp::new(initial_state, window, cx));
                        cx.new(|cx| Root::new(view, window, cx))
                    })
                    .await
                {
                    report_error(&format!("開啟 RimCrow 主視窗失敗: {err:?}"));
                }
            })
            .detach();
        });
}
