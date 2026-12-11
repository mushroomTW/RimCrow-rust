//! 原生工坊瀏覽與遠端來源（GitHub / GitLab / 藍奏雲）視圖（取代內建子瀏覽器）。

use crate::state::installs::{deploy_remote_source, new_remote_source, parse_workshop_ids};
use crate::state::shared_runtime;
use crate::views::RimCrowApp;
use crate::views::tasks::{cancel_job, run_job};
use gpui::{Context, IntoElement, ParentElement as _, Styled as _, div};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::Input;
use gpui_component::{ActiveTheme as _, Sizable as _, StyledExt as _};
use rimcrow_core::RemoteSource;
use rimcrow_services::network::{
    ProxyConfig, ProxyMode, build_http_client, parse_git_repo_url, parse_lanzou_url,
};
use rimcrow_services::steam::{
    fetch_collection_children, fetch_published_file_details, run_steam_worker,
};
use rimcrow_services::steamcmd;

fn extract_workshop_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if !trimmed.is_empty() && trimmed.chars().all(|c| c.is_ascii_digit()) {
        return Some(trimmed.to_string());
    }
    if let Some(pos) = trimmed.find("id=") {
        let digits: String = trimmed[pos + 3..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if !digits.is_empty() {
            return Some(digits);
        }
    }
    None
}

fn query_text(this: &RimCrowApp, cx: &Context<RimCrowApp>) -> String {
    this.modal_inputs
        .workshop_query
        .read(cx)
        .value()
        .trim()
        .to_string()
}

/// 取出輸入中的工坊 ID；已解析過的合集 ID 會展開成其子項目。
fn query_ids(this: &RimCrowApp, cx: &Context<RimCrowApp>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in parse_workshop_ids(&query_text(this, cx)) {
        match &this.state.parsed_collection {
            Some((cid, children)) if *cid == id => {
                for c in children {
                    if !out.contains(c) {
                        out.push(c.clone());
                    }
                }
            }
            _ if !out.contains(&id) => out.push(id),
            _ => {}
        }
    }
    out
}

/// 解析工坊合集，結果記在狀態中，之後對該合集 ID 的下載 / 訂閱會套用到全部子項目。
fn start_collection_parse(this: &mut RimCrowApp, cx: &mut Context<RimCrowApp>) {
    let Some(cid) = parse_workshop_ids(&query_text(this, cx)).into_iter().next() else {
        this.state.status_message = "請輸入合集 ID 或合集網址".into();
        cx.notify();
        return;
    };
    let proxy_cfg = ProxyConfig {
        mode: ProxyMode::from_str_lossy(&this.state.settings.network.proxy_mode),
        custom_url: this.state.settings.network.proxy_url.clone(),
    };
    this.state.status_message = format!("正在解析合集 {cid}...");
    cx.notify();
    cx.spawn(async move |weak_this, cx| {
        let id = cid.clone();
        let res = shared_runtime()
            .spawn(async move {
                let client = build_http_client(&proxy_cfg, 20)?;
                fetch_collection_children(&client, &id).await
            })
            .await;
        let _ = weak_this.update(cx, |app, cx| {
            match res {
                Ok(Ok(children)) if !children.is_empty() => {
                    app.state.workshop_lookup_result = format!(
                        "合集 {cid} 共 {} 個項目：
{}
（之後對此合集 ID 按下載或訂閱，會套用到全部項目）",
                        children.len(),
                        children.join(", ")
                    );
                    app.state.status_message = format!("合集解析完成：{} 個項目", children.len());
                    app.state.parsed_collection = Some((cid, children));
                }
                Ok(Ok(_)) => {
                    app.state.status_message = "合集內沒有可用的工坊項目".into();
                }
                Ok(Err(e)) => app.state.status_message = format!("解析合集失敗：{e}"),
                Err(e) => app.state.status_message = format!("背景任務失敗：{e}"),
            }
            cx.notify();
        });
    })
    .detach();
}

/// SteamCMD 下載：必要時安裝與初始化 SteamCMD，內容目錄連結到模組庫後分批下載，完成後重新掃描。
fn start_steamcmd_download(this: &mut RimCrowApp, cx: &mut Context<RimCrowApp>) {
    let ids = query_ids(this, cx);
    if ids.is_empty() {
        this.state.status_message = "請輸入一個或多個工坊 ID（可用逗號或空白分隔）".into();
        cx.notify();
        return;
    }
    let (Some(cmd_dir), Some(lib_dir)) = (
        this.state.effective_steamcmd_dir(),
        this.state.effective_library_dir(),
    ) else {
        this.state.status_message = "找不到資料目錄，無法使用 SteamCMD".into();
        cx.notify();
        return;
    };
    let proxy_cfg = ProxyConfig {
        mode: ProxyMode::from_str_lossy(&this.state.settings.network.proxy_mode),
        custom_url: this.state.settings.network.proxy_url.clone(),
    };
    run_job(this, "SteamCMD 下載", true, cx, move |job| {
        if !steamcmd::steamcmd_exe(&cmd_dir).is_file() {
            job.report("SteamCMD：正在下載安裝包...");
            let client = build_http_client(&proxy_cfg, 300).map_err(|e| e.to_string())?;
            // 背景阻塞執行緒內以 Handle::block_on 執行非同步下載
            tokio::runtime::Handle::current()
                .block_on(steamcmd::install_steamcmd(&client, &cmd_dir))
                .map_err(|e| format!("安裝 SteamCMD 失敗：{e}"))?;
        }
        if !steamcmd::is_initialized(&cmd_dir) {
            job.report("SteamCMD：正在初始化（首次可能需要幾分鐘）...");
            steamcmd::initialize_steamcmd(&cmd_dir, &job.cancel)
                .map_err(|e| format!("SteamCMD 初始化失敗：{e}"))?;
        }
        steamcmd::ensure_content_link(&cmd_dir, &lib_dir)
            .map_err(|e| format!("無法把 SteamCMD 內容目錄連結到模組庫：{e}"))?;
        job.report(format!("SteamCMD：下載中 (0/{})", ids.len()));
        let progress_job = job.clone();
        let report =
            steamcmd::download_workshop_items(&cmd_dir, &ids, &job.cancel, |done, total| {
                progress_job.report(format!("SteamCMD：下載中 ({done}/{total})"));
            })
            .map_err(|e| e.to_string())?;
        if report.cancelled {
            return Err(format!("已取消（完成 {} 項）", report.completed.len()));
        }
        if report.failed.is_empty() {
            Ok(format!("全部下載完成 ({})", report.completed.len()))
        } else {
            let mut failed = report
                .failed
                .iter()
                .take(5)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            if report.failed.len() > 5 {
                failed.push_str(" ...");
            }
            Err(format!(
                "完成 {}/{}，失敗項：{failed}",
                report.completed.len(),
                ids.len()
            ))
        }
    });
}

/// 透過 Steamworks worker 對 Steam 用戶端送出訂閱 / 取消訂閱 / 下載請求。
fn start_steam_action(this: &mut RimCrowApp, action: &'static str, cx: &mut Context<RimCrowApp>) {
    let ids = query_ids(this, cx);
    if ids.is_empty() {
        this.state.status_message = "請輸入一個或多個工坊 ID（可用逗號或空白分隔）".into();
        cx.notify();
        return;
    }
    let label = match action {
        "subscribe" => "Steam 訂閱",
        "unsubscribe" => "Steam 取消訂閱",
        _ => "Steam 下載請求",
    };
    run_job(this, label, false, cx, move |job| {
        job.report(format!(
            "{label}：正在呼叫 Steam 用戶端（{} 項）...",
            ids.len()
        ));
        let out = run_steam_worker(action, &ids).map_err(|e| e.to_string())?;
        let failed = out
            .lines()
            .filter_map(|l| l.strip_prefix("RESULT: "))
            .filter_map(|l| l.split("failed=").nth(1))
            .filter_map(|n| n.trim().parse::<usize>().ok())
            .sum::<usize>();
        if failed > 0 {
            Err(format!("{failed} 項被 Steam 拒絕"))
        } else {
            Ok(format!("已送出 {} 項，Steam 用戶端會在背景處理", ids.len()))
        }
    });
}

/// 訂閱並部署 Git 倉庫或 zip 直連（install_type: source / release / zip）。
fn start_remote_subscribe(
    this: &mut RimCrowApp,
    install_type: &'static str,
    cx: &mut Context<RimCrowApp>,
) {
    let url = query_text(this, cx);
    let subpath = this
        .modal_inputs
        .remote_subpath
        .read(cx)
        .value()
        .trim()
        .to_string();
    let mut source = match new_remote_source(&url, install_type, &subpath) {
        Ok(s) => s,
        Err(e) => {
            this.state.status_message = e;
            cx.notify();
            return;
        }
    };
    // 既有訂閱保留部署目錄與已安裝資訊，只更新安裝方式與內部路徑
    if let Some(old) = this
        .state
        .remote_sources
        .iter()
        .find(|r| r.repo_url == source.repo_url)
    {
        let mut merged = old.clone();
        merged.install_type = source.install_type.clone();
        merged.install_options = source.install_options.clone();
        source = merged;
    }
    start_remote_deploy(this, source, true, cx);
}

fn start_remote_deploy(
    this: &mut RimCrowApp,
    source: RemoteSource,
    force: bool,
    cx: &mut Context<RimCrowApp>,
) {
    let input = match this.state.remote_deploy_input(source) {
        Ok(i) => i,
        Err(e) => {
            this.state.status_message = e;
            cx.notify();
            return;
        }
    };
    run_job(this, "遠端模組部署", true, cx, move |job| {
        deploy_remote_source(input, force, &|m| job.report(m))
    });
}

/// 依序檢查並更新全部遠端來源（版本未變者略過）。
fn start_remote_update_all(this: &mut RimCrowApp, cx: &mut Context<RimCrowApp>) {
    let inputs: Result<Vec<_>, String> = this
        .state
        .remote_sources
        .iter()
        .filter(|s| s.install_type != "zip")
        .map(|s| this.state.remote_deploy_input(s.clone()))
        .collect();
    let inputs = match inputs {
        Ok(i) if !i.is_empty() => i,
        Ok(_) => {
            this.state.status_message = "沒有可檢查更新的 Git 訂閱".into();
            cx.notify();
            return;
        }
        Err(e) => {
            this.state.status_message = e;
            cx.notify();
            return;
        }
    };
    run_job(this, "Git 訂閱更新", true, cx, move |job| {
        let total = inputs.len();
        let mut lines = Vec::new();
        for (i, input) in inputs.into_iter().enumerate() {
            if job.cancel.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            let name = input.source.repo_name.clone();
            job.report(format!("Git 訂閱更新 ({}/{total})：{name}", i + 1));
            match deploy_remote_source(input, false, &|m| job.report(m)) {
                Ok(m) => lines.push(m),
                Err(e) => lines.push(format!("{name} 失敗：{e}")),
            }
        }
        Ok(lines.join("；"))
    });
}

pub fn render_workshop_view(app: &RimCrowApp, cx: &mut Context<RimCrowApp>) -> impl IntoElement {
    let border = cx.theme().border;
    let muted_fg = cx.theme().muted_foreground;
    div()
        .flex()
        .flex_col()
        .flex_1()
        .p_3()
        .gap_3()
        .child(
            div()
                .text_base()
                .font_semibold()
                .child("Steam 創意工坊與遠端來源（ADR-003 原生整合）"),
        )
        .child(
            div().text_sm().text_color(muted_fg).child(
                "採用原生工坊檢視搭配系統預設瀏覽器與 Steam URI，無須依賴 WebView2 子視窗。",
            ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().child(Input::new(&app.modal_inputs.workshop_query).small()))
                .child(
                    Button::new("lookup-workshop-or-remote")
                        .small()
                        .primary()
                        .label("查詢工坊 / 解析遠端網址")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let query = this
                                .modal_inputs
                                .workshop_query
                                .read(cx)
                                .value()
                                .trim()
                                .to_string();
                            if query.is_empty() {
                                this.state.status_message = "請輸入工坊 ID 或遠端網址".into();
                                cx.notify();
                                return;
                            }
                            if let Some(repo) = parse_git_repo_url(&query) {
                                this.state.workshop_lookup_result = format!(
                                    "Git 倉庫 ({:?})：{}/{}\n標準網址：{}",
                                    repo.provider, repo.owner, repo.repo_name, repo.canonical_url
                                );
                                this.state.status_message = "已解析 Git 遠端來源".into();
                                cx.notify();
                                return;
                            }
                            if let Some(lz) = parse_lanzou_url(&query) {
                                this.state.workshop_lookup_result = format!(
                                    "藍奏雲分享連結（代碼：{}）：{}",
                                    lz.share_id, lz.canonical_url
                                );
                                this.state.status_message = "已解析藍奏雲來源".into();
                                cx.notify();
                                return;
                            }
                            let Some(wid) = extract_workshop_id(&query) else {
                                this.state.workshop_lookup_result =
                                    "無法識別為工坊 ID、GitHub/GitLab/GitGud 或藍奏雲網址".into();
                                cx.notify();
                                return;
                            };
                            let proxy_cfg = ProxyConfig {
                                mode: ProxyMode::from_str_lossy(
                                    &this.state.settings.network.proxy_mode,
                                ),
                                custom_url: this.state.settings.network.proxy_url.clone(),
                            };
                            this.state.status_message = format!("正在查詢工坊項目 {wid}...");
                            cx.notify();
                            cx.spawn(async move |weak_this, cx| {
                                let res = shared_runtime()
                                    .spawn(async move {
                                        let client = build_http_client(&proxy_cfg, 15)?;
                                        fetch_published_file_details(&client, &[wid]).await
                                    })
                                    .await;
                                let _ = weak_this.update(cx, |app, cx| {
                                    match res {
                                        Ok(Ok(items)) => {
                                            if let Some(item) = items.first() {
                                                app.state.workshop_lookup_result = format!(
                                                    "工坊 ID：{}\n標題：{}\n作者 ID：{}\n訂閱數：{}\n大小：{} bytes",
                                                    item.publishedfileid,
                                                    item.title,
                                                    item.creator,
                                                    item.subscriptions,
                                                    item.file_size
                                                );
                                                app.state.status_message = "工坊查詢完成".into();
                                            } else {
                                                app.state.workshop_lookup_result =
                                                    "未查得該工坊項目資料".into();
                                                app.state.status_message = "工坊查無結果".into();
                                            }
                                        }
                                        Ok(Err(e)) => {
                                            app.state.workshop_lookup_result = format!("查詢失敗: {e}");
                                            app.state.status_message = "工坊查詢失敗".into();
                                        }
                                        Err(e) => {
                                            app.state.workshop_lookup_result =
                                                format!("背景任務失敗: {e}");
                                        }
                                    }
                                    cx.notify();
                                });
                            })
                            .detach();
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
                .child(if app.state.workshop_lookup_result.is_empty() {
                    "尚未查詢工坊或遠端來源。".to_string()
                } else {
                    app.state.workshop_lookup_result.clone()
                }),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .child(
                    Button::new("parse-collection")
                        .small()
                        .label("解析合集")
                        .on_click(cx.listener(|this, _, _, cx| {
                            start_collection_parse(this, cx);
                        })),
                )
                .child(
                    Button::new("steamcmd-download")
                        .small()
                        .label("以 SteamCMD 下載到模組庫")
                        .on_click(cx.listener(|this, _, _, cx| {
                            start_steamcmd_download(this, cx);
                        })),
                )
                .child(
                    Button::new("steam-subscribe")
                        .small()
                        .label("Steam 訂閱")
                        .on_click(cx.listener(|this, _, _, cx| {
                            start_steam_action(this, "subscribe", cx);
                        })),
                )
                .child(
                    Button::new("steam-unsubscribe")
                        .small()
                        .label("Steam 取消訂閱")
                        .on_click(cx.listener(|this, _, _, cx| {
                            start_steam_action(this, "unsubscribe", cx);
                        })),
                )
                .child(
                    Button::new("steam-download")
                        .small()
                        .label("請 Steam 重新下載")
                        .on_click(cx.listener(|this, _, _, cx| {
                            start_steam_action(this, "download", cx);
                        })),
                )
                .child(
                    Button::new("cancel-background-task")
                        .small()
                        .label("取消背景任務")
                        .on_click(cx.listener(|this, _, _, cx| {
                            cancel_job(this);
                            cx.notify();
                        })),
                ),
        )
        .child(
            div()
                .flex()
                .gap_2()
                .child(
                    Button::new("open-steam-workshop")
                        .small()
                        .label("在瀏覽器開啟 RimWorld 工坊")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.open_target_externally(
                                "https://steamcommunity.com/app/294100/workshop/",
                            );
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("open-steam-client")
                        .small()
                        .label("喚醒 Steam 客戶端")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.open_target_externally("steam://open/main");
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("open-rimcrow-github")
                        .small()
                        .label("開啟 RimCrow 上游倉庫")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state
                                .open_target_externally("https://github.com/Inky-Feather/RimCrow");
                            cx.notify();
                        })),
                ),
        )
        .child(render_remote_sources(app, cx))
}

/// Git 倉庫 / zip 直連訂閱區塊：新增訂閱、檢查更新、重新部署與移除。
fn render_remote_sources(app: &RimCrowApp, cx: &mut Context<RimCrowApp>) -> impl IntoElement {
    let border = cx.theme().border;
    let muted_fg = cx.theme().muted_foreground;
    let mut list = div().flex().flex_col().gap_1();
    if app.state.remote_sources.is_empty() {
        list = list.child(
            div()
                .text_xs()
                .text_color(muted_fg)
                .child("尚無 Git / zip 訂閱。"),
        );
    }
    for (ix, src) in app.state.remote_sources.iter().enumerate() {
        let version = src
            .installed_version
            .clone()
            .unwrap_or_else(|| "未部署".into());
        let label = format!(
            "{}（{}）{} · {}",
            src.repo_name,
            src.install_type,
            if src.target_branch.is_empty() {
                String::new()
            } else {
                format!(" [{}]", src.target_branch)
            },
            version
        );
        let redeploy = src.clone();
        let url = src.repo_url.clone();
        list = list.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().text_xs().child(label))
                .child(
                    Button::new(("remote-redeploy", ix))
                        .xsmall()
                        .label("重新部署")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            start_remote_deploy(this, redeploy.clone(), true, cx);
                        })),
                )
                .child(
                    Button::new(("remote-remove", ix))
                        .xsmall()
                        .label("移除訂閱")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(db) = &this.state.db {
                                let _ = db.delete_remote_source(&url);
                            }
                            this.state.reload_remote_sources();
                            this.state.status_message = "已移除訂閱（模組檔案保留在模組庫）".into();
                            cx.notify();
                        })),
                ),
        );
    }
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
                .text_sm()
                .font_semibold()
                .child("Git 倉庫 / zip 直連模組"),
        )
        .child(
            div()
                .text_xs()
                .text_color(muted_fg)
                .child("在上方輸入框填入倉庫或 zip 網址；模組會部署到模組庫並在掃描後連結到遊戲。"),
        )
        .child(Input::new(&app.modal_inputs.remote_subpath).small())
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .child(
                    Button::new("remote-subscribe-source")
                        .small()
                        .label("訂閱原始碼（預設分支）")
                        .on_click(cx.listener(|this, _, _, cx| {
                            start_remote_subscribe(this, "source", cx);
                        })),
                )
                .child(
                    Button::new("remote-subscribe-release")
                        .small()
                        .label("訂閱發行版")
                        .on_click(cx.listener(|this, _, _, cx| {
                            start_remote_subscribe(this, "release", cx);
                        })),
                )
                .child(
                    Button::new("remote-install-zip")
                        .small()
                        .label("安裝 zip 直連")
                        .on_click(cx.listener(|this, _, _, cx| {
                            start_remote_subscribe(this, "zip", cx);
                        })),
                )
                .child(
                    Button::new("remote-update-all")
                        .small()
                        .label("檢查並更新全部")
                        .on_click(cx.listener(|this, _, _, cx| {
                            start_remote_update_all(this, cx);
                        })),
                ),
        )
        .child(list)
}
