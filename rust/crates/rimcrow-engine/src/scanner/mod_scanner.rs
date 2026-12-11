//! 多來源 Mod 平行掃描器（對齊 `backend/scanner/mod_scanner.py`）。

use crate::scanner::content_analyzer::analyze_mod_content;
use crate::scanner::dlc_parser::{find_preview_image, scan_official_dlcs};
use crate::scanner::xml_parser::parse_mod_xml;
use rayon::prelude::*;
use rimcrow_core::{ModAsset, ModAssetState};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

/// Mod 掃描來源設定。
#[derive(Debug, Clone)]
pub struct ScanSource {
    pub root: PathBuf,
    pub source_kind: String, // "local" | "workshop" | "library"
    pub store_kind: String,  // "local" | "workshop" | "self"
}

fn path_hash(path_str: &str) -> String {
    let normalized = path_str.replace('\\', "/").to_ascii_lowercase();
    hex::encode(Sha256::digest(normalized.as_bytes()))
}

fn dir_size_bytes(dir: &Path) -> u64 {
    let Ok(rd) = fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in rd.flatten() {
        let p = entry.path();
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                total = total.saturating_add(meta.len());
            } else if meta.is_dir() {
                total = total.saturating_add(dir_size_bytes(&p));
            }
        }
    }
    total
}

fn scan_single_mod_dir(dir: &Path, source: &ScanSource) -> Option<ModAsset> {
    if !dir.join("About").join("About.xml").is_file() {
        return None;
    }
    let parsed = parse_mod_xml(dir);
    if parsed.package_id.is_empty() {
        return None;
    }
    let path_str = dir.to_string_lossy().into_owned();
    let folder_name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();
    let workshop_id =
        if source.source_kind == "workshop" && folder_name.chars().all(|c| c.is_ascii_digit()) {
            Some(folder_name)
        } else {
            None
        };

    let analysis = analyze_mod_content(dir);
    let file_size = dir_size_bytes(dir) as i64;

    Some(ModAsset {
        path_hash: path_hash(&path_str),
        package_id: parsed.package_id,
        package_id_raw: parsed.package_id_raw,
        workshop_id,
        name: parsed.name,
        authors: parsed.authors,
        version: parsed.version,
        description: parsed.description,
        descriptions_by_version: parsed.descriptions_by_version,
        path: path_str,
        url: parsed.url,
        source: source.source_kind.clone(),
        store: source.store_kind.clone(),
        state: ModAssetState::Present,
        icon_path: parsed.icon_path,
        preview_path: find_preview_image(dir),
        gallery_paths: Vec::new(),
        supported_versions: parsed.supported_versions,
        supported_languages: analysis.supported_languages,
        file_stats: analysis.file_stats,
        mod_type: analysis.mod_type,
        dependencies_mods: parsed.dependencies_mods,
        load_after_mods: parsed.load_after_mods,
        load_before_mods: parsed.load_before_mods,
        incompatible_mods: parsed.incompatible_mods,
        save_breaking: parsed.save_breaking,
        mod_update_time: 0,
        file_create_time: 0,
        file_modify_time: 0,
        last_active_time: 0,
        last_moved_time: 0,
        last_seen_at: 0,
        last_scanned_at: 0,
        file_size,
        shadow_paths: Vec::new(),
        disabled: parsed.disabled,
    })
}

/// 平行掃描官方 Data 目錄與多個 Mod 來源目錄。
pub fn scan_mods_parallel(
    official_data_root: Option<&Path>,
    sources: &[ScanSource],
) -> Vec<ModAsset> {
    let mut results = Vec::new();
    if let Some(data_root) = official_data_root {
        results.extend(scan_official_dlcs(data_root));
    }

    let mut dirs_to_scan: Vec<(PathBuf, &ScanSource)> = Vec::new();
    for src in sources {
        if let Ok(rd) = fs::read_dir(&src.root) {
            for entry in rd.flatten() {
                let p = entry.path();
                // 管理器產生的連結目錄直接跳過，避免重複與遞迴（同原版）
                let is_managed_link = entry
                    .file_name()
                    .to_string_lossy()
                    .to_lowercase()
                    .starts_with(&rimcrow_core::path_utils::LINK_PREFIX.to_lowercase());
                if p.is_dir() && !is_managed_link {
                    dirs_to_scan.push((p, src));
                }
            }
        }
    }

    let mut scanned: Vec<ModAsset> = dirs_to_scan
        .par_iter()
        .filter_map(|(dir, src)| scan_single_mod_dir(dir, src))
        .collect();
    scanned.sort_by(|a, b| a.package_id.cmp(&b.package_id).then(a.path.cmp(&b.path)));
    results.extend(scanned);
    results
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn parallel_scan_finds_mods_and_dlcs() {
        let root = tempdir().unwrap();
        let data = root.path().join("Data");
        let core_about = data.join("Core").join("About");
        fs::create_dir_all(&core_about).unwrap();
        fs::write(
            core_about.join("About.xml"),
            "<ModMetaData><name>Core</name><packageId>Ludeon.RimWorld</packageId></ModMetaData>",
        )
        .unwrap();

        let mods_dir = root.path().join("Mods");
        let mod_a = mods_dir.join("ModA");
        fs::create_dir_all(mod_a.join("About")).unwrap();
        fs::create_dir_all(mod_a.join("Assemblies")).unwrap();
        fs::write(mod_a.join("Assemblies").join("ModA.dll"), b"").unwrap();
        fs::write(
            mod_a.join("About").join("About.xml"),
            "<ModMetaData><name>Mod A</name><packageId>Author.ModA</packageId></ModMetaData>",
        )
        .unwrap();

        let scanned = scan_mods_parallel(
            Some(&data),
            &[ScanSource {
                root: mods_dir,
                source_kind: "local".into(),
                store_kind: "local".into(),
            }],
        );
        assert_eq!(scanned.len(), 2);
        assert_eq!(scanned[0].package_id, "ludeon.rimworld");
        assert_eq!(scanned[1].package_id, "author.moda");
        assert_eq!(scanned[1].mod_type, "Assembly");
    }
}
