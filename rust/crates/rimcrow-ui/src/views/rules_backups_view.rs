//! 排序策略、規則警告、備份輪換與 `RC-` 分享碼視圖。

use crate::state::{COMMUNITY_RULES_URL, commit_downloaded_community_rules, shared_runtime};
use crate::views::RimCrowApp;
use gpui::{Context, IntoElement, ParentElement as _, Styled as _, div};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::Input;
use gpui_component::{ActiveTheme as _, Sizable as _, StyledExt as _};
use rimcrow_engine::sorter::SortStrategy;
use rimcrow_services::network::{
    ProxyConfig, ProxyMode, build_http_client, download_file_atomic, github_blob_to_raw_url,
};

pub fn render_rules_backups_view(
    app: &RimCrowApp,
    cx: &mut Context<RimCrowApp>,
) -> impl IntoElement {
    let border = cx.theme().border;
    let muted_fg = cx.theme().muted_foreground;
    let strategy = app.state.sort_config.strategy;
    let follow_deps = app.state.sort_config.regular_mods_follow_dependencies;
    let follow_lang = app.state.sort_config.language_packs_follow_targets;
    let wide_lang = app.state.sort_config.wide_language_pack_detection;

    div()
        .flex()
        .flex_col()
        .flex_1()
        .p_3()
        .gap_3()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().font_semibold().child("排序策略："))
                .child(
                    Button::new("strat-classic")
                        .small()
                        .label("Classic 經典")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.sort_config.strategy = SortStrategy::Classic;
                            this.state.persist_sort_config();
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("strat-edge")
                        .small()
                        .label("EdgeEnhanced 邊緣增強")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.sort_config.strategy = SortStrategy::EdgeEnhanced;
                            this.state.persist_sort_config();
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted_fg)
                        .child(format!("目前：{strategy:?}")),
                ),
        )
        .child(
            div()
                .flex()
                .gap_2()
                .child(
                    Button::new("toggle-follow-deps")
                        .small()
                        .label(format!(
                            "依賴貼邊: {}",
                            if follow_deps { "開" } else { "關" }
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.sort_config.regular_mods_follow_dependencies =
                                !this.state.sort_config.regular_mods_follow_dependencies;
                            this.state.persist_sort_config();
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("toggle-follow-lang")
                        .small()
                        .label(format!(
                            "語言包貼邊: {}",
                            if follow_lang { "開" } else { "關" }
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.sort_config.language_packs_follow_targets =
                                !this.state.sort_config.language_packs_follow_targets;
                            this.state.persist_sort_config();
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("toggle-wide-lang")
                        .small()
                        .label(format!(
                            "寬泛語言包判定: {}",
                            if wide_lang { "開" } else { "關" }
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.sort_config.wide_language_pack_detection =
                                !this.state.sort_config.wide_language_pack_detection;
                            this.state.persist_sort_config();
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("update-community-rules")
                        .small()
                        .label("更新社群規則庫")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let Some(target) =
                                this.state.paths.as_ref().map(|p| p.community_rules_path())
                            else {
                                this.state.status_message = "找不到資料目錄，無法更新社群規則庫".into();
                                cx.notify();
                                return;
                            };
                            let proxy_cfg = ProxyConfig {
                                mode: ProxyMode::from_str_lossy(
                                    &this.state.settings.network.proxy_mode,
                                ),
                                custom_url: this.state.settings.network.proxy_url.clone(),
                            };
                            this.state.status_message = "社群規則庫開始更新...".into();
                            cx.notify();
                            cx.spawn(async move |weak_this, cx| {
                                let staged = target.with_extension("json.download");
                                let res = shared_runtime()
                                    .spawn({
                                        let staged = staged.clone();
                                        async move {
                                            let client = build_http_client(&proxy_cfg, 120)?;
                                            let url = github_blob_to_raw_url(COMMUNITY_RULES_URL);
                                            download_file_atomic(&client, &url, &staged).await
                                        }
                                    })
                                    .await;
                                let msg = match res {
                                    Ok(Ok(_)) => {
                                        match commit_downloaded_community_rules(&staged, &target) {
                                            Ok(n) => format!("社群規則庫更新完畢（{n} 條規則）"),
                                            Err(e) => format!("社群規則庫更新失敗: {e}"),
                                        }
                                    }
                                    Ok(Err(e)) => format!("社群規則庫下載失敗: {e}"),
                                    Err(e) => format!("背景任務失敗: {e}"),
                                };
                                let _ = weak_this.update(cx, |app, cx| {
                                    app.state.status_message = msg;
                                    cx.notify();
                                });
                            })
                            .detach();
                        })),
                )
                .child(
                    Button::new("gen-share-code")
                        .small()
                        .primary()
                        .label("產生 RC- 分享碼")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.generate_share_code();
                            cx.notify();
                        })),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .child(Input::new(&app.modal_inputs.share_code).small()),
                )
                .child(
                    Button::new("import-share-code")
                        .small()
                        .primary()
                        .label("匯入分享碼")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let code = this.modal_inputs.share_code.read(cx).value().to_string();
                            this.state.import_share_code(&code);
                            cx.notify();
                        })),
                ),
        )
        .child(
            div()
                .border_1()
                .border_color(border)
                .rounded_md()
                .p_2()
                .child(if app.state.share_code_output.is_empty() {
                    "尚未產生分享碼".to_string()
                } else {
                    app.state.share_code_output.clone()
                }),
        )
        .children(app.state.import_check_report.as_ref().map(|report| {
            let count = |key: &str| report.summary.get(key).copied().unwrap_or(0);
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().font_semibold().child(format!(
                    "匯入檢查：相符 {}、僅包名相符 {}、替代版本 {}、其他版本 {}、缺少 {}、無法辨識 {}",
                    count("exact_match"),
                    count("package_match"),
                    count("replacement"),
                    count("other_version"),
                    count("missing"),
                    count("unknown"),
                )))
                .children(
                    report
                        .items
                        .iter()
                        .filter(|item| item.status != "exact_match")
                        .take(30)
                        .map(|item| {
                            let status = match item.status.as_str() {
                                "package_match" => "僅包名相符",
                                "replacement" => "替代版本",
                                "other_version" => "其他版本",
                                "missing" => "缺少",
                                "unknown" => "無法辨識",
                                other => other,
                            };
                            let label = if item.name.is_empty() {
                                item.package_id.clone()
                            } else {
                                format!("{}（{}）", item.name, item.package_id)
                            };
                            div()
                                .text_xs()
                                .child(format!("[{status}] {label}"))
                                .children(
                                    (!item.reason_text.is_empty())
                                        .then(|| div().pl_2().child(item.reason_text.clone())),
                                )
                        }),
                )
        }))
        .child(
            div()
                .font_semibold()
                .child(format!("排序警告 ({})", app.state.sort_warnings.len())),
        )
        .children(
            app.state
                .sort_warnings
                .iter()
                .take(15)
                .map(|w| div().text_xs().child(format!("[{}] {}", w.code, w.message))),
        )
        .child(
            div()
                .font_semibold()
                .child(format!("ModsConfig 備份 ({})", app.state.backups.len())),
        )
        .children(
            app.state
                .backups
                .iter()
                .take(15)
                .enumerate()
                .map(|(idx, b)| {
                    let b_path = b.path.clone();
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_xs()
                        .child(format!("{} ({} bytes)", b.name, b.size_bytes))
                        .child(
                            Button::new(("restore-backup", idx))
                                .xsmall()
                                .label("還原")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.state.restore_backup(&b_path);
                                    cx.notify();
                                })),
                        )
                }),
        )
}
