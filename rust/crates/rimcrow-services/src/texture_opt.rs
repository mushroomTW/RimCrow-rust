//! Mod 貼圖優化分析、`todds` 呼叫封裝與 `.dds.zstd` 壓縮/解壓（對齊 `mgr_texture_opt.py`）。

use crate::ServiceError;
use ignore::WalkBuilder;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

pub const SCALE_STEP_SEQUENCE: &[u8] = &[20, 25, 40, 50, 60, 75, 80];
pub const TEXTURE_ENCODE_BATCH_SIZE: usize = 10_000;
const TODDS_FALLBACK_URL: &str =
    "https://github.com/todds-encoder/todds/releases/download/0.4.1/todds_Windows_0.4.1.zip";

/// 單一 Mod 貼圖掃描摘要。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TextureScanSummary {
    pub mod_dir: PathBuf,
    pub png_count: usize,
    pub dds_count: usize,
    pub zstd_count: usize,
    pub total_source_bytes: u64,
}

/// 掃描指定 Mod 資料夾內貼圖狀態。
pub fn scan_mod_textures(mod_dir: &Path) -> TextureScanSummary {
    let mut summary = TextureScanSummary {
        mod_dir: mod_dir.to_path_buf(),
        ..Default::default()
    };
    let tex_dir = mod_dir.join("Textures");
    if !tex_dir.is_dir() {
        return summary;
    }
    for entry in WalkBuilder::new(&tex_dir).hidden(false).build().flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let name_lower = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if name_lower.ends_with(".dds.zstd") {
            summary.zstd_count += 1;
        } else if name_lower.ends_with(".dds") {
            summary.dds_count += 1;
        } else if name_lower.ends_with(".png") {
            summary.png_count += 1;
            summary.total_source_bytes += entry.metadata().map(|m| m.len()).unwrap_or(0);
        }
    }
    summary
}

/// 使用 `zstd` 壓縮 `.dds` 為 `.dds.zstd`（預設等級，先寫暫存檔再替換）。
pub fn compress_dds_to_zstd(dds_path: &Path) -> Result<PathBuf, ServiceError> {
    let raw = fs::read(dds_path)?;
    let compressed = zstd::encode_all(&raw[..], 0)?;
    let out_path = PathBuf::from(format!("{}.zstd", dds_path.to_string_lossy()));
    let tmp = PathBuf::from(format!("{}.tmp", out_path.to_string_lossy()));
    fs::write(&tmp, compressed)?;
    fs::rename(&tmp, &out_path)?;
    Ok(out_path)
}

/// 解壓 `.dds.zstd` 回 `.dds` 位元組。
pub fn decompress_zstd_dds(zstd_path: &Path) -> Result<Vec<u8>, ServiceError> {
    let raw = fs::read(zstd_path)?;
    Ok(zstd::decode_all(&raw[..])?)
}

/// 貼圖輸出格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureOutputFormat {
    Dds,
    Zstd,
}

impl TextureOutputFormat {
    fn ext(self) -> &'static str {
        match self {
            Self::Dds => ".dds",
            Self::Zstd => ".dds.zstd",
        }
    }
}

/// 貼圖產生選項（對應原版 todds 參數）。
#[derive(Debug, Clone)]
pub struct TextureOptions {
    pub format: TextureOutputFormat,
    pub overwrite_existing: bool,
    pub generate_mipmaps: bool,
    /// 最大邊長，0 表示不限制。
    pub max_size: u32,
}

/// 列出 Mod 內的 `Textures` 根目錄（略過作者素材 `Source` 目錄，找到後不再往下找）。
pub fn texture_root_dirs(mod_dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        if dir
            .file_name()
            .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("textures"))
        {
            out.push(dir.to_path_buf());
            return;
        }
        if let Ok(rd) = fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                let skip = p
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("source"));
                if p.is_dir() && !skip {
                    walk(&p, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(mod_dir, &mut out);
    out
}

fn walk_files(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk_files(&p, out);
            } else {
                out.push(p);
            }
        }
    }
}

fn lower_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn output_path_for(source: &Path, format: TextureOutputFormat) -> PathBuf {
    let stem = source.with_extension("");
    PathBuf::from(format!("{}{}", stem.to_string_lossy(), format.ext()))
}

/// 收集需要轉檔的 PNG（不覆蓋時略過已有輸出者）。
pub fn collect_png_sources(mod_dir: &Path, opts: &TextureOptions) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for root in texture_root_dirs(mod_dir) {
        walk_files(&root, &mut files);
    }
    files
        .into_iter()
        .filter(|p| lower_name(p).ends_with(".png"))
        .filter(|p| opts.overwrite_existing || !output_path_for(p, opts.format).exists())
        .collect()
}

pub fn todds_exe(tools_dir: &Path) -> PathBuf {
    tools_dir.join("texture_tools").join("todds.exe")
}

/// 下載 todds（只支援 Windows，同原版）：取最新發行版的 `todds_Windows_*.zip`，失敗時用 0.4.1。
pub async fn install_todds(
    client: &reqwest::Client,
    tools_dir: &Path,
) -> Result<PathBuf, ServiceError> {
    if !cfg!(windows) {
        return Err(ServiceError::Other(
            "todds 目前只支援 Windows 自動整合".into(),
        ));
    }
    let latest: Option<String> = async {
        let rel: serde_json::Value = client
            .get("https://api.github.com/repos/todds-encoder/todds/releases/latest")
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            .ok()?
            .json()
            .await
            .ok()?;
        rel["assets"].as_array()?.iter().find_map(|a| {
            let name = a["name"].as_str()?;
            if name.starts_with("todds_Windows_") && name.ends_with(".zip") {
                a["browser_download_url"].as_str().map(str::to_string)
            } else {
                None
            }
        })
    }
    .await;
    let url = latest.unwrap_or_else(|| TODDS_FALLBACK_URL.to_string());
    let dest_dir = tools_dir.join("texture_tools");
    fs::create_dir_all(&dest_dir)?;
    let archive = dest_dir.join("todds.zip");
    crate::network::download_file_atomic(client, &url, &archive).await?;
    let result = crate::archive::extract_zip(&archive, &dest_dir);
    let _ = fs::remove_file(&archive);
    result?;
    // 壓縮包可能多一層目錄
    let exe = todds_exe(tools_dir);
    if !exe.is_file() {
        let mut files = Vec::new();
        walk_files(&dest_dir, &mut files);
        if let Some(found) = files.into_iter().find(|p| lower_name(p) == "todds.exe") {
            fs::copy(found, &exe)?;
        }
    }
    if !exe.is_file() {
        return Err(ServiceError::Other("解壓後找不到 todds.exe".into()));
    }
    Ok(exe)
}

/// 以 todds 轉一批 PNG（參數同原版 `ToddsEncoder.encode_batch`，固定原尺寸 `-fs`）。
pub fn encode_batch(
    todds: &Path,
    sources: &[PathBuf],
    opts: &TextureOptions,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize),
) -> Result<(), ServiceError> {
    if sources.is_empty() {
        return Ok(());
    }
    let list = std::env::temp_dir().join(format!(
        "rimcrow_todds_{}_{}.txt",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let body: String = sources
        .iter()
        .map(|p| format!("{}\n", p.display()))
        .collect();
    fs::write(&list, body)?;
    let mut cmd = Command::new(todds);
    cmd.args(["-f", "BC1", "-af", "BC7"])
        .arg(if opts.overwrite_existing { "-o" } else { "-on" })
        .args(["-vf", "-r", "Textures", "-t", "-p"]);
    if !opts.generate_mipmaps {
        cmd.arg("-nm");
    }
    cmd.arg("-fs");
    if opts.max_size > 0 {
        cmd.args(["-ms", &opts.max_size.to_string()]);
    }
    cmd.arg(&list)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let result = run_todds_process(cmd, cancel, on_progress);
    let _ = fs::remove_file(&list);
    result
}

fn run_todds_process(
    mut cmd: Command,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize, usize),
) -> Result<(), ServiceError> {
    let mut child = cmd.spawn()?;
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let reader = child.stdout.take().map(|out| {
        std::thread::spawn(move || {
            use std::io::BufRead;
            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                let _ = tx.send(line);
            }
        })
    });
    let progress = regex::Regex::new(r"(?i)Progress:\s*(\d+)\s*/\s*(\d+)").unwrap();
    let status = loop {
        while let Ok(line) = rx.try_recv() {
            if let Some(c) = progress.captures(&line) {
                on_progress(c[1].parse().unwrap_or(0), c[2].parse().unwrap_or(0));
            }
        }
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ServiceError::Other("貼圖任務已取消".into()));
        }
        if let Some(st) = child.try_wait()? {
            break st;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    };
    if let Some(r) = reader {
        let _ = r.join();
    }
    if !status.success() {
        let mut err = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = std::io::Read::read_to_string(&mut e, &mut err);
        }
        return Err(ServiceError::Other(format!(
            "todds 執行失敗 (exit={:?})：{}",
            status.code(),
            err.trim()
        )));
    }
    Ok(())
}

/// 貼圖產生結果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextureOptimizeReport {
    pub generated: usize,
    pub failed: Vec<PathBuf>,
}

/// 為多個 Mod 產生 DDS（或 ZSTD）貼圖；ZSTD 模式先產生 DDS 再壓縮並移除暫存 DDS。
pub fn optimize_mods(
    todds: &Path,
    mod_dirs: &[PathBuf],
    opts: &TextureOptions,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(String),
) -> Result<TextureOptimizeReport, ServiceError> {
    if !todds.is_file() {
        return Err(ServiceError::Other(format!(
            "找不到 todds 執行檔：{}",
            todds.display()
        )));
    }
    let sources: Vec<PathBuf> = mod_dirs
        .iter()
        .flat_map(|d| collect_png_sources(d, opts))
        .collect();
    let total = sources.len();
    let mut report = TextureOptimizeReport::default();
    let mut done_before = 0usize;
    for batch in sources.chunks(TEXTURE_ENCODE_BATCH_SIZE) {
        encode_batch(todds, batch, opts, cancel, &mut |done, _| {
            on_progress(format!("貼圖產生中 ({}/{total})", done_before + done));
        })?;
        done_before += batch.len();
        for src in batch {
            let dds = output_path_for(src, TextureOutputFormat::Dds);
            if !fs::metadata(&dds).map(|m| m.len() > 0).unwrap_or(false) {
                report.failed.push(src.clone());
                continue;
            }
            if opts.format == TextureOutputFormat::Zstd {
                let compressed = compress_dds_to_zstd(&dds);
                let _ = fs::remove_file(&dds);
                if compressed.is_err() {
                    report.failed.push(src.clone());
                    continue;
                }
            }
            report.generated += 1;
        }
    }
    Ok(report)
}

/// 清除已產生的貼圖輸出（只刪有對應原圖的 `.dds` / `.dds.zstd`，同原版 `source_presence=True`）。
/// `format` 為 None 時兩種都清。
pub fn clean_generated(mod_dirs: &[PathBuf], format: Option<TextureOutputFormat>) -> usize {
    let mut removed = 0;
    for root in mod_dirs.iter().flat_map(|d| texture_root_dirs(d)) {
        let mut files = Vec::new();
        walk_files(&root, &mut files);
        for f in files {
            let name = lower_name(&f);
            let is_zstd = name.ends_with(".dds.zstd");
            let is_dds = !is_zstd && name.ends_with(".dds");
            let ext = if is_zstd {
                ".dds.zstd"
            } else if is_dds {
                ".dds"
            } else {
                continue;
            };
            let wanted = match format {
                None => true,
                Some(TextureOutputFormat::Zstd) => is_zstd,
                Some(TextureOutputFormat::Dds) => is_dds,
            };
            if !wanted {
                continue;
            }
            let stem = &name[..name.len() - ext.len()];
            let parent = f.parent().unwrap_or(&root);
            let has_source = fs::read_dir(parent)
                .map(|rd| {
                    rd.flatten().any(|e| {
                        let n = e.file_name().to_string_lossy().to_lowercase();
                        [".png", ".jpg", ".jpeg", ".psd"]
                            .iter()
                            .any(|x| n == format!("{stem}{x}"))
                    })
                })
                .unwrap_or(false);
            if has_source && fs::remove_file(&f).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn zstd_dds_roundtrip() {
        let dir = tempdir().unwrap();
        let dds = dir.path().join("tex.dds");
        let payload = b"DDS \x7c\x00\x00\x00test_texture_payload";
        fs::write(&dds, payload).unwrap();
        let zst = compress_dds_to_zstd(&dds).unwrap();
        assert!(zst.is_file());
        assert_eq!(decompress_zstd_dds(&zst).unwrap(), payload);
    }

    #[test]
    fn collects_sources_and_cleans_only_generated_outputs() {
        let dir = tempdir().unwrap();
        let tex = dir.path().join("1.5").join("Textures").join("Things");
        let src = dir.path().join("Source").join("Textures");
        fs::create_dir_all(&tex).unwrap();
        fs::create_dir_all(&src).unwrap();
        fs::write(tex.join("a.png"), b"png").unwrap();
        fs::write(tex.join("b.png"), b"png").unwrap();
        fs::write(tex.join("b.dds"), b"dds").unwrap();
        fs::write(tex.join("orphan.dds"), b"dds").unwrap();
        fs::write(src.join("c.png"), b"png").unwrap();
        let opts = TextureOptions {
            format: TextureOutputFormat::Dds,
            overwrite_existing: false,
            generate_mipmaps: true,
            max_size: 0,
        };
        let found = collect_png_sources(dir.path(), &opts);
        assert_eq!(found, vec![tex.join("a.png")]);
        assert_eq!(clean_generated(&[dir.path().to_path_buf()], None), 1);
        assert!(!tex.join("b.dds").exists());
        // 沒有原圖的 DDS 不屬於產生結果，保留
        assert!(tex.join("orphan.dds").exists());
    }
}
