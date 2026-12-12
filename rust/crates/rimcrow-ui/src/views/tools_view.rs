//! 全文搜尋、貼圖優化分析、殘留檢測與推薦清單匯出視圖。

use crate::views::RimCrowApp;
use crate::views::ai_jobs::start_alias_generation;
use crate::views::tasks::{cancel_job, run_job};
use gpui::{Context, IntoElement, ParentElement as _, Styled as _, div};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::Input;
use gpui_component::{ActiveTheme as _, Sizable as _, StyledExt as _};
use rimcrow_core::package_tokens::normalize_package_id;
use rimcrow_core::path_utils::{TargetOs, resolve_rimworld_layout};
use rimcrow_services::export::ExportFormat;
use rimcrow_services::network::{ProxyConfig, ProxyMode, build_http_client};
use rimcrow_services::texture_opt::{
    TextureOptions, TextureOutputFormat, clean_generated, install_todds, optimize_mods, todds_exe,
};
use std::path::PathBuf;

/// 啟用中且不在遊戲本體 Data 目錄內的模組路徑（不改動官方內容）。
fn texture_targets(this: &RimCrowApp) -> Vec<PathBuf> {
    let official = this
        .state
        .current_profile()
        .map(|p| {
            resolve_rimworld_layout(&p.game_install_path, TargetOs::current()).official_data_root
        })
        .unwrap_or_default()
        .to_lowercase();
    this.state
        .active_ids
        .iter()
        .filter_map(|id| this.state.assets_by_id.get(&normalize_package_id(id)))
        .filter(|a| official.is_empty() || !a.path.to_lowercase().starts_with(&official))
        .map(|a| PathBuf::from(&a.path))
        .collect()
}

/// 產生貼圖：必要時先下載 todds，再對啟用中的模組批次轉檔。
fn start_texture_optimize(
    this: &mut RimCrowApp,
    format: TextureOutputFormat,
    cx: &mut Context<RimCrowApp>,
) {
    let targets = texture_targets(this);
    let Some(tools_dir) = this.state.paths.as_ref().map(|p| p.data_dir.join("tools")) else {
        this.state.status_message = "找不到資料目錄".into();
        cx.notify();
        return;
    };
    if targets.is_empty() {
        this.state.status_message = "沒有可處理的啟用模組".into();
        cx.notify();
        return;
    }
    let proxy = ProxyConfig {
        mode: ProxyMode::from_str_lossy(&this.state.settings.network.proxy_mode),
        custom_url: this.state.settings.network.proxy_url.clone(),
    };
    run_job(this, "貼圖產生", false, cx, move |job| {
        let mut exe = todds_exe(&tools_dir);
        if !exe.is_file() {
            job.report("貼圖產生：正在下載 todds...");
            let client = build_http_client(&proxy, 300).map_err(|e| e.to_string())?;
            exe = tokio::runtime::Handle::current()
                .block_on(install_todds(&client, &tools_dir))
                .map_err(|e| format!("下載 todds 失敗：{e}"))?;
        }
        let opts = TextureOptions {
            format,
            overwrite_existing: false,
            generate_mipmaps: true,
            max_size: 0,
        };
        let report = optimize_mods(&exe, &targets, &opts, &job.cancel, &mut |m| job.report(m))
            .map_err(|e| e.to_string())?;
        if report.failed.is_empty() {
            Ok(format!("產生 {} 張貼圖", report.generated))
        } else {
            Err(format!(
                "產生 {} 張，{} 張失敗",
                report.generated,
                report.failed.len()
            ))
        }
    });
}

pub fn render_tools_view(app: &RimCrowApp, cx: &mut Context<RimCrowApp>) -> impl IntoElement {
    let border = cx.theme().border;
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
                .child(
                    Button::new("scan-textures")
                        .small()
                        .primary()
                        .label("掃描貼圖與殘留設定")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.scan_textures_and_residue();
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .flex_1()
                        .child(Input::new(&app.modal_inputs.text_search).small()),
                )
                .child(
                    Button::new("search-defname")
                        .small()
                        .label("全文搜尋")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let pat = this.modal_inputs.text_search.read(cx).value().to_string();
                            if !pat.trim().is_empty() {
                                this.state.run_text_search(pat.trim());
                                cx.notify();
                            }
                        })),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(div().font_semibold().child("貼圖最佳化（啟用中的模組）："))
                .child(
                    Button::new("tex-gen-dds")
                        .small()
                        .label("產生 DDS")
                        .on_click(cx.listener(|this, _, _, cx| {
                            start_texture_optimize(this, TextureOutputFormat::Dds, cx);
                        })),
                )
                .child(
                    Button::new("tex-gen-zstd")
                        .small()
                        .label("產生 ZSTD")
                        .on_click(cx.listener(|this, _, _, cx| {
                            start_texture_optimize(this, TextureOutputFormat::Zstd, cx);
                        })),
                )
                .child(
                    Button::new("tex-clean")
                        .small()
                        .label("清除產生的貼圖")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let targets = texture_targets(this);
                            let n = clean_generated(&targets, None);
                            this.state.status_message = format!("已清除 {n} 個產生的貼圖檔");
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("tex-cancel")
                        .small()
                        .label("取消")
                        .on_click(cx.listener(|this, _, _, cx| {
                            cancel_job(this);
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
                .child(div().font_semibold().child("AI 與介面翻譯："))
                .child(
                    Button::new("ai-alias-gen")
                        .small()
                        .label("AI 產生別名（啟用中、尚無別名）")
                        .on_click(cx.listener(|this, _, _, cx| {
                            start_alias_generation(this, cx);
                        })),
                )
                .child(
                    Button::new("locale-export")
                        .small()
                        .label("匯出介面翻譯工作檔")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.status_message = match this.state.locales.export_workfile() {
                                Ok(p) => format!("翻譯工作檔已匯出：{}", p.display()),
                                Err(e) => format!("匯出翻譯工作檔失敗：{e}"),
                            };
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("locale-import")
                        .small()
                        .label("匯入介面翻譯工作檔")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.status_message = match this.state.locales.import_workfile() {
                                Ok(n) => format!("已匯入 {n} 條介面翻譯"),
                                Err(e) => format!("匯入翻譯工作檔失敗：{e}"),
                            };
                            cx.notify();
                        })),
                ),
        )
        .child(
            div()
                .flex()
                .gap_2()
                .child(div().font_semibold().child("推薦清單匯出："))
                .child(
                    Button::new("exp-txt")
                        .small()
                        .label("TXT")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.export_recommendations(ExportFormat::Txt);
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("exp-md")
                        .small()
                        .label("Markdown")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.export_recommendations(ExportFormat::Markdown);
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("exp-docx")
                        .small()
                        .label("DOCX")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.export_recommendations(ExportFormat::Docx);
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("exp-pdf")
                        .small()
                        .label("PDF")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.export_recommendations(ExportFormat::Pdf);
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
                .child(format!(
                    "貼圖統計：{} 個含貼圖模組 | 殘留設定檔：{} 筆 | 全文搜尋命中：{} 筆",
                    app.state.texture_summaries.len(),
                    app.state.orphaned_configs.len(),
                    app.state.search_hits.len()
                )),
        )
        .children(app.state.search_hits.iter().take(12).map(|h| {
            div().text_xs().child(format!(
                "{}:{}  {}",
                h.file_path.display(),
                h.line_number,
                h.line_text
            ))
        }))
}
