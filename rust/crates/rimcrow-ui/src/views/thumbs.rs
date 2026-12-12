//! 模組清單縮圖快取（對齊原版 `getThumbUrl`）：預覽圖縮成小圖存到 `cache/thumbs`，
//! 只為清單可見範圍內的列在背景產生，避免每列都解碼完整 Preview 圖。

use crate::state::shared_runtime;
use crate::views::RimCrowApp;
use gpui::Context;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

/// 縮圖最長邊（清單列顯示 24px，留高 DPI 餘裕）。
const THUMB_SIZE: u32 = 64;

/// 依來源路徑、大小與修改時間決定快取檔名；來源改變時自然換新檔。
fn thumb_cache_path(cache_dir: &Path, src: &Path) -> Option<PathBuf> {
    let meta = std::fs::metadata(src).ok()?;
    let mut h = DefaultHasher::new();
    src.hash(&mut h);
    meta.len().hash(&mut h);
    meta.modified().ok().hash(&mut h);
    Some(
        cache_dir
            .join("thumbs")
            .join(format!("{:016x}.png", h.finish())),
    )
}

fn ensure_thumb(cache_dir: &Path, src: &Path) -> Option<PathBuf> {
    let dst = thumb_cache_path(cache_dir, src)?;
    if dst.is_file() {
        return Some(dst);
    }
    let thumb = image::open(src).ok()?.thumbnail(THUMB_SIZE, THUMB_SIZE);
    std::fs::create_dir_all(dst.parent()?).ok()?;
    let tmp = dst.with_extension("png.tmp");
    thumb.save_with_format(&tmp, image::ImageFormat::Png).ok()?;
    std::fs::rename(&tmp, &dst).ok()?;
    Some(dst)
}

impl RimCrowApp {
    /// 取得已產生的縮圖；尚未產生或失敗時為 None。
    pub fn thumb_for(&self, src: &str) -> Option<PathBuf> {
        self.thumbs.get(src).cloned().flatten()
    }

    /// 為尚未處理的預覽圖排入背景縮圖工作（同一路徑只排一次）。
    pub fn request_thumbs(&mut self, sources: Vec<String>, cx: &mut Context<Self>) {
        let Some(cache_dir) = self.state.paths.as_ref().map(|p| p.cache_dir.clone()) else {
            return;
        };
        let todo: Vec<String> = sources
            .into_iter()
            .filter(|s| !self.thumbs.contains_key(s))
            .collect();
        if todo.is_empty() {
            return;
        }
        for s in &todo {
            self.thumbs.insert(s.clone(), None);
        }
        cx.spawn(async move |weak_this, cx| {
            let done = shared_runtime()
                .spawn_blocking(move || {
                    todo.into_iter()
                        .map(|s| {
                            let t = ensure_thumb(&cache_dir, Path::new(&s));
                            (s, t)
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            if let Ok(done) = done {
                let _ = weak_this.update(cx, |app, cx| {
                    app.thumbs.extend(done);
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnail_is_cached_and_small() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("Preview.png");
        image::RgbaImage::new(640, 360).save(&src).unwrap();
        let cache = dir.path().join("cache");
        let t = ensure_thumb(&cache, &src).unwrap();
        let img = image::open(&t).unwrap();
        assert!(img.width() <= THUMB_SIZE && img.height() <= THUMB_SIZE);
        assert_eq!(ensure_thumb(&cache, &src), Some(t));
        assert!(ensure_thumb(&cache, &dir.path().join("missing.png")).is_none());
    }
}
