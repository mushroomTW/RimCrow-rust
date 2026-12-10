//! 由原版 `icon.svg` 產生 Rust 色系的 `rimcrow.svg` 與多尺寸 `rimcrow.ico`。

use resvg::{tiny_skia, usvg};
use std::fs;
use std::path::Path;

/// 原版藍青色系 -> Rust 鐵鏽色系。
const PALETTE: [(&str, &str); 6] = [
    ("#2339FF", "#7A2410"),
    ("#364AFF", "#B7410E"),
    ("#3CDEB6", "#F4A259"),
    ("#75A5FF", "#E86A2C"),
    ("#83E9FF", "#FFD0A1"),
    ("#85A0FF", "#F08A4B"),
];
const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let assets = root.join("crates/rimcrow-ui/assets");
    let source = fs::read_to_string(root.join("../icon.svg")).expect("讀取原版 icon.svg 失敗");
    let mut svg = source.trim_start_matches('\u{feff}').to_string();
    for (from, to) in PALETTE {
        assert!(svg.contains(from), "原版 icon.svg 缺少顏色 {from}");
        svg = svg.replace(from, to);
    }
    fs::write(assets.join("rimcrow.svg"), &svg).expect("寫入 rimcrow.svg 失敗");

    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).expect("解析 SVG 失敗");
    let images: Vec<(u32, Vec<u8>)> = SIZES
        .iter()
        .map(|&px| {
            let mut pixmap = tiny_skia::Pixmap::new(px, px).expect("建立畫布失敗");
            let scale = px as f32 / tree.size().width().max(tree.size().height());
            resvg::render(
                &tree,
                tiny_skia::Transform::from_scale(scale, scale),
                &mut pixmap.as_mut(),
            );
            (px, pixmap.encode_png().expect("PNG 編碼失敗"))
        })
        .collect();
    fs::write(assets.join("rimcrow.ico"), build_ico(&images)).expect("寫入 rimcrow.ico 失敗");
    println!(
        "已產生 rimcrow.svg 與 rimcrow.ico（{} 種尺寸）",
        images.len()
    );
}

/// 以 PNG 內容組成 ICO：6 位元組標頭 + 每張 16 位元組目錄 + 影像資料。
fn build_ico(images: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let count = images.len() as u16;
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&count.to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (px, png) in images {
        // 256 px 在 ICO 目錄中記為 0。
        let dim = if *px >= 256 { 0 } else { *px as u8 };
        out.extend_from_slice(&[dim, dim, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for (_, png) in images {
        out.extend_from_slice(png);
    }
    out
}
