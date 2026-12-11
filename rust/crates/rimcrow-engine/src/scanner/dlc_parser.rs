//! 官方 `Data/Core` 與 DLC 掃描器（對齊 `backend/scanner/parser_dlc.py`）。

use crate::scanner::content_analyzer::analyze_mod_content;
use crate::scanner::xml_parser::parse_mod_xml;
use rimcrow_core::{ModAsset, ModAssetState};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;

const OFFICIAL_DLC_DIRS: &[(&str, &str, &str)] = &[
    ("Core", "ludeon.rimworld", "Core"),
    ("Royalty", "ludeon.rimworld.royalty", "Royalty"),
    ("Ideology", "ludeon.rimworld.ideology", "Ideology"),
    ("Biotech", "ludeon.rimworld.biotech", "Biotech"),
    ("Anomaly", "ludeon.rimworld.anomaly", "Anomaly"),
    ("Odyssey", "ludeon.rimworld.odyssey", "Odyssey"),
];

fn hash_path(path_str: &str) -> String {
    let normalized = path_str.replace('\\', "/").to_ascii_lowercase();
    hex::encode(Sha256::digest(normalized.as_bytes()))
}

/// 掃描 RimWorld 安裝目錄下的 `Data/Core` 與所有已安裝官方 DLC。
pub fn scan_official_dlcs(official_data_root: &Path) -> Vec<ModAsset> {
    if !official_data_root.is_dir() {
        return Vec::new();
    }
    let mut assets = Vec::new();
    for &(dir_name, default_pkg_id, default_name) in OFFICIAL_DLC_DIRS {
        let dir = official_data_root.join(dir_name);
        if !dir.is_dir() {
            continue;
        }
        let parsed = parse_mod_xml(&dir);
        // 與原版相同，官方內容的類型與檔案統計也來自內容分析（語言另由 DLC 翻譯資料決定）。
        let analysis = analyze_mod_content(&dir);
        let path_str = dir.to_string_lossy().into_owned();
        let pkg_id = if parsed.package_id.is_empty() {
            default_pkg_id.to_string()
        } else {
            parsed.package_id
        };
        assets.push(ModAsset {
            path_hash: hash_path(&path_str),
            package_id: pkg_id,
            package_id_raw: parsed.package_id_raw,
            workshop_id: None,
            name: if parsed.name.is_empty() || parsed.name == dir_name {
                default_name.to_string()
            } else {
                parsed.name
            },
            authors: if parsed.authors.is_empty() {
                vec!["Ludeon Studios".to_string()]
            } else {
                parsed.authors
            },
            version: parsed.version,
            description: parsed.description,
            descriptions_by_version: parsed.descriptions_by_version,
            path: path_str,
            url: parsed.url,
            source: "dlc".to_string(),
            store: "official".to_string(),
            state: ModAssetState::Present,
            icon_path: parsed.icon_path,
            preview_path: find_preview_image(&dir),
            gallery_paths: Vec::new(),
            supported_versions: parsed.supported_versions,
            supported_languages: Vec::new(),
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
            file_size: 0,
            shadow_paths: Vec::new(),
            disabled: false,
        });
    }
    assets
}

pub(crate) fn find_preview_image(mod_dir: &Path) -> Option<String> {
    let about = mod_dir.join("About");
    for name in ["Preview.png", "preview.png", "Preview.jpg", "preview.jpg"] {
        let p = about.join(name);
        if p.is_file() {
            return Some(p.to_string_lossy().into_owned());
        }
    }
    if let Ok(rd) = fs::read_dir(&about) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.to_ascii_lowercase().starts_with("preview."))
            {
                return Some(p.to_string_lossy().into_owned());
            }
        }
    }
    None
}
