//! 設定面板（Profile 管理、舊版資料匯入、AI 設定、語系、主題與 `settings.toml` 儲存）。

use crate::i18n::AVAILABLE_LOCALES;
use crate::state::RimCrowState;
use crate::views::RimCrowApp;
use gpui::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::Input;
use gpui_component::{ActiveTheme as _, Sizable as _, StyledExt as _, Theme, ThemeMode};

const AI_PROVIDERS: &[(&str, &str, &str)] = &[
    (
        "openai_compatible",
        "OpenAI 相容",
        "https://api.openai.com/v1",
    ),
    ("anthropic", "Anthropic", "https://api.anthropic.com"),
    (
        "gemini",
        "Gemini",
        "https://generativelanguage.googleapis.com",
    ),
    ("ollama", "Ollama", "http://127.0.0.1:11434"),
];

pub fn render_settings_view(app: &RimCrowApp, cx: &mut Context<RimCrowApp>) -> impl IntoElement {
    let border = cx.theme().border;
    let cfg_path = app
        .state
        .paths
        .as_ref()
        .map(|p| p.settings_toml_path().display().to_string())
        .unwrap_or_else(|| "未知".into());

    div()
        .id("settings-scroll")
        .flex()
        .flex_col()
        .flex_1()
        .overflow_y_scroll()
        .p_3()
        .gap_3()
        // 1. 遊戲環境 Profile 管理
        .child(
            div()
                .border_1()
                .border_color(border)
                .rounded_md()
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_base()
                        .font_semibold()
                        .child("遊戲環境 Profile 管理"),
                )
                .child(div().flex().flex_wrap().gap_1().children(
                    app.state.profiles.iter().enumerate().map(|(idx, p)| {
                        let is_cur = idx == app.state.active_profile_idx;
                        let mut btn = Button::new(("prof-switch", idx))
                            .small()
                            .label(p.name.clone());
                        if is_cur {
                            btn = btn.primary();
                        }
                        btn.on_click(cx.listener(move |this, _, window, cx| {
                            this.state.select_profile(idx);
                            this.sync_profile_inputs(window, cx);
                            cx.notify();
                        }))
                    }),
                ))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .child(Input::new(&app.modal_inputs.profile_name).small()),
                        )
                        .child(
                            div()
                                .w_32()
                                .child(Input::new(&app.modal_inputs.game_version).small()),
                        ),
                )
                .child(Input::new(&app.modal_inputs.game_path).small())
                .child(Input::new(&app.modal_inputs.user_data_path).small())
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            Button::new("detect-default-paths")
                                .small()
                                .label("自動偵測預設路徑")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let (install, user_data) =
                                        RimCrowState::detect_default_rimworld_paths();
                                    this.modal_inputs
                                        .game_path
                                        .update(cx, |s, cx| s.set_value(install, window, cx));
                                    this.modal_inputs
                                        .user_data_path
                                        .update(cx, |s, cx| s.set_value(user_data, window, cx));
                                    if this
                                        .modal_inputs
                                        .profile_name
                                        .read(cx)
                                        .value()
                                        .trim()
                                        .is_empty()
                                    {
                                        this.modal_inputs.profile_name.update(cx, |s, cx| {
                                            s.set_value("預設環境", window, cx)
                                        });
                                    }
                                    this.state.status_message = "已填入作業系統預設路徑".into();
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("save-profile")
                                .small()
                                .primary()
                                .label("新增 / 更新 Profile")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let name =
                                        this.modal_inputs.profile_name.read(cx).value().to_string();
                                    let install =
                                        this.modal_inputs.game_path.read(cx).value().to_string();
                                    let user_data = this
                                        .modal_inputs
                                        .user_data_path
                                        .read(cx)
                                        .value()
                                        .to_string();
                                    let ver =
                                        this.modal_inputs.game_version.read(cx).value().to_string();
                                    this.state.create_or_update_profile(
                                        &name, &install, &user_data, &ver,
                                    );
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("delete-profile")
                                .small()
                                .label("刪除目前 Profile")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.state.delete_current_profile();
                                    this.sync_profile_inputs(window, cx);
                                    cx.notify();
                                })),
                        ),
                ),
        )
        // 2. 舊版 RimCrow 單向唯讀匯入
        .child(
            div()
                .border_1()
                .border_color(border)
                .rounded_md()
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_base()
                        .font_semibold()
                        .child("舊版 RimCrow 單向唯讀匯入（ADR-004）"),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .child(Input::new(&app.modal_inputs.legacy_dir).small()),
                        )
                        .child(
                            Button::new("import-legacy-btn")
                                .small()
                                .primary()
                                .label("一鍵唯讀匯入")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let path =
                                        this.modal_inputs.legacy_dir.read(cx).value().to_string();
                                    this.state.import_legacy_data(&path);
                                    this.sync_profile_inputs(window, cx);
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .child(if app.state.legacy_import_summary.is_empty() {
                            "尚未執行舊版資料匯入（匯入過程全程唯讀，不會修改原版檔案）。"
                                .to_string()
                        } else {
                            app.state.legacy_import_summary.clone()
                        }),
                ),
        )
        // 3. AI 服務設定
        .child(
            div()
                .border_1()
                .border_color(border)
                .rounded_md()
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().text_base().font_semibold().child("AI 診斷服務設定"))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .children(AI_PROVIDERS.iter().enumerate().map(
                            |(idx, &(id, label, def_url))| {
                                let is_cur = app.state.settings.ai.provider == id;
                                let mut btn = Button::new(("ai-prov", idx)).small().label(label);
                                if is_cur {
                                    btn = btn.primary();
                                }
                                btn.on_click(cx.listener(move |this, _, window, cx| {
                                    this.state.settings.ai.provider = id.to_string();
                                    this.state.settings.ai.base_url = def_url.to_string();
                                    this.modal_inputs
                                        .ai_base_url
                                        .update(cx, |s, cx| s.set_value(def_url, window, cx));
                                    cx.notify();
                                }))
                            },
                        )),
                )
                .child(Input::new(&app.modal_inputs.ai_base_url).small())
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .child(Input::new(&app.modal_inputs.ai_model).small()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .child(Input::new(&app.modal_inputs.ai_api_key).small()),
                        ),
                )
                .child(
                    Button::new("apply-ai-settings")
                        .small()
                        .label("套用 AI 設定並存入系統 Keyring")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.settings.ai.base_url = this
                                .modal_inputs
                                .ai_base_url
                                .read(cx)
                                .value()
                                .trim()
                                .to_string();
                            this.state.settings.ai.model = this
                                .modal_inputs
                                .ai_model
                                .read(cx)
                                .value()
                                .trim()
                                .to_string();
                            let key = this.modal_inputs.ai_api_key.read(cx).value().to_string();
                            if !key.trim().is_empty() {
                                this.state.save_ai_api_key(&key);
                            }
                            this.state.save_settings();
                            cx.notify();
                        })),
                ),
        )
        // 4. 介面語系與外觀主題
        .child(
            div()
                .text_base()
                .font_semibold()
                .child("介面語系（6 國語系）"),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .children(
                    AVAILABLE_LOCALES
                        .iter()
                        .enumerate()
                        .map(|(idx, &(code, label))| {
                            let is_cur = app.state.locales.current_lang == code;
                            let mut btn = Button::new(("lang", idx)).small().label(label);
                            if is_cur {
                                btn = btn.primary();
                            }
                            btn.on_click(cx.listener(move |this, _, _, cx| {
                                this.state.locales.current_lang = code.to_string();
                                this.state.settings.general.language = code.to_string();
                                cx.notify();
                            }))
                        }),
                )
                .child(
                    Button::new("open-translation-manager")
                        .small()
                        .label("介面翻譯管理...")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.active_modal = crate::views::ActiveModal::Translation;
                            cx.notify();
                        })),
                ),
        )
        .child(div().text_base().font_semibold().child("外觀主題"))
        .child(
            div()
                .flex()
                .gap_2()
                .child(
                    Button::new("theme-toggle")
                        .small()
                        .label(if app.state.dark_mode {
                            "切換為淺色主題"
                        } else {
                            "切換為深色主題"
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.dark_mode = !this.state.dark_mode;
                            this.state.settings.theme.mode = if this.state.dark_mode {
                                "dark".into()
                            } else {
                                "light".into()
                            };
                            let mode = if this.state.dark_mode {
                                ThemeMode::Dark
                            } else {
                                ThemeMode::Light
                            };
                            Theme::change(mode, None, cx);
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("save-settings")
                        .small()
                        .primary()
                        .label("儲存 settings.toml")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.save_settings();
                            cx.notify();
                        })),
                ),
        )
        .child(
            div()
                .border_1()
                .border_color(border)
                .rounded_md()
                .p_3()
                .text_xs()
                .child(format!(
                    "設定檔路徑: {cfg_path}\nProfiles 數量: {}\n網路代理模式: {}",
                    app.state.profiles.len(),
                    app.state.settings.network.proxy_mode
                )),
        )
}
