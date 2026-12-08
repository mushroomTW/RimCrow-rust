//! 原生工坊瀏覽與遠端來源（GitHub / GitLab / 藍奏雲）視圖（取代內建子瀏覽器）。

use crate::state::shared_runtime;
use crate::views::RimCrowApp;
use gpui::{Context, IntoElement, ParentElement as _, Styled as _, div};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::Input;
use gpui_component::{ActiveTheme as _, Sizable as _, StyledExt as _};
use rimcrow_services::network::{
    ProxyConfig, ProxyMode, build_http_client, parse_git_repo_url, parse_lanzou_url,
};
use rimcrow_services::steam::fetch_published_file_details;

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
}
