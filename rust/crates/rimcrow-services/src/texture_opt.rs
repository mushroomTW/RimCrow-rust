//! Mod 貼圖優化分析、`todds` 呼叫封裝與 `.dds.zstd` 壓縮/解壓（對齊 `mgr_texture_opt.py`）。

use crate::ServiceError;
use ignore::WalkBuilder;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

pub const SCALE_STEP_SEQUENCE: &[u8] = &[20, 25, 40, 50, 60, 75, 80];
/// 各縮放百分比對應的分數（原版 `SCALE_STEP_RATIONALS`）。
const SCALE_STEP_RATIONALS: [(u8, u32, u32); 7] = [
    (20, 1, 5),
    (25, 1, 4),
    (40, 2, 5),
    (50, 1, 2),
    (60, 3, 5),
    (75, 3, 4),
    (80, 4, 5),
];
pub const TEXTURE_ENCODE_BATCH_SIZE: usize = 10_000;
/// 失敗項目統一重試時的小批次大小（原版 `TEXTURE_RETRY_BATCH_SIZE`）。
pub const TEXTURE_RETRY_BATCH_SIZE: usize = 64;
/// 保留的結果紀錄數（原版 `TEXTURE_RESULT_HISTORY_LIMIT`）。
pub const TEXTURE_RESULT_HISTORY_LIMIT: usize = 3;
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

/// 處理模式（原版 `process_mode`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureProcessMode {
    /// 全部重新產生並覆蓋。
    AllOverwrite,
    /// 只處理會縮放的貼圖（含遮罩），覆蓋既有輸出；原版預設。
    ScaledOnlyOverwrite,
    /// 全部處理，但略過已有輸出者。
    AllSkipExisting,
}

impl TextureProcessMode {
    pub const ALL: [Self; 3] = [
        Self::ScaledOnlyOverwrite,
        Self::AllOverwrite,
        Self::AllSkipExisting,
    ];

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "all_overwrite" => Self::AllOverwrite,
            "all_skip_existing" => Self::AllSkipExisting,
            _ => Self::ScaledOnlyOverwrite,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::AllOverwrite => "all_overwrite",
            Self::ScaledOnlyOverwrite => "scaled_only_overwrite",
            Self::AllSkipExisting => "all_skip_existing",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::AllOverwrite => "全部覆蓋",
            Self::ScaledOnlyOverwrite => "只處理縮放",
            Self::AllSkipExisting => "略過已有輸出",
        }
    }
}

/// 貼圖產生選項（對應原版 todds 參數與縮放設定）。
#[derive(Debug, Clone)]
pub struct TextureOptions {
    pub format: TextureOutputFormat,
    pub process_mode: TextureProcessMode,
    pub generate_mipmaps: bool,
    /// 偏好縮放百分比；None 表示不縮放。
    pub scale_percent: Option<u8>,
    /// 縮放後最短邊下限（原版 `max_size`，預設 128）。
    pub min_output_size: u32,
    /// 略過過小或過大的原圖（原版 `skip_small_textures`）。
    pub skip_out_of_range: bool,
    pub min_dimension: u32,
    pub max_source_dimension: u32,
}

impl TextureOptions {
    /// 將設定的百分比正規化：不在縮放階梯內（例如 100）視為不縮放。
    pub fn normalize_scale(percent: u8) -> Option<u8> {
        SCALE_STEP_SEQUENCE.contains(&percent).then_some(percent)
    }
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

/// 讀取 PNG 檔頭的寬、高與是否含 Alpha 色彩類型（原版 `_inspect_png_header` 的簡化版）。
pub fn png_header(path: &Path) -> Option<(u32, u32, bool)> {
    use std::io::Read;
    let mut buf = [0u8; 26];
    fs::File::open(path).ok()?.read_exact(&mut buf).ok()?;
    if &buf[..8] != b"\x89PNG\r\n\x1a\n" || &buf[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes(buf[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(buf[20..24].try_into().ok()?);
    Some((w, h, matches!(buf[25], 4 | 6)))
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// 尺寸可被 todds 整齊縮放（縮放後仍為 4 的倍數）的百分比（原版 `_collect_supported_scale_percents`）。
pub fn supported_scale_percents(width: u32, height: u32) -> Vec<u8> {
    SCALE_STEP_RATIONALS
        .iter()
        .filter(|(_, n, d)| {
            let divisor = (4 * d) / gcd(*n, 4 * d);
            width.is_multiple_of(divisor) && height.is_multiple_of(divisor)
        })
        .map(|(p, _, _)| *p)
        .collect()
}

/// 從偏好百分比往上找第一個支援且縮放後最短邊不小於下限的階梯（原版 `_pick_scale_step_percent_from_supported`）。
pub fn pick_scale_percent(width: u32, height: u32, preferred: u8, min_output: u32) -> Option<u8> {
    let supported = supported_scale_percents(width, height);
    SCALE_STEP_RATIONALS
        .iter()
        .skip_while(|(p, _, _)| *p != preferred)
        .filter(|(p, _, _)| supported.contains(p))
        .find(|(_, n, d)| {
            u64::from(width.min(height)) * u64::from(*n) >= u64::from(min_output) * u64::from(*d)
        })
        .map(|(p, _, _)| *p)
}

/// 估計 DDS 顯存占用（原版 `_estimate_dds_vram`）。
fn estimate_dds_vram(w: u32, h: u32, alpha: bool, scale: Option<u8>, mipmaps: bool) -> u64 {
    let (mut tw, mut th) = (u64::from(w), u64::from(h));
    if let Some(p) = scale {
        tw = tw * u64::from(p) / 100;
        th = th * u64::from(p) / 100;
    }
    let base = (tw.max(1) * th.max(1)) as f64 * if alpha { 1.0 } else { 0.5 };
    (if mipmaps { base * 1.333 } else { base }) as u64
}

/// 排除清單（原版 `texture_opt_exclusions.json`）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextureExclusions {
    pub schema_version: u32,
    pub mods: Vec<ModExclusion>,
    pub files: Vec<FileExclusion>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModExclusion {
    pub package_id: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileExclusion {
    pub mod_path: String,
    pub rel_path: String,
    pub updated_at: i64,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn norm_mod_path(p: &str) -> String {
    p.trim()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

fn norm_rel_path(p: &str) -> String {
    p.trim()
        .replace('\\', "/")
        .trim_start_matches('/')
        .to_string()
}

impl TextureExclusions {
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), ServiceError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = self.clone();
        out.schema_version = 1;
        out.mods.sort_by(|a, b| a.package_id.cmp(&b.package_id));
        out.files
            .sort_by(|a, b| (&a.mod_path, &a.rel_path).cmp(&(&b.mod_path, &b.rel_path)));
        let text =
            serde_json::to_string_pretty(&out).map_err(|e| ServiceError::Other(e.to_string()))?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, text + "\n")?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn mod_excluded(&self, package_id: &str) -> bool {
        let id = package_id.trim().to_lowercase();
        !id.is_empty()
            && self
                .mods
                .iter()
                .any(|m| m.package_id.trim().to_lowercase() == id)
    }

    pub fn file_excluded(&self, mod_path: &str, rel_path: &str) -> bool {
        let (mp, rp) = (
            norm_mod_path(mod_path),
            norm_rel_path(rel_path).to_lowercase(),
        );
        self.files.iter().any(|f| {
            norm_mod_path(&f.mod_path) == mp && norm_rel_path(&f.rel_path).to_lowercase() == rp
        })
    }

    /// 原版 `set_mod_exclusion`。
    pub fn set_mod(&mut self, package_id: &str, excluded: bool) {
        let id = package_id.trim().to_lowercase();
        self.mods
            .retain(|m| m.package_id.trim().to_lowercase() != id);
        if excluded && !id.is_empty() {
            self.mods.push(ModExclusion {
                package_id: id,
                updated_at: now_ms(),
            });
        }
    }

    /// 原版 `set_file_exclusion`。
    pub fn set_file(&mut self, mod_path: &str, rel_path: &str, excluded: bool) {
        let (mp, rp) = (
            norm_mod_path(mod_path),
            norm_rel_path(rel_path).to_lowercase(),
        );
        self.files.retain(|f| {
            !(norm_mod_path(&f.mod_path) == mp && norm_rel_path(&f.rel_path).to_lowercase() == rp)
        });
        if excluded && !mp.is_empty() && !rp.is_empty() {
            self.files.push(FileExclusion {
                mod_path: mod_path.trim().to_string(),
                rel_path: norm_rel_path(rel_path),
                updated_at: now_ms(),
            });
        }
    }
}

/// 單張原圖的處理狀態（原版 `action_status`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureEntryStatus {
    Pending,
    UpToDate,
    NoOutput,
    Excluded,
    Unreadable,
}

/// 單張原圖的處理計畫。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureEntry {
    pub mod_dir: PathBuf,
    pub source: PathBuf,
    /// 相對於模組根目錄、以 `/` 分隔的路徑。
    pub rel_path: String,
    pub width: u32,
    pub height: u32,
    pub has_alpha: bool,
    pub source_bytes: u64,
    pub output_exists: bool,
    pub output_bytes: u64,
    pub scale_percent: Option<u8>,
    pub status: TextureEntryStatus,
}

/// 建立單一模組的貼圖處理計畫（原版 `_build_mod_plan`）。
pub fn plan_mod_textures(
    mod_dir: &Path,
    package_id: &str,
    opts: &TextureOptions,
    exclusions: &TextureExclusions,
) -> Vec<TextureEntry> {
    let mod_excluded = exclusions.mod_excluded(package_id);
    let mod_path = mod_dir.to_string_lossy();
    let mut files = Vec::new();
    for root in texture_root_dirs(mod_dir) {
        walk_files(&root, &mut files);
    }
    files
        .into_iter()
        .filter(|p| lower_name(p).ends_with(".png"))
        .map(|source| {
            let rel_path = source
                .strip_prefix(mod_dir)
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            let output_bytes = fs::metadata(output_path_for(&source, opts.format))
                .map(|m| m.len())
                .ok();
            let mut entry = TextureEntry {
                mod_dir: mod_dir.to_path_buf(),
                source_bytes: fs::metadata(&source).map(|m| m.len()).unwrap_or(0),
                source,
                rel_path,
                width: 0,
                height: 0,
                has_alpha: false,
                output_exists: output_bytes.is_some(),
                output_bytes: output_bytes.unwrap_or(0),
                scale_percent: None,
                status: TextureEntryStatus::Unreadable,
            };
            let Some((w, h, alpha)) = png_header(&entry.source) else {
                return entry;
            };
            (entry.width, entry.height, entry.has_alpha) = (w, h, alpha);
            let out_of_range = opts.skip_out_of_range
                && (w < opts.min_dimension.max(1)
                    || h < opts.min_dimension.max(1)
                    || (opts.max_source_dimension > 0 && w.max(h) > opts.max_source_dimension));
            let is_mask = entry.rel_path.to_lowercase().ends_with("_m.png");
            if !out_of_range && !is_mask {
                entry.scale_percent = opts
                    .scale_percent
                    .and_then(|p| pick_scale_percent(w, h, p, opts.min_output_size));
            }
            if mod_excluded || exclusions.file_excluded(&mod_path, &entry.rel_path) {
                entry.status = TextureEntryStatus::Excluded;
                return entry;
            }
            let needs_action = match opts.process_mode {
                TextureProcessMode::AllSkipExisting => !entry.output_exists,
                TextureProcessMode::ScaledOnlyOverwrite => is_mask || entry.scale_percent.is_some(),
                TextureProcessMode::AllOverwrite => true,
            };
            entry.status = if needs_action {
                TextureEntryStatus::Pending
            } else if entry.output_exists {
                TextureEntryStatus::UpToDate
            } else {
                TextureEntryStatus::NoOutput
            };
            entry
        })
        .collect()
}

/// 單一模組的貼圖分析統計（原版 `analyze_mods` 的精簡欄位）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextureModStat {
    pub package_id: String,
    pub mod_dir: PathBuf,
    pub mod_excluded: bool,
    pub source_count: usize,
    pub source_bytes: u64,
    pub output_count: usize,
    pub output_bytes: u64,
    pub pending_count: usize,
    pub scaled_count: usize,
    pub excluded_count: usize,
    pub unreadable_count: usize,
    pub source_vram_est: u64,
    pub output_vram_est: u64,
}

/// 分析多個模組的貼圖（只讀，不呼叫 todds）。`mods` 為 (packageId, 模組路徑)。
pub fn analyze_mods(
    mods: &[(String, PathBuf)],
    opts: &TextureOptions,
    exclusions: &TextureExclusions,
) -> Vec<TextureModStat> {
    mods.iter()
        .map(|(pid, dir)| {
            let mut stat = TextureModStat {
                package_id: pid.clone(),
                mod_dir: dir.clone(),
                mod_excluded: exclusions.mod_excluded(pid),
                ..Default::default()
            };
            for e in plan_mod_textures(dir, pid, opts, exclusions) {
                stat.source_count += 1;
                stat.source_bytes += e.source_bytes;
                if e.output_exists {
                    stat.output_count += 1;
                    stat.output_bytes += e.output_bytes;
                }
                match e.status {
                    TextureEntryStatus::Pending => stat.pending_count += 1,
                    TextureEntryStatus::Excluded => stat.excluded_count += 1,
                    TextureEntryStatus::Unreadable => {
                        stat.unreadable_count += 1;
                        continue;
                    }
                    _ => {}
                }
                if e.scale_percent.is_some() {
                    stat.scaled_count += 1;
                }
                stat.source_vram_est += u64::from(e.width) * u64::from(e.height) * 4;
                stat.output_vram_est += estimate_dds_vram(
                    e.width,
                    e.height,
                    e.has_alpha,
                    e.scale_percent,
                    opts.generate_mipmaps,
                );
            }
            stat
        })
        .filter(|s| s.source_count > 0)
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

/// 以 todds 轉一批 PNG（參數同原版 `ToddsEncoder.encode_batch`；未縮放時用原尺寸 `-fs`）。
pub fn encode_batch(
    todds: &Path,
    sources: &[PathBuf],
    opts: &TextureOptions,
    overwrite: bool,
    scale_percent: Option<u8>,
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
        .arg(if overwrite { "-o" } else { "-on" })
        .args(["-vf", "-r", "Textures", "-t", "-p"]);
    if !opts.generate_mipmaps {
        cmd.arg("-nm");
    }
    match scale_percent {
        Some(p) => cmd.args(["-sc", &p.to_string()]),
        None => cmd.arg("-fs"),
    };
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

/// 產生失敗的單張貼圖。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextureFailedItem {
    pub mod_path: String,
    pub rel_path: String,
    pub source_path: String,
    pub error: String,
}

/// 貼圖產生結果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextureOptimizeReport {
    pub generated: usize,
    pub skipped: usize,
    pub excluded: usize,
    pub scaled: usize,
    pub failed: Vec<TextureFailedItem>,
}

/// 原版 `is_recoverable_encode_error`：只有 todds 本身執行失敗才重試。
fn is_recoverable(err: &ServiceError) -> bool {
    err.to_string().contains("todds 執行失敗")
}

type EncodeOutcome<'a> = (Vec<&'a TextureEntry>, Vec<(&'a TextureEntry, String)>);

/// 執行一批並逐張檢查輸出（ZSTD 模式再壓縮並移除暫存 DDS）。
fn run_and_verify<'a>(
    todds: &Path,
    entries: &[&'a TextureEntry],
    opts: &TextureOptions,
    scale: Option<u8>,
    cancel: &AtomicBool,
    on_done: &mut dyn FnMut(usize),
) -> Result<EncodeOutcome<'a>, ServiceError> {
    let overwrite = opts.process_mode != TextureProcessMode::AllSkipExisting;
    let started = std::time::SystemTime::now() - std::time::Duration::from_secs(2);
    let sources: Vec<PathBuf> = entries.iter().map(|e| e.source.clone()).collect();
    encode_batch(
        todds,
        &sources,
        opts,
        overwrite,
        scale,
        cancel,
        &mut |done, _| on_done(done),
    )?;
    let (mut ok, mut failed) = (Vec::new(), Vec::new());
    for e in entries {
        let dds = output_path_for(&e.source, TextureOutputFormat::Dds);
        let fresh = fs::metadata(&dds)
            .ok()
            .filter(|m| m.len() > 0)
            .and_then(|m| m.modified().ok())
            .is_some_and(|t| t >= started);
        if !fresh {
            failed.push((*e, "todds 沒有產生輸出".to_string()));
            continue;
        }
        if opts.format == TextureOutputFormat::Zstd {
            let compressed = compress_dds_to_zstd(&dds);
            let _ = fs::remove_file(&dds);
            if let Err(err) = compressed {
                failed.push((*e, format!("ZSTD 壓縮失敗：{err}")));
                continue;
            }
        }
        ok.push(*e);
    }
    Ok((ok, failed))
}

fn failed_item(e: &TextureEntry, error: String) -> TextureFailedItem {
    TextureFailedItem {
        mod_path: e.mod_dir.to_string_lossy().into_owned(),
        rel_path: e.rel_path.clone(),
        source_path: e.source.to_string_lossy().into_owned(),
        error,
    }
}

fn count_ok(report: &mut TextureOptimizeReport, ok: &[&TextureEntry]) {
    report.generated += ok.len();
    report.scaled += ok.iter().filter(|e| e.scale_percent.is_some()).count();
}

/// 為多個模組產生 DDS（或 ZSTD）貼圖：依縮放百分比分批；失敗項目先以 64 張小批次重試，
/// 仍失敗者再逐張重試（原版重試流程）。`mods` 為 (packageId, 模組路徑)。
pub fn optimize_mods(
    todds: &Path,
    mods: &[(String, PathBuf)],
    opts: &TextureOptions,
    exclusions: &TextureExclusions,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(String),
) -> Result<TextureOptimizeReport, ServiceError> {
    if !todds.is_file() {
        return Err(ServiceError::Other(format!(
            "找不到 todds 執行檔：{}",
            todds.display()
        )));
    }
    let entries: Vec<TextureEntry> = mods
        .iter()
        .flat_map(|(pid, dir)| plan_mod_textures(dir, pid, opts, exclusions))
        .collect();
    let mut report = TextureOptimizeReport::default();
    // 依縮放百分比分組：縮放的由小到大先做，原尺寸最後（同原版排序）。
    let mut groups: std::collections::BTreeMap<(bool, u8), Vec<&TextureEntry>> = Default::default();
    for e in &entries {
        match e.status {
            TextureEntryStatus::Pending => groups
                .entry((e.scale_percent.is_none(), e.scale_percent.unwrap_or(0)))
                .or_default()
                .push(e),
            TextureEntryStatus::Excluded => report.excluded += 1,
            _ => report.skipped += 1,
        }
    }
    let total: usize = groups.values().map(Vec::len).sum();
    let mut done_before = 0usize;
    let mut retry: std::collections::BTreeMap<Option<u8>, Vec<&TextureEntry>> = Default::default();
    for ((_, pct), group) in &groups {
        let scale = (*pct > 0).then_some(*pct);
        let label = scale.map_or("原尺寸".to_string(), |p| format!("{p}%"));
        for batch in group.chunks(TEXTURE_ENCODE_BATCH_SIZE) {
            let res = run_and_verify(todds, batch, opts, scale, cancel, &mut |done| {
                on_progress(format!(
                    "貼圖產生中（{label}）{}/{total}",
                    done_before + done
                ));
            });
            done_before += batch.len();
            match res {
                Ok((ok, failed)) => {
                    count_ok(&mut report, &ok);
                    retry
                        .entry(scale)
                        .or_default()
                        .extend(failed.into_iter().map(|(e, _)| e));
                }
                Err(err) if is_recoverable(&err) => {
                    retry
                        .entry(scale)
                        .or_default()
                        .extend(batch.iter().copied());
                }
                Err(err) => return Err(err),
            }
        }
    }
    let retry_total: usize = retry.values().map(Vec::len).sum();
    if retry_total > 0 {
        on_progress(format!("主批次完成，重試 {retry_total} 張失敗貼圖"));
    }
    for (scale, group) in retry {
        for batch in group.chunks(TEXTURE_RETRY_BATCH_SIZE) {
            let singles: Vec<&TextureEntry> =
                match run_and_verify(todds, batch, opts, scale, cancel, &mut |_| {}) {
                    Ok((ok, failed)) => {
                        count_ok(&mut report, &ok);
                        failed.into_iter().map(|(e, _)| e).collect()
                    }
                    Err(err) if is_recoverable(&err) => batch.to_vec(),
                    Err(err) => return Err(err),
                };
            for e in singles {
                match run_and_verify(todds, &[e], opts, scale, cancel, &mut |_| {}) {
                    Ok((ok, failed)) => {
                        count_ok(&mut report, &ok);
                        report
                            .failed
                            .extend(failed.into_iter().map(|(e, msg)| failed_item(e, msg)));
                    }
                    Err(err) if is_recoverable(&err) => {
                        report.failed.push(failed_item(e, err.to_string()));
                    }
                    Err(err) => return Err(err),
                }
            }
        }
    }
    Ok(report)
}

/// 任務結果紀錄（原版 `logs/texture-opt/results/<task_id>.json`）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextureResultRecord {
    pub task_id: String,
    pub action: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub mod_paths: Vec<String>,
    pub summary: TextureResultSummary,
    pub failed_items: Vec<TextureFailedItem>,
    pub failed_count: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextureResultSummary {
    pub optimized: usize,
    pub skipped: usize,
    pub excluded: usize,
    pub failed: usize,
    pub scaled_count: usize,
    pub output_format: String,
}

impl TextureResultRecord {
    pub fn from_report(
        action: &str,
        started_ms: i64,
        mods: &[(String, PathBuf)],
        opts: &TextureOptions,
        report: &TextureOptimizeReport,
    ) -> Self {
        Self {
            task_id: format!("{action}-{started_ms}"),
            action: action.to_string(),
            created_at: started_ms,
            updated_at: now_ms(),
            mod_paths: mods
                .iter()
                .map(|(_, d)| d.to_string_lossy().into_owned())
                .collect(),
            summary: TextureResultSummary {
                optimized: report.generated,
                skipped: report.skipped,
                excluded: report.excluded,
                failed: report.failed.len(),
                scaled_count: report.scaled,
                output_format: match opts.format {
                    TextureOutputFormat::Dds => "dds",
                    TextureOutputFormat::Zstd => "zstd",
                }
                .to_string(),
            },
            failed_items: report.failed.clone(),
            failed_count: report.failed.len(),
        }
    }
}

/// 目前時間（毫秒），供結果紀錄的 `created_at` 使用。
pub fn current_time_ms() -> i64 {
    now_ms()
}

fn result_files_newest_first(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "json"))
                .map(|p| {
                    let t = fs::metadata(&p)
                        .and_then(|m| m.modified())
                        .unwrap_or(std::time::UNIX_EPOCH);
                    (t, p)
                })
                .collect()
        })
        .unwrap_or_default();
    files.sort_by_key(|a| std::cmp::Reverse(a.0));
    files.into_iter().map(|(_, p)| p).collect()
}

/// 寫入結果紀錄並只保留最近幾筆（原版 `_write_task_result_file` + `_prune_result_history`）。
pub fn write_result_record(
    dir: &Path,
    record: &TextureResultRecord,
) -> Result<PathBuf, ServiceError> {
    fs::create_dir_all(dir)?;
    let path = dir.join(format!("{}.json", record.task_id));
    let text =
        serde_json::to_string_pretty(record).map_err(|e| ServiceError::Other(e.to_string()))?;
    fs::write(&path, text)?;
    for stale in result_files_newest_first(dir)
        .into_iter()
        .skip(TEXTURE_RESULT_HISTORY_LIMIT)
    {
        let _ = fs::remove_file(stale);
    }
    Ok(path)
}

/// 讀取最近的結果紀錄（新到舊）。
pub fn list_result_history(dir: &Path) -> Vec<TextureResultRecord> {
    result_files_newest_first(dir)
        .into_iter()
        .take(TEXTURE_RESULT_HISTORY_LIMIT)
        .filter_map(|p| {
            fs::read_to_string(p)
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
        })
        .collect()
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

    fn test_opts(mode: TextureProcessMode, scale: Option<u8>) -> TextureOptions {
        TextureOptions {
            format: TextureOutputFormat::Dds,
            process_mode: mode,
            generate_mipmaps: true,
            scale_percent: scale,
            min_output_size: 128,
            skip_out_of_range: true,
            min_dimension: 128,
            max_source_dimension: 2048,
        }
    }

    fn fake_png(path: &Path, w: u32, h: u32) {
        let mut b = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        b.extend(w.to_be_bytes());
        b.extend(h.to_be_bytes());
        b.extend([8, 6, 0, 0, 0]);
        fs::write(path, b).unwrap();
    }

    #[test]
    fn scale_steps_match_original() {
        // 512x512：50% 可整除且縮放後 256 ≥ 128
        assert_eq!(pick_scale_percent(512, 512, 50, 128), Some(50));
        // 200x200：50% 後 100 < 128；60% 需被 20 整除 → 120 < 128；75% 需被 16 整除不行；80% → 160
        assert_eq!(pick_scale_percent(200, 200, 50, 128), Some(80));
        // 128x128 縮放後都小於 128
        assert_eq!(pick_scale_percent(128, 128, 50, 128), None);
        assert!(supported_scale_percents(512, 512).contains(&25));
        assert!(!supported_scale_percents(100, 100).contains(&50));
    }

    #[test]
    fn plan_applies_mode_range_mask_and_exclusions() {
        let dir = tempdir().unwrap();
        let tex = dir.path().join("Textures");
        fs::create_dir_all(&tex).unwrap();
        fake_png(&tex.join("big.png"), 512, 512);
        fake_png(&tex.join("small.png"), 64, 64);
        fake_png(&tex.join("thing_m.png"), 512, 512);
        fake_png(&tex.join("skip.png"), 512, 512);
        let mut excl = TextureExclusions::default();
        excl.set_file(&dir.path().to_string_lossy(), "Textures\\skip.png", true);
        let opts = test_opts(TextureProcessMode::ScaledOnlyOverwrite, Some(50));
        let plan = plan_mod_textures(dir.path(), "a.b", &opts, &excl);
        let by = |n: &str| plan.iter().find(|e| e.rel_path.ends_with(n)).unwrap();
        assert_eq!(by("big.png").scale_percent, Some(50));
        assert_eq!(by("big.png").status, TextureEntryStatus::Pending);
        assert_eq!(by("small.png").status, TextureEntryStatus::NoOutput);
        // 遮罩不縮放但仍要處理
        assert_eq!(by("thing_m.png").scale_percent, None);
        assert_eq!(by("thing_m.png").status, TextureEntryStatus::Pending);
        assert_eq!(by("skip.png").status, TextureEntryStatus::Excluded);
        excl.set_mod("A.B", true);
        let plan = plan_mod_textures(dir.path(), "a.b", &opts, &excl);
        assert!(
            plan.iter()
                .all(|e| e.status == TextureEntryStatus::Excluded)
        );
        let stats = analyze_mods(&[("a.b".into(), dir.path().to_path_buf())], &opts, &excl);
        assert_eq!(stats[0].excluded_count, 4);
        assert!(stats[0].mod_excluded);
    }

    #[test]
    fn result_history_keeps_latest_three() {
        let dir = tempdir().unwrap();
        for i in 0..5 {
            let rec = TextureResultRecord {
                task_id: format!("t{i}"),
                ..Default::default()
            };
            write_result_record(dir.path(), &rec).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let hist = list_result_history(dir.path());
        assert_eq!(hist.len(), 3);
        assert_eq!(hist[0].task_id, "t4");
    }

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
        let opts = test_opts(TextureProcessMode::AllSkipExisting, None);
        let plan = plan_mod_textures(dir.path(), "", &opts, &Default::default());
        // Source 目錄不掃；b 已有輸出。
        let mut found: Vec<(PathBuf, bool)> = plan
            .into_iter()
            .map(|e| (e.source, e.output_exists))
            .collect();
        found.sort();
        assert_eq!(
            found,
            vec![(tex.join("a.png"), false), (tex.join("b.png"), true)]
        );
        assert_eq!(clean_generated(&[dir.path().to_path_buf()], None), 1);
        assert!(!tex.join("b.dds").exists());
        // 沒有原圖的 DDS 不屬於產生結果，保留
        assert!(tex.join("orphan.dds").exists());
    }
}
