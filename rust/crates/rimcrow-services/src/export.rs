//! 推薦 Mod 清單匯出器（TXT / Markdown / DOCX / PDF，對齊 `mgr_recommendation_export.py`）。

use crate::ServiceError;
use docx_rs::{Docx, Paragraph, Run, RunFonts, Style, StyleType};
use krilla::geom::Point;
use krilla::page::PageSettings;
use krilla::text::{Font, TextDirection};
use krilla::{Data, Document as KrillaDocument};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::sync::LazyLock;

static EXISTING_MD_ESCAPE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\\+([\\`*_{}\[\]()#+\-.!|>])"#).expect("valid existing md escape regex")
});
static MD_ESCAPE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"([\\`*_{}\[\]()#+\-.!|>])"#).expect("valid md escape regex"));

/// 推薦清單匯出格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    Txt,
    Markdown,
    Docx,
    Pdf,
}

/// 匯出用的單筆 Mod 摘要項目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportModItem {
    pub sequence: usize,
    pub package_id: String,
    pub display_name: String,
    pub authors: Vec<String>,
    pub supported_versions: Vec<String>,
    pub description: String,
    pub url: Option<String>,
    pub tags: Vec<String>,
}

/// 兩階段 Markdown 跳脫（避免雙重跳脫）。
pub fn escape_markdown_text(input: &str) -> String {
    let stripped = EXISTING_MD_ESCAPE_RE.replace_all(input, "$1");
    MD_ESCAPE_RE.replace_all(&stripped, "\\$1").into_owned()
}

/// 跨平台檔案名稱安全化（最多 96 字元、避開 Windows 保留名稱）。
pub fn sanitize_filename(name: &str) -> String {
    let replaced: String = name
        .trim()
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = replaced.trim_matches('.').trim();
    let base = if trimmed.is_empty() {
        "RimCrow_Export"
    } else {
        trimmed
    };
    let clipped: String = base.chars().take(96).collect();
    match clipped.to_ascii_lowercase().as_str() {
        "con" | "prn" | "aux" | "nul" | "com1" | "com2" | "com3" | "com4" | "com5" | "com6"
        | "com7" | "com8" | "com9" | "lpt1" | "lpt2" | "lpt3" | "lpt4" | "lpt5" | "lpt6"
        | "lpt7" | "lpt8" | "lpt9" => format!("_{clipped}"),
        _ => clipped,
    }
}

fn platform_cjk_font_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "Microsoft YaHei"
    } else if cfg!(target_os = "macos") {
        "PingFang SC"
    } else {
        "Noto Sans CJK SC"
    }
}

/// 依作業系統尋找可用於 PDF 嵌入的 CJK / 系統字型位元組。
fn load_system_cjk_font_bytes() -> Option<Vec<u8>> {
    let candidates: &[&str] = if cfg!(target_os = "windows") {
        &[
            "C:/Windows/Fonts/msyh.ttc",
            "C:/Windows/Fonts/msyh.ttf",
            "C:/Windows/Fonts/simhei.ttf",
            "C:/Windows/Fonts/arial.ttf",
        ]
    } else if cfg!(target_os = "macos") {
        &[
            "/System/Library/Fonts/PingFang.ttc",
            "/System/Library/Fonts/STHeiti Light.ttc",
            "/System/Library/Fonts/Helvetica.ttc",
        ]
    } else {
        &[
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ]
    };

    candidates.iter().find_map(|p| fs::read(p).ok())
}

/// 依近似顯示寬度折行（ASCII 計 1 單位，CJK/寬字元計 2 單位）。
fn wrap_pdf_lines(text: &str, max_units: usize) -> Vec<String> {
    let limit = max_units.max(8);
    let mut lines = Vec::new();
    for raw_line in text.lines() {
        let trimmed = raw_line.trim_end();
        if trimmed.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut current = String::new();
        let mut units = 0usize;
        for ch in trimmed.chars() {
            let w = if ch.is_ascii() { 1 } else { 2 };
            if units + w > limit && !current.is_empty() {
                lines.push(std::mem::take(&mut current));
                units = 0;
            }
            current.push(ch);
            units += w;
        }
        if !current.is_empty() {
            lines.push(current);
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// 匯出為純文字 / Markdown / DOCX / PDF 至目標路徑。
pub fn export_recommendation_list(
    title: &str,
    items: &[ExportModItem],
    format: ExportFormat,
    dest_path: &Path,
) -> Result<(), ServiceError> {
    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent)?;
    }

    match format {
        ExportFormat::Txt => {
            let mut out = format!("{title}\n{}\n\n", "=".repeat(title.chars().count().max(10)));
            for item in items {
                out.push_str(&format!(
                    "{:03}. {}\n作者：{}\n版本：{}\n",
                    item.sequence,
                    item.display_name,
                    item.authors.join(", "),
                    item.supported_versions.join(", ")
                ));
                if let Some(url) = &item.url {
                    out.push_str(&format!("網址：{url}\n"));
                }
                if !item.description.trim().is_empty() {
                    out.push_str(&format!("介紹：{}\n", item.description.trim()));
                }
                out.push('\n');
            }
            fs::write(dest_path, out)?;
        }
        ExportFormat::Markdown => {
            let mut out = format!("# {}\n\n", escape_markdown_text(title));
            for item in items {
                out.push_str(&format!(
                    "## {:03}\\. {}\n\n",
                    item.sequence,
                    escape_markdown_text(&item.display_name)
                ));
                if !item.tags.is_empty() {
                    let tags: Vec<String> = item
                        .tags
                        .iter()
                        .map(|t| format!("#{}", escape_markdown_text(t.trim_start_matches('#'))))
                        .collect();
                    out.push_str(&format!("**標籤**：{}\n\n", tags.join(" ")));
                }
                out.push_str(&format!(
                    "- **作者**：{}\n- **支援版本**：{}\n",
                    escape_markdown_text(&item.authors.join(", ")),
                    escape_markdown_text(&item.supported_versions.join(", "))
                ));
                if let Some(url) = &item.url {
                    let safe_url = url.replace(' ', "%20");
                    out.push_str(&format!("- **網址**：<{safe_url}>\n"));
                }
                if !item.description.trim().is_empty() {
                    out.push_str(&format!("\n{}\n", escape_markdown_text(&item.description)));
                }
                out.push_str("\n---\n\n");
            }
            fs::write(dest_path, out)?;
        }
        ExportFormat::Docx => {
            let cjk_font = platform_cjk_font_name();
            let fonts = RunFonts::new()
                .ascii(cjk_font)
                .hi_ansi(cjk_font)
                .east_asia(cjk_font);
            let normal_style = Style::new("Normal", StyleType::Paragraph).fonts(fonts.clone());
            let mut doc = Docx::new().default_fonts(fonts).add_style(normal_style);
            doc = doc.add_paragraph(
                Paragraph::new().add_run(Run::new().add_text(title).bold().size(32)),
            );
            for item in items {
                doc = doc.add_paragraph(
                    Paragraph::new().add_run(
                        Run::new()
                            .add_text(format!("{:03}. {}", item.sequence, item.display_name))
                            .bold()
                            .size(26),
                    ),
                );
                doc = doc.add_paragraph(Paragraph::new().add_run(Run::new().add_text(format!(
                    "作者：{} | 版本：{}",
                    item.authors.join(", "),
                    item.supported_versions.join(", ")
                ))));
                if !item.description.trim().is_empty() {
                    doc = doc.add_paragraph(
                        Paragraph::new().add_run(Run::new().add_text(item.description.trim())),
                    );
                }
            }
            let file = fs::File::create(dest_path)?;
            doc.build()
                .pack(file)
                .map_err(|e| ServiceError::Export(format!("產生 DOCX 失敗: {e}")))?;
        }
        ExportFormat::Pdf => {
            // 使用 krilla 產生標準 A4 PDF 文件並嵌入系統 CJK 字型
            let mut doc = KrillaDocument::new();
            let page_settings =
                PageSettings::from_wh(595.0, 842.0).expect("valid A4 page dimensions");
            let font =
                load_system_cjk_font_bytes().and_then(|bytes| Font::new(Data::from(bytes), 0));

            if let Some(font) = font {
                let mut rows: Vec<(String, f32)> = Vec::new();
                for line in wrap_pdf_lines(title, 44) {
                    rows.push((line, 16.0));
                }
                rows.push((String::new(), 10.5));

                for item in items {
                    let heading = format!("{:03}. {}", item.sequence, item.display_name);
                    for line in wrap_pdf_lines(&heading, 56) {
                        rows.push((line, 12.5));
                    }
                    let meta = format!(
                        "作者：{} | 版本：{}",
                        item.authors.join(", "),
                        item.supported_versions.join(", ")
                    );
                    for line in wrap_pdf_lines(&meta, 74) {
                        rows.push((line, 10.0));
                    }
                    if let Some(url) = &item.url {
                        for line in wrap_pdf_lines(&format!("網址：{url}"), 74) {
                            rows.push((line, 10.0));
                        }
                    }
                    if !item.description.trim().is_empty() {
                        for line in wrap_pdf_lines(item.description.trim(), 74) {
                            rows.push((line, 10.0));
                        }
                    }
                    rows.push((String::new(), 10.0));
                }

                let top_y = 48.0f32;
                let bottom_limit = 842.0f32 - 48.0;
                let mut idx = 0usize;
                while idx < rows.len() {
                    let mut page = doc.start_page_with(page_settings.clone());
                    let mut surface = page.surface();
                    let mut y = top_y;
                    while idx < rows.len() {
                        let (ref text, font_size) = rows[idx];
                        let line_height = font_size * 1.45;
                        if y + line_height > bottom_limit && y > top_y {
                            break;
                        }
                        if !text.is_empty() {
                            surface.draw_text(
                                Point::from_xy(48.0, y + font_size),
                                font.clone(),
                                font_size,
                                text,
                                false,
                                TextDirection::LeftToRight,
                            );
                        }
                        y += line_height;
                        idx += 1;
                    }
                    surface.finish();
                    page.finish();
                }
            } else {
                // 若系統完全無可用字型檔案，安全降級為空白頁不 panic
                let page = doc.start_page_with(page_settings);
                page.finish();
            }

            let bytes = doc
                .finish()
                .map_err(|e| ServiceError::Export(format!("產生 PDF 失敗: {e:?}")))?;
            fs::write(dest_path, bytes)?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn export_all_formats_succeeds() {
        let dir = tempdir().unwrap();
        let items = vec![ExportModItem {
            sequence: 1,
            package_id: "brrainz.harmony".into(),
            display_name: "Harmony 核心".into(),
            authors: vec!["Andreas".into()],
            supported_versions: vec!["1.5".into(), "1.6".into()],
            description: "RimWorld 核心函式庫".into(),
            url: Some("https://steamcommunity.com/sharedfiles/filedetails/?id=2009463077".into()),
            tags: vec!["核心".into()],
        }];

        let md_path = dir.path().join("rec.md");
        let docx_path = dir.path().join("rec.docx");
        let pdf_path = dir.path().join("rec.pdf");

        export_recommendation_list("推薦清單", &items, ExportFormat::Markdown, &md_path).unwrap();
        export_recommendation_list("推薦清單", &items, ExportFormat::Docx, &docx_path).unwrap();
        export_recommendation_list("推薦清單", &items, ExportFormat::Pdf, &pdf_path).unwrap();

        assert!(
            fs::read_to_string(&md_path)
                .unwrap()
                .contains("001\\. Harmony 核心")
        );
        assert!(docx_path.is_file() && fs::metadata(&docx_path).unwrap().len() > 0);
        let pdf_bytes = fs::read(&pdf_path).unwrap();
        assert!(pdf_bytes.starts_with(b"%PDF-"));
        if load_system_cjk_font_bytes().is_some() {
            assert!(pdf_bytes.len() > 1024);
        }
    }
}
