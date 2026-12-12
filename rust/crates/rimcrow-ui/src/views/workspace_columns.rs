//! 原版 RimCrow 四欄常駐工作區：詳情 | 停用 | 啟用 | 輔助分頁與底部經典操作按鈕組。

use crate::icons::RimIcon;
use crate::state::ListSortMode;
use crate::theme::RimPalette;
use crate::views::ai_jobs::start_translate_description;
use crate::views::{ColumnInputs, RimCrowApp, SidebarTab};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, ClickEvent, Context, Hsla, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, StyledImage as _, div, img,
    linear_color_stop, linear_gradient, px, rgba, uniform_list,
};
use gpui_component::Sizable as _;
use gpui_component::StyledExt as _;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::Input;
use rimcrow_core::package_tokens::normalize_package_id;
use rimcrow_engine::scanner::IssueSeverity;
use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

/// 主清單欄類型（停用或啟用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModListKind {
    Inactive,
    Active,
}

/// 雙排工具列外觀與輸入框參數集合。
struct ListToolbarSpec<'a> {
    id_prefix: &'static str,
    inputs: &'a ColumnInputs,
    accent: Hsla,
    accent_soft: Hsla,
    accent_border: Hsla,
    sort_mode: ListSortMode,
    locate_label: String,
    sort_label: String,
}

fn mod_matches_filter(app: &RimCrowApp, pid: &str, filter_lower: &str) -> bool {
    if filter_lower.is_empty() {
        return true;
    }
    let norm = normalize_package_id(pid);
    if norm.contains(filter_lower) {
        return true;
    }
    if let Some(meta) = app.state.user_meta.get(&norm)
        && [&meta.alias_name, &meta.notes]
            .into_iter()
            .flatten()
            .any(|t| t.to_lowercase().contains(filter_lower))
    {
        return true;
    }
    // 對齊原版 search_values：聯機相容狀態文字與「可修正」可直接搜尋。
    if let Some(st) = app.state.mp_status(&norm) {
        let label = rimcrow_services::multiplayer_compat::status_label(st.effective_status);
        if label.contains(filter_lower) || (st.has_patch && "可修正".contains(filter_lower)) {
            return true;
        }
    }
    if let Some(asset) = app.state.assets_by_id.get(&norm) {
        if asset.name.to_ascii_lowercase().contains(filter_lower) {
            return true;
        }
        if asset
            .authors
            .iter()
            .any(|a| a.to_ascii_lowercase().contains(filter_lower))
        {
            return true;
        }
    }
    false
}

fn mod_sort_key(app: &RimCrowApp, pid: &str, mode: ListSortMode) -> String {
    let norm = normalize_package_id(pid);
    match mode {
        ListSortMode::Name => app
            .state
            .display_name(&norm)
            .map(|n| n.to_lowercase())
            .unwrap_or(norm),
        ListSortMode::MpCompat => app
            .state
            .mp_status(&norm)
            .map_or(0, |s| s.effective_status)
            .to_string(),
        ListSortMode::Author => app
            .state
            .assets_by_id
            .get(&norm)
            .and_then(|m| m.authors.first())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default(),
        ListSortMode::Default => norm,
    }
}

fn sort_display_list(
    app: &RimCrowApp,
    list: &mut [(usize, String)],
    mode: ListSortMode,
    asc: bool,
) {
    if mode == ListSortMode::Default {
        if !asc {
            list.reverse();
        }
        return;
    }
    list.sort_by(|a, b| {
        let ka = mod_sort_key(app, &a.1, mode);
        let kb = mod_sort_key(app, &b.1, mode);
        if asc { ka.cmp(&kb) } else { kb.cmp(&ka) }
    });
}

/// 渲染原版四欄主工作區。
pub fn render_four_columns(
    app: &RimCrowApp,
    p: &RimPalette,
    cx: &mut Context<RimCrowApp>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_1()
        .min_h_0()
        .gap_2()
        .px_2()
        .py_1()
        .overflow_hidden()
        .child(render_details_column(app, p, cx))
        .child(render_mod_list_column(app, p, ModListKind::Inactive, cx))
        .child(render_mod_list_column(app, p, ModListKind::Active, cx))
        .child(render_sidebar_column(app, p, cx))
}

/// 第一欄：Mod 詳情卡片（空狀態對齊 `LampEffect` + 青光燈帶 + 六角紋章；選中時顯示大圖與標籤）。
fn render_details_column(
    app: &RimCrowApp,
    p: &RimPalette,
    cx: &mut Context<RimCrowApp>,
) -> impl IntoElement {
    let locales = &app.state.locales;
    let selected_asset = app
        .state
        .selected_mod_id
        .as_deref()
        .and_then(|id| app.state.assets_by_id.get(id))
        .cloned();
    let game_ver = app
        .state
        .current_profile()
        .and_then(|prof| prof.game_version.clone())
        .unwrap_or_else(|| "1.5".into());

    let mut card = div()
        .flex()
        .flex_col()
        .w(px(330.))
        .min_w(px(270.))
        .h_full()
        .bg(p.bg_panel)
        .border_1()
        .border_color(p.border_muted)
        .rounded_2xl()
        .p_2()
        .gap_2()
        .overflow_hidden();

    if let Some(asset) = selected_asset {
        let mod_path = asset.path.clone();
        let norm_pid = normalize_package_id(&asset.package_id);
        let in_temp = app
            .state
            .temp_ids
            .iter()
            .any(|id| normalize_package_id(id) == norm_pid);
        let issues: Vec<_> = app
            .state
            .issues
            .iter()
            .filter(|i| normalize_package_id(&i.package_id) == norm_pid)
            .cloned()
            .collect();

        let meta = app.state.user_meta.get(&norm_pid);
        let alias_line = meta
            .and_then(|m| m.alias_name.clone())
            .filter(|a| !a.trim().is_empty())
            .map(|a| format!("別名：{a}"));
        let notes_line = meta
            .and_then(|m| m.notes.clone())
            .filter(|n| !n.trim().is_empty());
        let translated = app
            .state
            .translated_description
            .as_ref()
            .filter(|(id, _)| *id == norm_pid)
            .map(|(_, t)| t.clone());
        let translate_pid = norm_pid.clone();
        let editing_meta = app.state.meta_editing.as_deref() == Some(norm_pid.as_str());
        let meta_pid_save = norm_pid.clone();
        let meta_pid_edit = norm_pid.clone();
        let mp_line = app.state.mp_index.as_ref().map(|idx| {
            use rimcrow_services::multiplayer_compat::{
                mod_status, status_description, status_label,
            };
            let active: std::collections::HashSet<String> = app
                .state
                .active_ids
                .iter()
                .map(|id| normalize_package_id(id))
                .collect();
            let st = mod_status(
                idx,
                &asset.package_id,
                asset.workshop_id.as_deref(),
                &asset.name,
                &asset.file_stats,
                &active,
            );
            let source = match st.status_source {
                "official" => "官方相容表",
                "xml_only" => "純 XML 模組",
                _ => "無資料",
            };
            let mut text = format!(
                "聯機相容：{}（{source}）{}",
                status_label(st.effective_status),
                status_description(st.effective_status)
            );
            if !st.notes.is_empty() {
                text.push_str(&format!("\n備註：{}", st.notes));
            }
            if st.has_patch {
                text.push_str(if st.patch_effective {
                    "\nMP Compat 可修正（已生效）"
                } else {
                    "\nMP Compat 可修正（需啟用 Multiplayer Compatibility）"
                });
            }
            text
        });

        let preview_file = asset
            .preview_path
            .as_deref()
            .or(asset.icon_path.as_deref())
            .map(PathBuf::from)
            .filter(|path| path.is_file());

        let mut hero = div()
            .relative()
            .w_full()
            .h(px(164.))
            .bg(p.bg_inset)
            .border_1()
            .border_color(p.border_muted)
            .rounded_xl()
            .overflow_hidden();

        if let Some(img_path) = preview_file {
            hero = hero.child(img(img_path).w_full().h_full().object_fit(ObjectFit::Cover));
        } else {
            hero = hero.child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .text_color(p.text_subtle)
                    .child(div().text_2xl().font_bold().child("RIM CROW"))
                    .child(
                        div()
                            .text_xs()
                            .child(locales.t("ui.mod_details.no_image", "圖片不存在")),
                    ),
            );
        }

        let unknown_ver = locales.t("ui.mod_details.unknown_version", "版本未知");
        hero = hero
            .child(
                div()
                    .absolute()
                    .top(px(6.))
                    .left_2()
                    .px(px(6.))
                    .py_0p5()
                    .rounded_md()
                    .bg(p.bg_glass)
                    .border_1()
                    .border_color(p.border_muted)
                    .text_xs()
                    .font_bold()
                    .text_color(p.text_main)
                    .child(format!(
                        "v {}",
                        asset.version.as_deref().unwrap_or(&unknown_ver)
                    )),
            )
            .child(
                div()
                    .absolute()
                    .top(px(6.))
                    .right_2()
                    .flex()
                    .gap_1()
                    .children(asset.supported_versions.iter().take(4).map(|v| {
                        let compat = game_ver.starts_with(v.as_str()) || v.starts_with(&game_ver);
                        div()
                            .px(px(6.))
                            .py_0p5()
                            .rounded_md()
                            .bg(if compat {
                                p.accent_success
                            } else {
                                p.accent_cool
                            })
                            .text_xs()
                            .font_bold()
                            .text_color(p.on_accent_dark)
                            .child(v.clone())
                    })),
            )
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .px(px(10.))
                    .py(px(6.))
                    .bg(rgba(0x0b1120cc))
                    .child(
                        div()
                            .text_sm()
                            .font_bold()
                            .text_color(p.text_main)
                            .truncate()
                            .child(asset.name.clone()),
                    ),
            );

        let err_tag = locales.t("common.severity.error", "錯誤");
        let warn_tag = locales.t("common.severity.warning", "警告");
        card = card.child(hero).child(
            div()
                .id("details-body-scroll")
                .flex_1()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_2()
                .px_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(p.text_dim)
                        .border_b_1()
                        .border_color(p.border_muted)
                        .pb_1()
                        .child(asset.package_id_raw.clone().unwrap_or(asset.package_id)),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .children(asset.authors.iter().map(|author| {
                            div()
                                .px(px(6.))
                                .py_0p5()
                                .rounded_md()
                                .bg(p.bg_elevated)
                                .border_1()
                                .border_color(p.accent_highlight)
                                .text_xs()
                                .text_color(p.text_soft)
                                .child(author.clone())
                        }))
                        .children(asset.supported_languages.iter().take(4).map(|lang| {
                            div()
                                .px(px(6.))
                                .py_0p5()
                                .rounded_md()
                                .bg(p.bg_elevated)
                                .border_1()
                                .border_color(p.accent_secondary)
                                .text_xs()
                                .text_color(p.accent_secondary)
                                .child(lang.clone())
                        })),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(6.))
                        .child(
                            div()
                                .id("detail-open-dir")
                                .cursor_pointer()
                                .px_2()
                                .py_1()
                                .rounded_lg()
                                .bg(p.bg_elevated)
                                .border_1()
                                .border_color(p.border_subtle)
                                .text_xs()
                                .font_semibold()
                                .text_color(p.text_main)
                                .child(locales.t("ui.mod_details.open_folder", "開啟本機資料夾"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.state.open_target_externally(&mod_path);
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .id("detail-toggle-temp")
                                .cursor_pointer()
                                .px_2()
                                .py_1()
                                .rounded_lg()
                                .bg(if in_temp {
                                    p.accent_warn
                                } else {
                                    p.bg_elevated
                                })
                                .border_1()
                                .border_color(p.border_subtle)
                                .text_xs()
                                .font_semibold()
                                .text_color(if in_temp {
                                    p.on_accent_dark
                                } else {
                                    p.text_main
                                })
                                .child(if in_temp {
                                    locales.t("ui.mod_details.remove_temp", "移出臨時")
                                } else {
                                    locales.t("ui.mod_details.add_temp", "加入臨時")
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.state.toggle_temp_mod(&norm_pid);
                                    cx.notify();
                                })),
                        ),
                )
                .children(alias_line.map(|text| {
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(p.accent_secondary)
                        .child(text)
                }))
                .children(
                    notes_line.map(|text| div().text_xs().text_color(p.text_soft).child(text)),
                )
                .child(if editing_meta {
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(Input::new(&app.modal_inputs.meta_alias).small())
                        .child(Input::new(&app.modal_inputs.meta_notes).small())
                        .child(
                            div()
                                .flex()
                                .gap(px(6.))
                                .child(
                                    Button::new("meta-save")
                                        .xsmall()
                                        .primary()
                                        .label("儲存")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let alias = this
                                                .modal_inputs
                                                .meta_alias
                                                .read(cx)
                                                .value()
                                                .to_string();
                                            let notes = this
                                                .modal_inputs
                                                .meta_notes
                                                .read(cx)
                                                .value()
                                                .to_string();
                                            this.state.status_message = match this
                                                .state
                                                .save_user_alias(&meta_pid_save, &alias, &notes)
                                            {
                                                Ok(()) => "已儲存別名與備註".into(),
                                                Err(e) => format!("儲存別名失敗：{e}"),
                                            };
                                            this.state.meta_editing = None;
                                            cx.notify();
                                        })),
                                )
                                .child(Button::new("meta-cancel").xsmall().label("取消").on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.state.meta_editing = None;
                                        cx.notify();
                                    }),
                                )),
                        )
                        .into_any_element()
                } else {
                    Button::new("meta-edit")
                        .xsmall()
                        .label("編輯別名與備註")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let meta = this.state.user_meta.get(&meta_pid_edit).cloned();
                            let alias = meta
                                .as_ref()
                                .and_then(|m| m.alias_name.clone())
                                .unwrap_or_default();
                            let notes = meta.and_then(|m| m.notes).unwrap_or_default();
                            this.modal_inputs
                                .meta_alias
                                .update(cx, |st, cx| st.set_value(alias, window, cx));
                            this.modal_inputs
                                .meta_notes
                                .update(cx, |st, cx| st.set_value(notes, window, cx));
                            this.state.meta_editing = Some(meta_pid_edit.clone());
                            cx.notify();
                        }))
                        .into_any_element()
                })
                .children(mp_line.map(|text| div().text_xs().text_color(p.text_soft).child(text)))
                .child(
                    div()
                        .p_2()
                        .rounded_lg()
                        .bg(p.bg_inset)
                        .text_xs()
                        .text_color(p.text_soft)
                        .child(asset.description.unwrap_or_else(|| {
                            locales.t("ui.mod_details.no_description", "（此模組未提供簡介）")
                        })),
                )
                .child(
                    div()
                        .id("detail-ai-translate")
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .rounded_lg()
                        .bg(p.bg_elevated)
                        .border_1()
                        .border_color(p.border_subtle)
                        .text_xs()
                        .font_semibold()
                        .text_color(p.text_main)
                        .child(if app.state.ai_busy {
                            "AI 處理中..."
                        } else {
                            "AI 翻譯名稱與簡介"
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            start_translate_description(this, translate_pid.clone(), cx);
                        })),
                )
                .children(translated.map(|text| {
                    div()
                        .p_2()
                        .rounded_lg()
                        .bg(p.bg_inset)
                        .border_1()
                        .border_color(p.accent_secondary)
                        .text_xs()
                        .text_color(p.text_soft)
                        .child(text)
                }))
                .children(issues.into_iter().map(move |issue| {
                    let is_err = matches!(issue.severity, IssueSeverity::Error);
                    let border_col = if is_err {
                        p.accent_danger
                    } else {
                        p.accent_warn
                    };
                    div()
                        .p_2()
                        .rounded_lg()
                        .bg(p.bg_inset)
                        .border_1()
                        .border_color(border_col)
                        .text_xs()
                        .text_color(border_col)
                        .child(format!(
                            "[{}] {}",
                            if is_err { &err_tag } else { &warn_tag },
                            issue.message
                        ))
                })),
        );
    } else {
        card = card
            .child(
                div()
                    .h(px(120.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_end()
                    .pb_3()
                    .gap_2()
                    .child(div().text_2xl().text_color(p.text_dim).child("❖"))
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(p.text_dim)
                            .child("SELECT A MOD"),
                    ),
            )
            // 燈光效果（對齊原版 LampEffect）：亮線下方由青色漸層向下淡出
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(div().w_4_5().h(px(2.)).rounded_full().bg(p.accent_primary))
                    .child(div().w_full().h(px(150.)).bg(linear_gradient(
                        180.,
                        linear_color_stop(rgba(0x06b6d455), 0.),
                        linear_color_stop(rgba(0x06b6d400), 1.),
                    ))),
            )
            .child(render_icon_cloud(app))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child(RimIcon::HexEmblem.into_icon(px(140.), rgba(0x94a3b855).into())),
            );
    }

    card
}

/// 雙排定位與篩選工具列（對齊 `ModList.vue`）。
fn render_list_toolbar(
    spec: ListToolbarSpec<'_>,
    p: &RimPalette,
    on_locate: impl Fn(&mut RimCrowApp, &mut Context<RimCrowApp>) + 'static,
    on_cycle_sort: impl Fn(&mut RimCrowApp, &mut Context<RimCrowApp>) + 'static,
    on_toggle_asc: impl Fn(&mut RimCrowApp, &mut Context<RimCrowApp>) + 'static,
    cx: &mut Context<RimCrowApp>,
) -> impl IntoElement {
    let _ = spec.sort_mode;
    div()
        .px_2()
        .py(px(6.))
        .bg(p.bg_deep)
        .border_b_1()
        .border_color(p.border_muted)
        .flex()
        .flex_col()
        .gap_1()
        // 第一排：定位輸入 + 定位按鈕 + 視圖切換
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(RimIcon::Search.into_icon(px(13.), p.text_dim))
                .child(
                    div()
                        .flex_1()
                        .child(Input::new(&spec.inputs.locate).small().cleanable(true)),
                )
                .child(
                    div()
                        .id((spec.id_prefix, 1usize))
                        .cursor_pointer()
                        .px(px(10.))
                        .py_1()
                        .rounded_lg()
                        .bg(spec.accent_soft)
                        .border_1()
                        .border_color(spec.accent_border)
                        .text_xs()
                        .font_bold()
                        .text_color(spec.accent)
                        .child(spec.locate_label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            on_locate(this, cx);
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .id((spec.id_prefix, 2usize))
                        .cursor_pointer()
                        .size(px(26.))
                        .rounded_md()
                        .bg(spec.accent_soft)
                        .border_1()
                        .border_color(spec.accent_border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(RimIcon::List.into_icon(px(14.), spec.accent))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.simple_view = !this.state.simple_view;
                            cx.notify();
                        })),
                ),
        )
        // 第二排：篩選輸入 + 排序按鈕 + 升降冪按鈕
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(RimIcon::Filter.into_icon(px(13.), p.text_dim))
                .child(
                    div()
                        .flex_1()
                        .child(Input::new(&spec.inputs.filter).small().cleanable(true)),
                )
                .child(
                    div()
                        .id((spec.id_prefix, 3usize))
                        .cursor_pointer()
                        .px(px(10.))
                        .py_1()
                        .rounded_lg()
                        .bg(spec.accent_soft)
                        .border_1()
                        .border_color(spec.accent_border)
                        .text_xs()
                        .font_bold()
                        .text_color(spec.accent)
                        .child(spec.sort_label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            on_cycle_sort(this, cx);
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .id((spec.id_prefix, 4usize))
                        .cursor_pointer()
                        .size(px(26.))
                        .rounded_md()
                        .bg(spec.accent_soft)
                        .border_1()
                        .border_color(spec.accent_border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(RimIcon::ArrowUpDown.into_icon(px(14.), spec.accent))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            on_toggle_asc(this, cx);
                            cx.notify();
                        })),
                ),
        )
}

/// 共用主模組清單欄渲染（供「停用」與「啟用」兩欄共用，消除重複卡片與過濾排序程式碼）。
fn render_mod_list_column(
    app: &RimCrowApp,
    p: &RimPalette,
    kind: ModListKind,
    cx: &mut Context<RimCrowApp>,
) -> impl IntoElement {
    let is_active = kind == ModListKind::Active;
    let inputs = if is_active {
        &app.list_inputs.active
    } else {
        &app.list_inputs.inactive
    };
    let source_ids = if is_active {
        &app.state.active_ids
    } else {
        &app.state.inactive_ids
    };
    let (sort_mode, sort_asc) = if is_active {
        (app.state.active_sort_mode, app.state.active_sort_asc)
    } else {
        (app.state.inactive_sort_mode, app.state.inactive_sort_asc)
    };
    let (
        accent,
        accent_soft,
        accent_border,
        accent_header,
        title,
        tb_prefix,
        scroll_id,
        row_prefix,
        card_prefix,
    ) = if is_active {
        (
            p.accent_success,
            p.accent_success_soft,
            p.accent_success_border,
            p.accent_success_header,
            app.state.locales.t("ui.app.main_list.active", "啟用"),
            "active-tb",
            "col-active-scroll",
            "active-row",
            "active-card",
        )
    } else {
        (
            p.accent_primary,
            p.accent_primary_soft,
            p.accent_primary_border,
            p.accent_primary_header,
            app.state.locales.t("ui.app.main_list.deactivated", "停用"),
            "inactive-tb",
            "col-inactive-scroll",
            "inactive-row",
            "inactive-card",
        )
    };

    let filter_lower = inputs.filter.read(cx).value().trim().to_ascii_lowercase();
    let total_count = source_ids.len();
    let mut filtered: Vec<(usize, String)> = source_ids
        .iter()
        .enumerate()
        .filter(|(_, pid)| mod_matches_filter(app, pid, &filter_lower))
        .map(|(i, id)| (i, id.clone()))
        .collect();
    sort_display_list(app, &mut filtered, sort_mode, sort_asc);

    let mut issue_flags: HashMap<String, bool> = HashMap::new();
    if is_active {
        for i in &app.state.issues {
            let e = issue_flags
                .entry(normalize_package_id(&i.package_id))
                .or_insert(false);
            *e |= matches!(i.severity, IssueSeverity::Error);
        }
    }

    let mut header_right = div().flex().items_center().gap_1();
    if is_active && !app.state.issues.is_empty() {
        let issue_count = app.state.issues.len();
        let err_count = app
            .state
            .issues
            .iter()
            .filter(|i| matches!(i.severity, IssueSeverity::Error))
            .count();
        let (badge_col, badge_bg) = if err_count > 0 {
            (p.accent_danger, p.accent_danger_soft)
        } else {
            (p.accent_warn, p.accent_warn_soft)
        };
        header_right = header_right.child(
            div()
                .px(px(6.))
                .py_0p5()
                .rounded_full()
                .bg(badge_bg)
                .border_1()
                .border_color(badge_col)
                .flex()
                .items_center()
                .gap_1()
                .text_xs()
                .font_bold()
                .text_color(badge_col)
                .child(RimIcon::Alert.into_icon(px(12.), badge_col))
                .child(format!("{issue_count}")),
        );
    }
    header_right = header_right.child(
        div()
            .px_2()
            .py_0p5()
            .rounded_md()
            .bg(p.bg_inset)
            .text_xs()
            .font_bold()
            .text_color(accent)
            .child(if filter_lower.is_empty() {
                format!("{total_count}")
            } else {
                format!("{} / {total_count}", filtered.len())
            }),
    );

    let toolbar = render_list_toolbar(
        ListToolbarSpec {
            id_prefix: tb_prefix,
            inputs,
            accent,
            accent_soft,
            accent_border,
            sort_mode,
            locate_label: app.state.locales.t("ui.mod_list.locate", "定位"),
            sort_label: sort_mode.label().to_string(),
        },
        p,
        move |this, cx| {
            let (q, ids) = if is_active {
                (
                    this.list_inputs.active.locate.read(cx).value().to_string(),
                    this.state.active_ids.clone(),
                )
            } else {
                (
                    this.list_inputs
                        .inactive
                        .locate
                        .read(cx)
                        .value()
                        .to_string(),
                    this.state.inactive_ids.clone(),
                )
            };
            this.state.locate_mod(&q, &ids);
        },
        move |this, _| {
            if is_active {
                this.state.active_sort_mode = this.state.active_sort_mode.next();
            } else {
                this.state.inactive_sort_mode = this.state.inactive_sort_mode.next();
            }
        },
        move |this, _| {
            if is_active {
                this.state.active_sort_asc = !this.state.active_sort_asc;
            } else {
                this.state.inactive_sort_asc = !this.state.inactive_sort_asc;
            }
        },
        cx,
    );

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(if is_active { 260. } else { 240. }))
        .h_full()
        .bg(p.bg_panel)
        .border_2()
        .border_color(accent_border)
        .rounded_2xl()
        .overflow_hidden()
        .child(
            div()
                .h(px(32.))
                .px_3()
                .bg(accent_header)
                .border_b_1()
                .border_color(p.border_muted)
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(div().size(px(7.)).rounded_full().bg(accent))
                        .child(div().text_sm().font_bold().text_color(accent).child(title)),
                )
                .child(header_right),
        )
        .child(toolbar)
        .child(div().flex_1().min_h_0().flex().flex_col().child({
            let rows = Rc::new(filtered);
            let issue_flags = Rc::new(issue_flags);
            let pal = *p;
            let style = RowStyle {
                is_active,
                accent,
                accent_soft,
                accent_header,
                row_prefix,
                card_prefix,
            };
            uniform_list(
                scroll_id,
                rows.len(),
                cx.processor(move |this, range: Range<usize>, _window, cx| {
                    let sources: Vec<String> = rows[range.clone()]
                        .iter()
                        .filter_map(|(_, pid)| thumb_source(this, &normalize_package_id(pid)))
                        .collect();
                    this.request_thumbs(sources, cx);
                    range
                        .map(|i| {
                            let (idx, pid) = &rows[i];
                            div()
                                .pb(px(3.))
                                .child(render_mod_row(
                                    this,
                                    &pal,
                                    style,
                                    *idx,
                                    pid,
                                    &issue_flags,
                                    cx,
                                ))
                                .into_any_element()
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .flex_1()
            .px(px(6.))
            .pt(px(6.))
        }))
}

/// 模組列配色與元素 ID 前綴（停用／啟用欄不同）。
#[derive(Clone, Copy)]
struct RowStyle {
    is_active: bool,
    accent: Hsla,
    accent_soft: Hsla,
    accent_header: Hsla,
    row_prefix: &'static str,
    card_prefix: &'static str,
}

/// 單一模組列（只在可見範圍內建立，見 `uniform_list`）。
fn render_mod_row(
    app: &RimCrowApp,
    p: &RimPalette,
    style: RowStyle,
    idx: usize,
    pid: &str,
    issue_flags: &HashMap<String, bool>,
    cx: &mut Context<RimCrowApp>,
) -> AnyElement {
    let RowStyle {
        is_active,
        accent,
        accent_soft,
        accent_header,
        row_prefix,
        card_prefix,
    } = style;
    let pid = pid.to_string();
    let selected = app.state.selected_mod_id.clone();
    let simple = app.state.simple_view;
    let norm = normalize_package_id(&pid);
    let asset = app.state.assets_by_id.get(&norm);
    let name = app.state.display_name(&norm).unwrap_or_else(|| pid.clone());
    let ver_tag = asset
        .and_then(|a| a.supported_versions.last())
        .cloned()
        .unwrap_or_default();
    let thumb = thumb_source(app, &norm).and_then(|s| app.thumb_for(&s));
    let flag = if is_active {
        issue_flags.get(&norm).copied()
    } else {
        None
    };
    let has_err = flag == Some(true);
    let has_warn = flag == Some(false);
    let is_sel = selected.as_deref() == Some(norm.as_str());
    let pid_click = norm.clone();
    let row_hover = p.bg_row_hover;

    let actions: Vec<AnyElement> = if is_active {
        let pid_up = norm.clone();
        let pid_down = norm.clone();
        let pid_off = norm;
        vec![
            div()
                .id(("act-up", idx))
                .cursor_pointer()
                .px_1()
                .rounded_sm()
                .bg(p.bg_elevated)
                .text_xs()
                .text_color(p.text_dim)
                .child("↑")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.move_active_mod(&pid_up, -1);
                    cx.notify();
                }))
                .into_any_element(),
            div()
                .id(("act-dn", idx))
                .cursor_pointer()
                .px_1()
                .rounded_sm()
                .bg(p.bg_elevated)
                .text_xs()
                .text_color(p.text_dim)
                .child("↓")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.move_active_mod(&pid_down, 1);
                    cx.notify();
                }))
                .into_any_element(),
            div()
                .id(("act-off", idx))
                .cursor_pointer()
                .px_1()
                .rounded_sm()
                .bg(p.accent_danger_soft)
                .text_xs()
                .text_color(p.accent_danger)
                .child("✕")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.toggle_mod(&pid_off, false);
                    cx.notify();
                }))
                .into_any_element(),
        ]
    } else {
        let pid_on = norm;
        vec![
            div()
                .id(("btn-activate", idx))
                .cursor_pointer()
                .px(px(6.))
                .py_0p5()
                .rounded_sm()
                .bg(p.accent_primary_soft)
                .text_xs()
                .font_bold()
                .text_color(p.accent_primary)
                .child("+")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.toggle_mod(&pid_on, true);
                    cx.notify();
                }))
                .into_any_element(),
        ]
    };

    div()
        .id((row_prefix, idx))
        .flex()
        .items_center()
        .gap_1()
        // 左側 24×24 序號方格（對齊 ModItem.vue）
        .child(
            div()
                .size(px(24.))
                .flex_shrink_0()
                .rounded_md()
                .bg(if is_sel { accent_soft } else { accent_header })
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .font_bold()
                .text_color(if is_sel { p.text_main } else { accent })
                .child(format!("{}", idx + 1)),
        )
        // 右側卡片
        .child(
            div()
                .flex_1()
                .min_w_0()
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.))
                .px(px(6.))
                .py(px(if simple { 3. } else { 5. }))
                .rounded_lg()
                .bg(if is_sel { p.bg_elevated } else { p.bg_row })
                .border_1()
                .border_color(if is_sel {
                    accent
                } else if has_err {
                    p.accent_danger
                } else if has_warn {
                    p.accent_warn
                } else {
                    p.border_muted
                })
                .hover(move |s| s.bg(row_hover))
                .id((card_prefix, idx))
                // 單擊選取，雙擊啟用／停用（同原版 ModItem）
                .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                    if ev.click_count() >= 2 {
                        this.state.toggle_mod(&pid_click, !is_active);
                    } else {
                        this.state.selected_mod_id = Some(pid_click.clone());
                    }
                    cx.notify();
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .flex_1()
                        .min_w_0()
                        .child(if let Some(tpath) = thumb {
                            img(tpath)
                                .size(px(22.))
                                .rounded_sm()
                                .object_fit(ObjectFit::Cover)
                                .into_any_element()
                        } else {
                            div()
                                .size(px(22.))
                                .flex_shrink_0()
                                .rounded_sm()
                                .border_1()
                                .border_color(p.border_muted)
                                .bg(p.bg_inset)
                                .into_any_element()
                        })
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(if has_err {
                                    p.accent_danger
                                } else {
                                    p.text_soft
                                })
                                .truncate()
                                .child(name),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .flex_shrink_0()
                        .when(has_err || has_warn, |d| {
                            let col = if has_err {
                                p.accent_danger
                            } else {
                                p.accent_warn
                            };
                            d.child(RimIcon::Alert.into_icon(px(13.), col))
                        })
                        // 簡潔模式不顯示版本（原版只在縮圖模式顯示）
                        .when(!simple && !ver_tag.is_empty(), |d| {
                            d.child(
                                div()
                                    .px_1()
                                    .rounded_sm()
                                    .bg(p.accent_primary_soft)
                                    .text_xs()
                                    .text_color(p.accent_primary)
                                    .child(ver_tag),
                            )
                        })
                        // 操作按鈕只在選取列顯示，避免每列擠滿按鈕
                        .when(is_sel, |d| d.children(actions)),
                ),
        )
        .into_any_element()
}

/// 模組圖示雲（對齊原版 ImageCloud 的球面排列，靜態版）：取啟用模組已產生的縮圖，
/// 以費波那契球面點投影到平面，越靠前越大越不透明。
fn render_icon_cloud(app: &RimCrowApp) -> impl IntoElement {
    const AREA: f32 = 230.;
    const MAX_ICONS: usize = 18;
    let thumbs: Vec<PathBuf> = app
        .state
        .active_ids
        .iter()
        .filter_map(|pid| thumb_source(app, &normalize_package_id(pid)))
        .filter_map(|src| app.thumb_for(&src))
        .take(MAX_ICONS)
        .collect();
    let n = thumbs.len().max(1) as f32;
    let golden = std::f32::consts::PI * (3. - 5f32.sqrt());
    let mut items: Vec<(f32, f32, f32, PathBuf)> = thumbs
        .into_iter()
        .enumerate()
        .map(|(i, path)| {
            let y = 1. - 2. * (i as f32 + 0.5) / n;
            let r = (1. - y * y).sqrt();
            let theta = golden * i as f32;
            (r * theta.cos(), y, r * theta.sin(), path)
        })
        .collect();
    // 後方的先畫，前方的蓋在上面
    items.sort_by(|a, b| a.2.total_cmp(&b.2));
    div()
        .relative()
        .mx_auto()
        .mt(px(-130.))
        .size(px(AREA))
        .children(items.into_iter().map(|(x, y, z, path)| {
            let depth = (z + 1.) / 2.;
            let size = 26. + 22. * depth;
            let radius = AREA / 2. - 26.;
            img(path)
                .absolute()
                .left(px(AREA / 2. + x * radius - size / 2.))
                .top(px(AREA / 2. + y * radius - size / 2.))
                .size(px(size))
                .rounded_md()
                .object_fit(ObjectFit::Cover)
                .opacity(0.35 + 0.65 * depth)
        }))
}

/// 清單縮圖的來源圖（預覽圖優先，其次圖示）。
fn thumb_source(app: &RimCrowApp, norm: &str) -> Option<String> {
    let a = app.state.assets_by_id.get(norm)?;
    a.preview_path
        .clone()
        .or_else(|| a.icon_path.clone())
        .filter(|s| !s.is_empty())
}

/// 第四欄：輔助分頁（臨時 / 禁用 / 分組 / 備份）＋ 底部經典操作按鈕組。
fn render_sidebar_column(
    app: &RimCrowApp,
    p: &RimPalette,
    cx: &mut Context<RimCrowApp>,
) -> impl IntoElement {
    let locales = &app.state.locales;
    let (tab_color, tab_border, tab_header, tab_soft) = match app.sidebar_tab {
        SidebarTab::Temp => (
            p.accent_warning,
            p.accent_warning_border,
            p.accent_warning_header,
            p.accent_warning_soft,
        ),
        SidebarTab::Disabled => (
            p.accent_danger,
            p.accent_danger_soft,
            p.accent_danger_soft,
            p.accent_danger_soft,
        ),
        SidebarTab::Group => (
            p.accent_special,
            p.accent_special_border,
            p.accent_special_soft,
            p.accent_special_soft,
        ),
        SidebarTab::Backup => (
            p.accent_cool,
            p.accent_cool_soft,
            p.accent_cool_soft,
            p.accent_cool_soft,
        ),
    };

    let tab_body = match app.sidebar_tab {
        SidebarTab::Temp => {
            let filter_lower = app
                .list_inputs
                .temp
                .filter
                .read(cx)
                .value()
                .trim()
                .to_ascii_lowercase();
            let filtered: Vec<String> = app
                .state
                .temp_ids
                .iter()
                .filter(|pid| mod_matches_filter(app, pid, &filter_lower))
                .cloned()
                .collect();

            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(render_list_toolbar(
                    ListToolbarSpec {
                        id_prefix: "temp-tb",
                        inputs: &app.list_inputs.temp,
                        accent: p.accent_warning,
                        accent_soft: p.accent_warning_soft,
                        accent_border: p.accent_warning_border,
                        sort_mode: ListSortMode::Default,
                        locate_label: locales.t("ui.mod_list.locate", "定位"),
                        sort_label: ListSortMode::Default.label().to_string(),
                    },
                    p,
                    |this, cx| {
                        let q = this.list_inputs.temp.locate.read(cx).value().to_string();
                        let ids = this.state.temp_ids.clone();
                        this.state.locate_mod(&q, &ids);
                    },
                    |_, _| {},
                    |_, _| {},
                    cx,
                ))
                .child(if filtered.is_empty() {
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .text_color(p.text_subtle)
                        .child(locales.t("ui.sidebar.temp_empty", "可將模組加入至此"))
                        .into_any_element()
                } else {
                    div()
                        .id("side-temp")
                        .flex_1()
                        .overflow_y_scroll()
                        .p(px(6.))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(filtered.into_iter().enumerate().map(|(idx, pid)| {
                            let norm = normalize_package_id(&pid);
                            let name = app
                                .state
                                .assets_by_id
                                .get(&norm)
                                .map(|a| a.name.clone())
                                .unwrap_or_else(|| pid.clone());
                            let pid_on = norm.clone();
                            let pid_rm = norm;
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .px_2()
                                .py_1()
                                .rounded_lg()
                                .bg(p.bg_row)
                                .border_1()
                                .border_color(p.border_muted)
                                .text_xs()
                                .child(div().truncate().text_color(p.text_soft).child(name))
                                .child(
                                    div()
                                        .flex()
                                        .gap_1()
                                        .child(
                                            div()
                                                .id(("temp-act", idx))
                                                .cursor_pointer()
                                                .px(px(6.))
                                                .rounded_sm()
                                                .bg(p.accent_success_soft)
                                                .text_color(p.accent_success)
                                                .font_bold()
                                                .child("+")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.state.toggle_mod(&pid_on, true);
                                                    cx.notify();
                                                })),
                                        )
                                        .child(
                                            div()
                                                .id(("temp-rm", idx))
                                                .cursor_pointer()
                                                .px(px(6.))
                                                .rounded_sm()
                                                .bg(p.bg_elevated)
                                                .text_color(p.text_dim)
                                                .child("✕")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.state.toggle_temp_mod(&pid_rm);
                                                    cx.notify();
                                                })),
                                        ),
                                )
                        }))
                        .into_any_element()
                })
                .into_any_element()
        }
        SidebarTab::Disabled => {
            let disabled: Vec<_> = app
                .state
                .assets_by_id
                .values()
                .filter(|a| a.disabled)
                .map(|a| (a.package_id.clone(), a.name.clone()))
                .collect();
            div()
                .id("side-disabled")
                .flex_1()
                .overflow_y_scroll()
                .p_2()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_xs().text_color(p.text_dim).child(format!(
                    "{}：{}",
                    locales.t("ui.sidebar.disabled_count", "已硬性禁用模組"),
                    disabled.len()
                )))
                .children(disabled.into_iter().map(|(_, name)| {
                    div()
                        .px_2()
                        .py_1()
                        .rounded_lg()
                        .bg(p.bg_row)
                        .border_1()
                        .border_color(p.border_muted)
                        .text_xs()
                        .text_color(p.accent_danger)
                        .child(name)
                }))
                .into_any_element()
        }
        SidebarTab::Group => {
            let groups = app
                .state
                .db
                .as_ref()
                .and_then(|d| d.list_groups().ok())
                .unwrap_or_default();
            div()
                .id("side-group")
                .flex_1()
                .overflow_y_scroll()
                .p_2()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_xs().text_color(p.text_dim).child(format!(
                    "{}：{}",
                    locales.t("ui.sidebar.group_count", "自訂分組"),
                    groups.len()
                )))
                .children(groups.into_iter().map(|g| {
                    div()
                        .px_2()
                        .py_1()
                        .rounded_lg()
                        .bg(p.bg_row)
                        .border_1()
                        .border_color(p.border_muted)
                        .text_xs()
                        .text_color(p.text_main)
                        .child(format!("{} ({})", g.name, g.mod_ids.len()))
                }))
                .into_any_element()
        }
        SidebarTab::Backup => {
            let restore_label = locales.t("common.action.restore", "還原");
            div()
                .id("side-backup")
                .flex_1()
                .overflow_y_scroll()
                .p_2()
                .flex()
                .flex_col()
                .gap_1()
                .children(
                    app.state
                        .backups
                        .iter()
                        .take(20)
                        .enumerate()
                        .map(|(idx, b)| {
                            let b_path = b.path.clone();
                            let restore_text = restore_label.clone();
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .px_2()
                                .py_1()
                                .rounded_lg()
                                .bg(p.bg_row)
                                .border_1()
                                .border_color(p.border_muted)
                                .text_xs()
                                .child(
                                    div()
                                        .truncate()
                                        .text_color(p.text_main)
                                        .child(b.name.clone()),
                                )
                                .child(
                                    div()
                                        .id(("side-restore", idx))
                                        .cursor_pointer()
                                        .px(px(6.))
                                        .py_0p5()
                                        .rounded_sm()
                                        .bg(p.accent_cool)
                                        .text_color(p.text_main)
                                        .font_bold()
                                        .child(restore_text)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.state.restore_backup(&b_path);
                                            cx.notify();
                                        })),
                                )
                        }),
                )
                .into_any_element()
        }
    };

    div()
        .flex()
        .flex_col()
        .w(px(320.))
        .min_w(px(270.))
        .h_full()
        .bg(p.bg_panel)
        .border_2()
        .border_color(tab_border)
        .rounded_2xl()
        .overflow_hidden()
        .child(
            div()
                .h(px(32.))
                .px_2()
                .bg(tab_header)
                .border_b_1()
                .border_color(p.border_muted)
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .children(SidebarTab::ALL.iter().map(|&tab| {
                            let active = app.sidebar_tab == tab;
                            let (lk, ld) = tab.locale_key();
                            div()
                                .id(("sidebar-tab", tab as usize))
                                .cursor_pointer()
                                .px(px(7.))
                                .py_0p5()
                                .rounded_lg()
                                .bg(if active {
                                    tab_soft
                                } else {
                                    rgba(0x00000000).into()
                                })
                                .flex()
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .font_bold()
                                .text_color(if active { tab_color } else { p.text_dim })
                                .when(active, |d| {
                                    d.child(div().size(px(6.)).rounded_full().bg(tab_color))
                                })
                                .child(locales.t(lk, ld))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.sidebar_tab = tab;
                                    cx.notify();
                                }))
                        })),
                )
                .child(
                    div()
                        .px(px(6.))
                        .py_0p5()
                        .rounded_full()
                        .bg(p.bg_inset)
                        .text_xs()
                        .font_bold()
                        .text_color(tab_color)
                        .child(format!("{}", app.state.temp_ids.len())),
                ),
        )
        .child(tab_body)
        .child(
            div()
                .flex_shrink_0()
                .p(px(10.))
                .bg(p.bg_glass)
                .border_t_1()
                .border_color(p.border_muted)
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .gap(px(6.))
                        .child(
                            div()
                                .id("base-scan")
                                .cursor_pointer()
                                .flex_1()
                                .py(px(6.))
                                .rounded_lg()
                                .bg(p.bg_elevated)
                                .border_1()
                                .border_color(p.border_subtle)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .font_bold()
                                .text_color(p.text_soft)
                                .child(locales.t("ui.app.actions.scan", "掃描"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.state.scan_mods();
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .id("base-autosort")
                                .cursor_pointer()
                                .flex_1()
                                .py(px(6.))
                                .rounded_lg()
                                .bg(p.accent_tip)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .font_bold()
                                .text_color(p.on_accent_dark)
                                .child(locales.t("ui.app.actions.autosort", "自動排序"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.state.auto_sort();
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .id("base-save")
                                .cursor_pointer()
                                .flex_1()
                                .py(px(6.))
                                .rounded_lg()
                                .bg(if app.state.is_dirty {
                                    p.accent_secondary
                                } else {
                                    p.accent_primary
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap_1()
                                .text_xs()
                                .font_bold()
                                .text_color(p.on_accent_dark)
                                .child(RimIcon::Save.into_icon(px(13.), p.on_accent_dark))
                                .child(if app.state.is_dirty {
                                    locales.t("ui.app.actions.save_changes", "儲存變動")
                                } else {
                                    locales.t("common.action.save", "儲存")
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.state.save_load_order();
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(6.))
                        .child(
                            div()
                                .id("base-reset")
                                .cursor_pointer()
                                .w(px(38.))
                                .py_2()
                                .rounded_lg()
                                .bg(p.accent_warn)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(RimIcon::RotateCcw.into_icon(px(15.), p.on_accent_dark))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.state.deactivate_all_non_core();
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .id("base-launch")
                                .cursor_pointer()
                                .flex_1()
                                .py_2()
                                .rounded_lg()
                                .bg(p.accent_success)
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(6.))
                                .text_sm()
                                .font_bold()
                                .text_color(p.on_accent_dark)
                                .child(RimIcon::Play.into_icon(px(13.), p.on_accent_dark))
                                .child(locales.t("ui.app.actions.launch_game", "啟動遊戲"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.state.launch_game();
                                    cx.notify();
                                })),
                        ),
                ),
        )
}
