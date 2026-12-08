//! Mod 貼圖優化分析、`todds` 呼叫封裝與 `.dds.zstd` 壓縮/解壓（對齊 `mgr_texture_opt.py`）。

use crate::ServiceError;
use ignore::WalkBuilder;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const SCALE_STEP_SEQUENCE: &[u8] = &[20, 25, 40, 50, 60, 75, 80];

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

/// 使用 `zstd` 壓縮 `.dds` 為 `.dds.zstd`（level 3）。
pub fn compress_dds_to_zstd(dds_path: &Path) -> Result<PathBuf, ServiceError> {
    let raw = fs::read(dds_path)?;
    let compressed = zstd::encode_all(&raw[..], 3)?;
    let out_path = PathBuf::from(format!("{}.zstd", dds_path.to_string_lossy()));
    fs::write(&out_path, compressed)?;
    Ok(out_path)
}

/// 解壓 `.dds.zstd` 回 `.dds` 位元組。
pub fn decompress_zstd_dds(zstd_path: &Path) -> Result<Vec<u8>, ServiceError> {
    let raw = fs::read(zstd_path)?;
    Ok(zstd::decode_all(&raw[..])?)
}

/// 執行外部 `todds` 工具進行批次 DDS 轉碼。
pub fn run_todds(
    todds_exe: &Path,
    target_dir: &Path,
    quality_preset: &str,
) -> Result<String, ServiceError> {
    if !todds_exe.is_file() {
        return Err(ServiceError::Other(format!(
            "找不到 todds 執行檔: {}",
            todds_exe.display()
        )));
    }
    let output = Command::new(todds_exe)
        .arg("-f")
        .arg("BC7")
        .arg("-q")
        .arg(quality_preset)
        .arg(target_dir)
        .output()?;
    if !output.status.success() {
        return Err(ServiceError::Other(format!(
            "todds 執行失敗 (exit={:?}): {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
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
}
