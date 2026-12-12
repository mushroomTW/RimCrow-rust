//! 介面翻譯管理（對應原版 TranslationManagerModal / TranslationModeOverlay）：
//! 翻譯模式記錄畫面上出現的文字 key，可逐條修改或重設、AI 補齊未翻譯、匯出匯入工作檔。

use crate::state::shared_runtime;
use crate::views::RimCrowApp;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::Input;
use gpui_component::{ActiveTheme as _, Sizable as _, StyledExt as _};
use rimcrow_ai::tasks::translate_segments;
use rimcrow_core::i18n::get_language_label;
use rimcrow_services::network::build_http_client;

/// 清單最多顯示的列數，避免一次建立上千個元素。
const MAX_ROWS: usize = 200;

/// 翻譯管理面板的檢視狀態。
#[derive(Debug, Clone, Default)]
pub struct TranslationUiState {
    pub only_seen: bool,
    pub only_missing: bool,
    pub selected: Option<String>,
    pub busy: bool,
}

fn select_row(
    this: &mut RimCrowApp,
    key: String,
    window: &mut Window,
    cx: &mut Context<RimCrowApp>,
) {
    let text = this
        .state
        .locales
        .rows()
        .into_iter()
        .find(|r| r.key == key)
        .map(|r| {
            if r.current.is_empty() {
                r.source
            } else {
                r.current
            }
        })
        .unwrap_or_default();
    this.modal_inputs
        .translation_edit
        .update(cx, |st, cx| st.set_value(text, window, cx));
    this.state.translation_ui.selected = Some(key);
    cx.notify();
}

/// 以 AI 補齊目前語言所有未翻譯的 key（原版翻譯管理的一鍵翻譯）。
fn start_ai_fill(this: &mut RimCrowApp, cx: &mut Context<RimCrowApp>) {
    if this.state.translation_ui.busy {
        return;
    }
    let segments: Vec<(String, String)> = this
        .state
        .locales
        .rows()
        .into_iter()
        .filter(|r| r.status == "untranslated" && !r.source.trim().is_empty())
        .map(|r| (r.key, r.source))
        .collect();
    if segments.is_empty() {
        this.state.status_message = "目前語言沒有未翻譯的文字".into();
        cx.notify();
        return;
    }
    let (cfg, proxy) = match this.state.ai_call_setup() {
        Ok(v) => v,
        Err(e) => {
            this.state.status_message = e;
            cx.notify();
            return;
        }
    };
    let code = this.state.locales.current_lang.clone();
    let lang = get_language_label(&code, &code);
    let total = segments.len();
    this.state.translation_ui.busy = true;
    this.state.status_message = format!("AI 翻譯介面文字中（{total} 條）...");
    cx.notify();
    cx.spawn(async move |weak_this, cx| {
        let res = shared_runtime()
            .spawn(async move {
                let client = build_http_client(&proxy, 180).map_err(|e| e.to_string())?;
                translate_segments(
                    &client,
                    &cfg,
                    &lang,
                    "ui_text",
                    "RimCrow 模組管理器的介面文字，保留 {變數} 佔位符原樣不變",
                    &segments,
                )
                .await
                .map_err(|e| e.to_string())
            })
            .await;
        let _ = weak_this.update(cx, |app, cx| {
            app.state.translation_ui.busy = false;
            app.state.status_message = match res {
                Ok(Ok(parts)) => match app.state.locales.save_user_messages(&parts) {
                    Ok(n) => format!("已用 AI 翻譯並儲存 {n} 條介面文字"),
                    Err(e) => format!("儲存譯文失敗：{e}"),
                },
                Ok(Err(e)) => format!("AI 翻譯失敗：{e}"),
                Err(e) => format!("AI 背景任務失敗：{e}"),
            };
            cx.notify();
        });
    })
    .detach();
}

fn start_export(this: &mut RimCrowApp, cx: &mut Context<RimCrowApp>) {
    let Some(default) = this.state.locales.default_workfile_path() else {
        this.state.status_message = "找不到語言包目錄".into();
        cx.notify();
        return;
    };
    let dir = default
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_default();
    let _ = std::fs::create_dir_all(&dir);
    let name = default
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let rx = cx.prompt_for_new_path(&dir, Some(&name));
    cx.spawn(async move |weak_this, cx| {
        let Ok(Ok(Some(mut path))) = rx.await else {
            return;
        };
        if path.extension().is_none() {
            path.set_extension("json");
        }
        let _ = weak_this.update(cx, |app, cx| {
            app.state.status_message = match app.state.locales.export_workfile(&path) {
                Ok(()) => format!("翻譯工作檔已匯出：{}", path.display()),
                Err(e) => format!("匯出翻譯工作檔失敗：{e}"),
            };
            cx.notify();
        });
    })
    .detach();
}

fn start_import(cx: &mut Context<RimCrowApp>) {
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("選擇翻譯工作檔".into()),
    });
    cx.spawn(async move |weak_this, cx| {
        let Ok(Ok(Some(paths))) = rx.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let _ = weak_this.update(cx, |app, cx| {
            app.state.status_message = match app.state.locales.import_workfile(&path) {
                Ok(n) => format!("已匯入 {n} 條介面翻譯"),
                Err(e) => format!("匯入翻譯工作檔失敗：{e}"),
            };
            cx.notify();
        });
    })
    .detach();
}

pub fn render_translation_view(app: &RimCrowApp, cx: &mut Context<RimCrowApp>) -> impl IntoElement {
    let theme = cx.theme();
    let (border, muted_fg, accent) = (theme.border, theme.muted_foreground, theme.primary);
    let ui = &app.state.translation_ui;
    let recording = app.state.locales.is_recording();
    let seen = app.state.locales.seen_keys();
    let filter = app
        .modal_inputs
        .translation_filter
        .read(cx)
        .value()
        .to_lowercase();
    let all = app.state.locales.rows();
    let missing_count = all.iter().filter(|r| r.status == "untranslated").count();
    let user_count = all.iter().filter(|r| r.status == "user").count();
    let rows: Vec<_> = all
        .into_iter()
        .filter(|r| !ui.only_seen || seen.contains(&r.key))
        .filter(|r| !ui.only_missing || r.status == "untranslated")
        .filter(|r| {
            filter.is_empty()
                || r.key.to_lowercase().contains(&filter)
                || r.source.to_lowercase().contains(&filter)
                || r.current.to_lowercase().contains(&filter)
        })
        .collect();
    let shown = rows.len().min(MAX_ROWS);
    let selected = ui.selected.clone();
    let toggle = |on: bool| if on { "開" } else { "關" };

    div()
        .flex()
        .flex_col()
        .flex_1()
        .p_3()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    Button::new("tr-mode")
                        .small()
                        .primary()
                        .label(format!("翻譯模式: {}", toggle(recording)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let on = !this.state.locales.is_recording();
                            this.state.locales.set_recording(on);
                            if on {
                                this.state.translation_ui.only_seen = true;
                                this.state.status_message =
                                    "翻譯模式已開啟：瀏覽要翻譯的畫面後回到此面板，即可只看出現過的文字".into();
                            }
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("tr-only-seen")
                        .small()
                        .label(format!("只看翻譯模式記錄的文字（{}）: {}", seen.len(), toggle(ui.only_seen)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.translation_ui.only_seen = !this.state.translation_ui.only_seen;
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("tr-only-missing")
                        .small()
                        .label(format!("只看未翻譯（{missing_count}）: {}", toggle(ui.only_missing)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.translation_ui.only_missing =
                                !this.state.translation_ui.only_missing;
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("tr-ai-fill")
                        .small()
                        .label(if ui.busy { "AI 翻譯中..." } else { "AI 補齊未翻譯" })
                        .on_click(cx.listener(|this, _, _, cx| start_ai_fill(this, cx))),
                )
                .child(
                    Button::new("tr-export")
                        .small()
                        .label("匯出工作檔...")
                        .on_click(cx.listener(|this, _, _, cx| start_export(this, cx))),
                )
                .child(
                    Button::new("tr-import")
                        .small()
                        .label("匯入工作檔...")
                        .on_click(cx.listener(|_, _, _, cx| start_import(cx))),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().child(Input::new(&app.modal_inputs.translation_filter).small()))
                .child(div().text_xs().text_color(muted_fg).child(format!(
                    "語言 {}，顯示 {shown}/{} 條，已自訂 {user_count} 條",
                    app.state.locales.current_lang,
                    rows.len()
                ))),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().text_xs().child(
                    selected.clone().unwrap_or_else(|| "（點選下方一列以編輯）".into()),
                ))
                .child(div().flex_1().child(Input::new(&app.modal_inputs.translation_edit).small()))
                .child(
                    Button::new("tr-save")
                        .small()
                        .primary()
                        .label("儲存")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let Some(key) = this.state.translation_ui.selected.clone() else {
                                return;
                            };
                            let text = this.modal_inputs.translation_edit.read(cx).value().to_string();
                            // 與原版相同：空白內容視為重設回內建文字。
                            let res = if text.trim().is_empty() {
                                this.state.locales.delete_user_message(&key).map(|_| "已重設")
                            } else {
                                this.state
                                    .locales
                                    .save_user_messages(&[(key.clone(), text)])
                                    .map(|_| "已儲存翻譯")
                            };
                            this.state.status_message = match res {
                                Ok(msg) => format!("{msg}：{key}"),
                                Err(e) => format!("儲存翻譯失敗：{e}"),
                            };
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("tr-reset")
                        .small()
                        .label("重設")
                        .on_click(cx.listener(|this, _, window, cx| {
                            let Some(key) = this.state.translation_ui.selected.clone() else {
                                return;
                            };
                            this.state.status_message = match this.state.locales.delete_user_message(&key) {
                                Ok(true) => format!("已重設翻譯：{key}"),
                                Ok(false) => "此文字沒有自訂翻譯".into(),
                                Err(e) => format!("重設翻譯失敗：{e}"),
                            };
                            select_row(this, key, window, cx);
                        })),
                ),
        )
        .child(
            div()
                .id("tr-rows")
                .flex_1()
                .overflow_y_scroll()
                .border_1()
                .border_color(border)
                .rounded_md()
                .children(rows.into_iter().take(MAX_ROWS).enumerate().map(|(idx, row)| {
                    let is_sel = selected.as_deref() == Some(row.key.as_str());
                    let status = match row.status {
                        "user" => "自訂",
                        "builtin" => "內建",
                        _ => "未翻譯",
                    };
                    let key = row.key.clone();
                    div()
                        .id(("tr-row", idx))
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .border_b_1()
                        .border_color(border)
                        .text_xs()
                        .when(is_sel, |d| d.border_l_2().border_color(accent))
                        .child(div().font_semibold().child(format!("[{status}] {}", row.key)))
                        .child(div().text_color(muted_fg).child(format!("原文：{}", row.source)))
                        .children((!row.current.is_empty()).then(|| div().child(format!("目前：{}", row.current))))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            select_row(this, key.clone(), window, cx);
                        }))
                })),
        )
}
