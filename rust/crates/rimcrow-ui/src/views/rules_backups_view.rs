//! 排序策略、規則警告、備份輪換與 `RC-` 分享碼視圖。

use crate::state::external_data::{ExternalDataKind, commit_external_data, staged_path};
use crate::state::shared_runtime;
use crate::views::RimCrowApp;
use crate::views::tasks::run_job;
use gpui::{Context, IntoElement, ParentElement as _, Styled as _, div};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::Input;
use gpui_component::{ActiveTheme as _, Sizable as _, StyledExt as _};
use rimcrow_engine::sorter::SortStrategy;
use rimcrow_services::mirror_catalog::{probe_github_mirror, refresh_catalog, save_catalog};
use rimcrow_services::network::{
    GithubMirror, ProxyConfig, ProxyMode, build_http_client, download_with_fallbacks,
    github_download_candidates,
};

/// 下載並提交一項外部資料（對應原版 `update_external_db`）；下載與匯入都在背景執行。
fn start_external_update(
    this: &mut RimCrowApp,
    kind: ExternalDataKind,
    cx: &mut Context<RimCrowApp>,
) {
    let Some(paths) = this.state.paths.clone() else {
        this.state.status_message = format!("找不到資料目錄，無法更新{}", kind.label());
        cx.notify();
        return;
    };
    let settings = &this.state.settings;
    let mirrors: Vec<GithubMirror> = settings
        .external_data
        .github_mirrors
        .iter()
        .map(|m| GithubMirror {
            id: m.id.clone(),
            label: m.label.clone(),
            url_template: m.url_template.clone(),
            url_mode: m.url_mode.clone(),
            enabled: m.enabled,
        })
        .collect();
    let candidates = github_download_candidates(
        &kind.url(settings),
        &settings.external_data.github_mirror_id,
        &mirrors,
        &this.state.dynamic_mirrors(),
    );
    let proxy_cfg = ProxyConfig {
        mode: ProxyMode::from_str_lossy(&settings.network.proxy_mode),
        custom_url: settings.network.proxy_url.clone(),
    };
    let target = kind.target(&paths);
    let source_url = kind.url(settings);
    let cache_db = paths.workshop_cache_db_path();
    this.state.status_message = format!("{}開始更新...", kind.label());
    cx.notify();
    cx.spawn(async move |weak_this, cx| {
        let res = shared_runtime()
            .spawn(async move {
                let staged = staged_path(&target);
                let client = build_http_client(&proxy_cfg, 300).map_err(|e| e.to_string())?;
                download_with_fallbacks(&client, &candidates, &staged)
                    .await
                    .map_err(|e| format!("下載失敗: {e}"))?;
                tokio::task::spawn_blocking(move || {
                    commit_external_data(kind, &source_url, &staged, &target, &cache_db)
                })
                .await
                .map_err(|e| e.to_string())?
            })
            .await;
        let msg = match res {
            Ok(Ok(summary)) => format!("{}更新完畢（{summary}）", kind.label()),
            Ok(Err(e)) => format!("{}更新失敗: {e}", kind.label()),
            Err(e) => format!("背景任務失敗: {e}"),
        };
        let _ = weak_this.update(cx, |app, cx| {
            app.state.reload_mp_index();
            app.state.status_message = msg;
            cx.notify();
        });
    })
    .detach();
}

fn update_button_id(kind: ExternalDataKind) -> &'static str {
    match kind {
        ExternalDataKind::CommunityRules => "update-community-rules",
        ExternalDataKind::WorkshopDb => "update-workshop-db",
        ExternalDataKind::InsteadDb => "update-instead-db",
        ExternalDataKind::MultiplayerCompatibility => "update-mp-compat",
        ExternalDataKind::MpCompatPackageIds => "update-mp-compat-ids",
    }
}

/// 動態節點可被單獨選用的上限（依目錄排序取前幾個健康節點）。
const SELECTABLE_DYNAMIC: usize = 10;

/// 鏡像選項依序循環：直連 → 自動 → 各自訂節點 → 健康的動態節點（啟用動態鏡像時）。
fn mirror_options(app_state: &crate::state::RimCrowState) -> Vec<String> {
    let ext = &app_state.settings.external_data;
    let mut options = vec!["direct".to_string(), "auto".to_string()];
    options.extend(ext.github_mirrors.iter().map(|m| m.id.clone()));
    if ext.github_dynamic_mirrors_enabled {
        options.extend(
            app_state
                .mirror_catalog
                .mirrors
                .iter()
                .filter(|n| n.health_status == "success")
                .take(SELECTABLE_DYNAMIC)
                .map(|n| format!("dynamic:{}", n.id)),
        );
    }
    options
}

fn next_mirror_selection(current: &str, options: &[String]) -> String {
    let pos = options.iter().position(|o| o == current).unwrap_or(0);
    options[(pos + 1) % options.len()].clone()
}

fn mirror_label(selection: &str, app_state: &crate::state::RimCrowState) -> String {
    match selection {
        "direct" | "" => "直連".into(),
        "auto" => "自動".into(),
        other => match other.strip_prefix("dynamic:") {
            Some(id) => app_state
                .mirror_catalog
                .mirrors
                .iter()
                .find(|n| n.id == id)
                .map_or_else(|| other.to_string(), |n| format!("動態 {}", n.label)),
            None => other.into(),
        },
    }
}

fn proxy_of(this: &RimCrowApp) -> ProxyConfig {
    ProxyConfig {
        mode: ProxyMode::from_str_lossy(&this.state.settings.network.proxy_mode),
        custom_url: this.state.settings.network.proxy_url.clone(),
    }
}

/// 抓取動態鏡像來源並探測前 24 個節點（原版預設 probe_limit），寫入快取。
fn start_mirror_refresh(this: &mut RimCrowApp, cx: &mut Context<RimCrowApp>) {
    let Some(path) = this.state.mirror_catalog_path() else {
        return;
    };
    let previous = this.state.mirror_catalog.clone();
    let proxy = proxy_of(this);
    run_job(this, "刷新動態鏡像目錄", false, cx, move |job| {
        job.report("刷新動態鏡像目錄：抓取來源並探測節點中...");
        let client = build_http_client(&proxy, 60).map_err(|e| e.to_string())?;
        let cat =
            tokio::runtime::Handle::current().block_on(refresh_catalog(&client, &previous, 24));
        save_catalog(&path, &cat)?;
        let healthy = cat
            .mirrors
            .iter()
            .filter(|n| n.health_status == "success")
            .count();
        let errors = cat
            .source_errors
            .iter()
            .map(|(id, e)| format!("{id}: {e}"))
            .collect::<Vec<_>>()
            .join("；");
        Ok(format!(
            "{} 個節點，{healthy} 個健康{}",
            cat.mirrors.len(),
            if errors.is_empty() {
                String::new()
            } else {
                format!("（來源錯誤：{errors}）")
            }
        ))
    });
}

/// 探測所有自訂鏡像節點支援的資源類型（原版 `probe_github_mirror`）。
fn start_custom_mirror_probe(this: &mut RimCrowApp, cx: &mut Context<RimCrowApp>) {
    let mirrors = this.state.settings.external_data.github_mirrors.clone();
    if mirrors.is_empty() {
        this.state.status_message = "尚未設定自訂鏡像節點".into();
        cx.notify();
        return;
    }
    let proxy = proxy_of(this);
    run_job(this, "探測自訂鏡像", false, cx, move |job| {
        let client = build_http_client(&proxy, 60).map_err(|e| e.to_string())?;
        let rt = tokio::runtime::Handle::current();
        let mut lines = Vec::new();
        for m in &mirrors {
            job.report(format!("探測自訂鏡像：{}", m.id));
            let line = match rt.block_on(probe_github_mirror(&client, &m.url_template, &m.url_mode))
            {
                Ok(results) => {
                    let ok: Vec<String> = results
                        .into_iter()
                        .filter(|(_, s)| s.status == "supported")
                        .map(|(k, _)| k)
                        .collect();
                    if ok.is_empty() {
                        format!("{} 無可用類型", m.id)
                    } else {
                        format!("{} 支援 {}", m.id, ok.join("/"))
                    }
                }
                Err(e) => format!("{} {e}", m.id),
            };
            lines.push(line);
        }
        Ok(lines.join("；"))
    });
}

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
    let mirror_selection = app.state.settings.external_data.github_mirror_id.clone();
    let dynamic_enabled = app
        .state
        .settings
        .external_data
        .github_dynamic_mirrors_enabled;
    let mp_check = app
        .state
        .settings
        .external_data
        .enable_multiplayer_compatibility_check;
    let catalog = &app.state.mirror_catalog;
    let catalog_summary = if catalog.mirrors.is_empty() {
        "尚無動態鏡像目錄".to_string()
    } else {
        format!(
            "動態節點 {} 個，健康 {} 個",
            catalog.mirrors.len(),
            catalog
                .mirrors
                .iter()
                .filter(|n| n.health_status == "success")
                .count()
        )
    };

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
            ExternalDataKind::ALL.into_iter().fold(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().font_semibold().child("外部資料：")),
                |row, kind| {
                    row.child(
                        Button::new(update_button_id(kind))
                            .small()
                            .label(format!("更新{}", kind.label()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                start_external_update(this, kind, cx);
                            })),
                    )
                },
            )
            .child(
                Button::new("toggle-github-mirror")
                    .small()
                    .label(format!(
                        "GitHub 鏡像: {}",
                        mirror_label(&mirror_selection, &app.state)
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let options = mirror_options(&this.state);
                        let current = this.state.settings.external_data.github_mirror_id.clone();
                        let next = next_mirror_selection(&current, &options);
                        this.state.settings.external_data.github_mirror_id = next;
                        this.state.save_settings();
                        cx.notify();
                    })),
            ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    Button::new("toggle-dynamic-mirrors")
                        .small()
                        .label(format!(
                            "動態鏡像: {}",
                            if dynamic_enabled { "開" } else { "關" }
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let ext = &mut this.state.settings.external_data;
                            ext.github_dynamic_mirrors_enabled = !ext.github_dynamic_mirrors_enabled;
                            this.state.save_settings();
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("toggle-mp-compat")
                        .small()
                        .label(format!(
                            "聯機相容性檢查: {}",
                            if mp_check { "開" } else { "關" }
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let ext = &mut this.state.settings.external_data;
                            ext.enable_multiplayer_compatibility_check =
                                !ext.enable_multiplayer_compatibility_check;
                            this.state.save_settings();
                            this.state.reload_mp_index();
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("refresh-mirror-catalog")
                        .small()
                        .label("刷新動態鏡像目錄")
                        .on_click(cx.listener(|this, _, _, cx| {
                            start_mirror_refresh(this, cx);
                        })),
                )
                .child(
                    Button::new("probe-custom-mirrors")
                        .small()
                        .label("探測自訂鏡像")
                        .on_click(cx.listener(|this, _, _, cx| {
                            start_custom_mirror_probe(this, cx);
                        })),
                )
                .child(div().text_xs().text_color(muted_fg).child(catalog_summary)),
        )
        .child(
            ExternalDataKind::ALL.into_iter().enumerate().fold(
                div().flex().flex_col().gap_1(),
                |col, (idx, kind)| {
                    col.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().w_32().text_xs().child(kind.label()))
                            .children(
                                app.modal_inputs
                                    .external_urls
                                    .get(idx)
                                    .map(|input| div().flex_1().child(Input::new(input).small())),
                            ),
                    )
                },
            )
            .child(
                div().flex().child(
                    Button::new("save-external-urls")
                        .small()
                        .label("儲存下載網址")
                        .on_click(cx.listener(|this, _, _, cx| {
                            for (idx, kind) in ExternalDataKind::ALL.into_iter().enumerate() {
                                if let Some(input) = this.modal_inputs.external_urls.get(idx) {
                                    let value = input.read(cx).value().to_string();
                                    kind.set_url(&mut this.state.settings, &value);
                                }
                            }
                            this.state.save_settings();
                            this.state.status_message = "外部資料下載網址已儲存".into();
                            cx.notify();
                        })),
                ),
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
