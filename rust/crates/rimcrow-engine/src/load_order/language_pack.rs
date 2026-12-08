//! 語言包歸屬推斷（對齊 `backend/load_order/language_pack_ownership.py`）。

use rimcrow_core::ModAsset;
use rimcrow_core::package_tokens::normalize_package_id;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnershipConfidence {
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanguagePackOwnership {
    pub language_pack_id: String,
    pub target_package_ids: Vec<String>,
    pub confidence: OwnershipConfidence,
}

/// 推斷語言包模組所對應的目標本體模組與信心度。
pub fn infer_language_pack_ownership(
    pack: &ModAsset,
    all_assets_by_id: &HashMap<String, ModAsset>,
) -> LanguagePackOwnership {
    let pack_pid = normalize_package_id(&pack.package_id);
    let mut targets = Vec::new();
    let mut seen = HashSet::new();

    // 1. 高信心：明確宣告的依賴（排除 harmony / core / hugslib 等基礎庫）
    for dep in &pack.dependencies_mods {
        let dep_id = normalize_package_id(&dep.package_id);
        if !matches!(
            dep_id.as_str(),
            "" | "brrainz.harmony" | "ludeon.rimworld" | "unlimitedhugs.hugslib"
        ) && all_assets_by_id.contains_key(&dep_id)
            && seen.insert(dep_id.clone())
        {
            targets.push(dep_id);
        }
    }
    if !targets.is_empty() {
        return LanguagePackOwnership {
            language_pack_id: pack_pid,
            target_package_ids: targets,
            confidence: OwnershipConfidence::High,
        };
    }

    // 2. 中信心：包名去掉常見語言字尾（.zh / .zhcn / .zhtw / .cn / .chs / .cht）符合現有模組
    for suffix in [
        ".zhcn", ".zhtw", ".zh-cn", ".zh-tw", ".chs", ".cht", ".zh", ".cn",
    ] {
        if let Some(base) = pack_pid.strip_suffix(suffix)
            && all_assets_by_id.contains_key(base)
        {
            let target_id = base.to_string();
            return LanguagePackOwnership {
                language_pack_id: pack_pid,
                target_package_ids: vec![target_id],
                confidence: OwnershipConfidence::Medium,
            };
        }
    }

    LanguagePackOwnership {
        language_pack_id: pack_pid,
        target_package_ids: Vec::new(),
        confidence: OwnershipConfidence::Low,
    }
}
