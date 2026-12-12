//! 全文搜尋、貼圖優化分析、殘留檢測與推薦清單匯出視圖。

use crate::state::shared_runtime;
use crate::views::RimCrowApp;
use crate::views::ai_jobs::start_alias_generation;
use crate::views::tasks::{cancel_job, run_job};
use gpui::prelude::FluentBuilder as _;
use gpui::{Context, IntoElement, ParentElement as _, Styled as _, div};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::Input;
use gpui_component::{ActiveTheme as _, Sizable as _, StyledExt as _};
use rimcrow_core::package_tokens::normalize_package_id;
use rimcrow_core::path_utils::{TargetOs, resolve_rimworld_layout};
use rimcrow_services::export::ExportFormat;
use rimcrow_services::network::{ProxyConfig, ProxyMode, build_http_client};
use rimcrow_services::texture_opt::{
    SCALE_STEP_SEQUENCE, TextureExclusions, TextureOptions, TextureOutputFormat,
    TextureProcessMode, TextureResultRecord, analyze_mods, clean_generated, current_time_ms,
    install_todds, optimize_mods, todds_exe, write_result_record,
};
use std::path::PathBuf;

/// 啟用中且不在遊戲本體 Data 目錄內的模組 (packageId, 路徑)（不改動官方內容）。
fn texture_targets(this: &RimCrowApp) -> Vec<(String, PathBuf)> {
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
        .map(|a| (normalize_package_id(&a.package_id), PathBuf::from(&a.path)))
        .collect()
}

/// 產生貼圖：必要時先下載 todds，再依設定的縮放與排除清單批次轉檔，並寫入結果紀錄。
fn start_texture_optimize(
    this: &mut RimCrowApp,
    format: TextureOutputFormat,
    cx: &mut Context<RimCrowApp>,
) {
    let targets = texture_targets(this);
    let (Some(tools_dir), Some(excl_path), Some(results_dir)) = (
        this.state.paths.as_ref().map(|p| p.data_dir.join("tools")),
        this.state.texture_exclusions_path(),
        this.state.texture_results_dir(),
    ) else {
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
    let opts = this.state.texture_options(format);
    run_job(this, "貼圖產生", false, cx, move |job| {
        let started = current_time_ms();
        let mut exe = todds_exe(&tools_dir);
        if !exe.is_file() {
            job.report("貼圖產生：正在下載 todds...");
            let client = build_http_client(&proxy, 300).map_err(|e| e.to_string())?;
            exe = tokio::runtime::Handle::current()
                .block_on(install_todds(&client, &tools_dir))
                .map_err(|e| format!("下載 todds 失敗：{e}"))?;
        }
        let excl = TextureExclusions::load(&excl_path);
        let report = optimize_mods(&exe, &targets, &opts, &excl, &job.cancel, &mut |m| {
            job.report(m)
        })
        .map_err(|e| e.to_string())?;
        let record =
            TextureResultRecord::from_report("optimize", started, &targets, &opts, &report);
        let _ = write_result_record(&results_dir, &record);
        let msg = format!(
            "產生 {} 張（縮放 {}），略過 {}，排除 {}",
            report.generated, report.scaled, report.skipped, report.excluded
        );
        if report.failed.is_empty() {
            Ok(msg)
        } else {
            Err(format!("{msg}，{} 張失敗", report.failed.len()))
        }
    });
}

/// 分析貼圖（只讀）：統計各模組原圖、輸出、待處理、縮放與顯存估計。
fn start_texture_analysis(this: &mut RimCrowApp, cx: &mut Context<RimCrowApp>) {
    let targets = texture_targets(this);
    let Some(excl_path) = this.state.texture_exclusions_path() else {
        return;
    };
    let opts = this.state.texture_options(TextureOutputFormat::Dds);
    this.state.status_message = "貼圖分析中...".into();
    cx.notify();
    cx.spawn(async move |weak_this, cx| {
        let res = shared_runtime()
            .spawn_blocking(move || {
                let excl = TextureExclusions::load(&excl_path);
                let mut stats = analyze_mods(&targets, &opts, &excl);
                stats.sort_by_key(|a| std::cmp::Reverse(a.source_vram_est));
                stats
            })
            .await;
        let _ = weak_this.update(cx, |app, cx| {
            match res {
                Ok(stats) => {
                    let pending: usize = stats.iter().map(|s| s.pending_count).sum();
                    app.state.status_message =
                        format!("貼圖分析完成：{} 個模組，待處理 {pending} 張", stats.len());
                    app.state.texture_analysis = stats;
                }
                Err(e) => app.state.status_message = format!("貼圖分析失敗：{e}"),
            }
            cx.notify();
        });
    })
    .detach();
}

fn mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_048_576.0)
}

/// 貼圖設定列：處理模式、縮放、縮放下限、略過範圍外原圖、Mipmap。
fn render_texture_settings(app: &RimCrowApp, cx: &mut Context<RimCrowApp>) -> impl IntoElement {
    let t = &app.state.settings.texture;
    let mode = TextureProcessMode::from_str_lossy(&t.process_mode);
    let scale = TextureOptions::normalize_scale(t.scale_percent)
        .map_or("不縮放".to_string(), |p| format!("{p}%"));
    let on_off = |b: bool| if b { "開" } else { "關" };
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(div().text_sm().child("貼圖設定："))
        .child(
            Button::new("tex-mode")
                .xsmall()
                .label(format!("模式: {}", mode.label()))
                .on_click(cx.listener(|this, _, _, cx| {
                    let t = &mut this.state.settings.texture;
                    let cur = TextureProcessMode::from_str_lossy(&t.process_mode);
                    let all = TextureProcessMode::ALL;
                    let pos = all.iter().position(|m| *m == cur).unwrap_or(0);
                    t.process_mode = all[(pos + 1) % all.len()].as_str().into();
                    this.state.save_settings();
                    cx.notify();
                })),
        )
        .child(
            Button::new("tex-scale")
                .xsmall()
                .label(format!("縮放: {scale}"))
                .on_click(cx.listener(|this, _, _, cx| {
                    let t = &mut this.state.settings.texture;
                    // 依序：20 → … → 80 → 不縮放（100）→ 20
                    let mut options: Vec<u8> = SCALE_STEP_SEQUENCE.to_vec();
                    options.push(100);
                    let pos = options.iter().position(|p| *p == t.scale_percent);
                    t.scale_percent = options[pos.map_or(0, |i| (i + 1) % options.len())];
                    this.state.save_settings();
                    cx.notify();
                })),
        )
        .child(
            Button::new("tex-min-out")
                .xsmall()
                .label(format!("縮放後最短邊 ≥ {}", t.min_output_size))
                .on_click(cx.listener(|this, _, _, cx| {
                    let t = &mut this.state.settings.texture;
                    let options = [64u32, 128, 256, 512];
                    let pos = options.iter().position(|v| *v == t.min_output_size);
                    t.min_output_size = options[pos.map_or(1, |i| (i + 1) % options.len())];
                    this.state.save_settings();
                    cx.notify();
                })),
        )
        .child(
            Button::new("tex-skip-range")
                .xsmall()
                .label(format!(
                    "原圖 <{} 或 >{} 不縮放: {}",
                    t.min_dimension,
                    t.max_source_dimension,
                    on_off(t.skip_small_textures)
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    let t = &mut this.state.settings.texture;
                    t.skip_small_textures = !t.skip_small_textures;
                    this.state.save_settings();
                    cx.notify();
                })),
        )
        .child(
            Button::new("tex-mipmaps")
                .xsmall()
                .label(format!("Mipmap: {}", on_off(t.generate_mipmaps)))
                .on_click(cx.listener(|this, _, _, cx| {
                    let t = &mut this.state.settings.texture;
                    t.generate_mipmaps = !t.generate_mipmaps;
                    this.state.save_settings();
                    cx.notify();
                })),
        )
}

/// 分析結果（含模組排除切換）與最近的結果紀錄（含失敗檔案排除）。
fn render_texture_reports(app: &RimCrowApp, cx: &mut Context<RimCrowApp>) -> impl IntoElement {
    let name_of = |pid: &str| {
        app.state
            .display_name(pid)
            .unwrap_or_else(|| pid.to_string())
    };
    let analysis = app.state.texture_analysis.iter().take(30).enumerate().map(|(i, s)| {
        let pid = s.package_id.clone();
        let mod_path = s.mod_dir.to_string_lossy().into_owned();
        let excluded = s.mod_excluded;
        div()
            .flex()
            .items_center()
            .gap_2()
            .text_xs()
            .child(
                Button::new(("tex-excl-mod", i))
                    .xsmall()
                    .label(if excluded { "取消排除" } else { "排除模組" })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state
                            .set_texture_exclusion(&pid, &mod_path, None, !excluded);
                        cx.notify();
                    })),
            )
            .child(format!(
                "{}{} | 原圖 {} 張 {} | 已有輸出 {} | 待處理 {}（縮放 {}）| 排除 {} | 無法讀取 {} | 顯存估計 {} → {}",
                if excluded { "［已排除］" } else { "" },
                name_of(&s.package_id),
                s.source_count,
                mb(s.source_bytes),
                s.output_count,
                s.pending_count,
                s.scaled_count,
                s.excluded_count,
                s.unreadable_count,
                mb(s.source_vram_est),
                mb(s.output_vram_est),
            ))
    });
    let history = app.state.texture_history.iter().map(|r| {
        let mins = (current_time_ms() - r.created_at).max(0) / 60_000;
        let when = match mins {
            0 => "剛剛".to_string(),
            m if m < 60 => format!("{m} 分鐘前"),
            m if m < 1440 => format!("{} 小時前", m / 60),
            m => format!("{} 天前", m / 1440),
        };
        div().text_xs().child(format!(
            "{when} {}（{}）：產生 {}，縮放 {}，略過 {}，排除 {}，失敗 {}",
            r.action,
            r.summary.output_format,
            r.summary.optimized,
            r.summary.scaled_count,
            r.summary.skipped,
            r.summary.excluded,
            r.failed_count
        ))
    });
    let failed = app
        .state
        .texture_history
        .first()
        .map(|r| r.failed_items.iter().take(10).cloned().collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(i, item)| {
            let (mp, rp) = (item.mod_path.clone(), item.rel_path.clone());
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .child(
                    Button::new(("tex-excl-file", i))
                        .xsmall()
                        .label("排除此檔")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.state.set_texture_exclusion("", &mp, Some(&rp), true);
                            cx.notify();
                        })),
                )
                .child(format!("{}：{}", item.rel_path, item.error))
        });
    div().flex().flex_col().gap_1().children(analysis).when(
        !app.state.texture_history.is_empty(),
        |d| {
            d.child(div().text_sm().font_semibold().child("最近的貼圖任務："))
                .children(history)
                .children(failed)
        },
    )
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
                    Button::new("tex-analyze")
                        .small()
                        .label("分析貼圖")
                        .on_click(cx.listener(|this, _, _, cx| {
                            start_texture_analysis(this, cx);
                        })),
                )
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
                            let targets: Vec<PathBuf> =
                                texture_targets(this).into_iter().map(|(_, d)| d).collect();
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
        .child(render_texture_settings(app, cx))
        .child(render_texture_reports(app, cx))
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
