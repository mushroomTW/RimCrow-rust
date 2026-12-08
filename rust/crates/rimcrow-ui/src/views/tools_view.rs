//! 全文搜尋、貼圖優化分析、殘留檢測與推薦清單匯出視圖。

use crate::views::RimCrowApp;
use gpui::{Context, IntoElement, ParentElement as _, Styled as _, div};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::Input;
use gpui_component::{ActiveTheme as _, Sizable as _, StyledExt as _};
use rimcrow_services::export::ExportFormat;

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
