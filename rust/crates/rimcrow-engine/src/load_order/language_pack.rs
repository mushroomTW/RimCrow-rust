//! 語言包歸屬推斷（對齊 `backend/load_order/language_pack_ownership.py` 的
//! `resolve_language_pack_ownership_for_mod`；演算法已由 `rust/language-pack-ownership-rs` 以原版錄製案例驗證）。
//!
//! 目前 `ModAsset` 未攜帶使用者規則的 `languagePackOwners` 覆寫、社群規則合併後的 `rules`
//! 以及「寬泛語言包判定」設定，因此只依 About.xml 的依賴／載入於後判定，寬泛判定採預設關閉。

use rimcrow_core::ModAsset;
use rimcrow_core::models::ModRelationEntry;
use rimcrow_core::package_tokens::normalize_package_id;
use rimcrow_core::py_text::py_strip;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnershipConfidence {
    High,
    Medium,
    Low,
    Unknown,
}

impl OwnershipConfidence {
    /// 對齊 `is_usable_language_pack_ownership`：只有 high／medium 可用於自動貼緊。
    pub fn is_usable(self) -> bool {
        matches!(self, Self::High | Self::Medium)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanguagePackOwnership {
    pub language_pack_id: String,
    pub target_package_ids: Vec<String>,
    pub confidence: OwnershipConfidence,
}

const HARD_NOISE_IDS: [&str; 3] = [
    "brrainz.harmony",
    "unlimitedhugs.hugslib",
    "ludeon.rimworld",
];

/// `get_effective_mod_type(...) == "LanguagePack"`（無使用者類型、寬泛判定關閉）。
fn is_language_pack(asset: &ModAsset) -> bool {
    py_strip(&asset.mod_type) == "LanguagePack"
}

/// `_is_hard_noise`：原版在此與 `_is_core_or_dlc` 各再正規化一次。
fn is_hard_noise(package_id: &str) -> bool {
    let once = normalize_package_id(package_id);
    let twice = normalize_package_id(&once);
    HARD_NOISE_IDS.contains(&once.as_str())
        || twice == "ludeon.rimworld"
        || twice.starts_with("ludeon.rimworld.")
}

/// `_extract_rule_package_ids`：正規化、去重並略過空值。
fn rule_package_ids(rules: &[ModRelationEntry]) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for rule in rules {
        let id = normalize_package_id(&rule.package_id);
        if !id.is_empty() && !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

struct Candidate {
    package_id: String,
    dependency: bool,
    load_after: bool,
    installed: bool,
}

/// `_resolve_candidate_set`：回傳（擁有者、信心）。
fn resolve_candidate_set(candidates: &[Candidate]) -> (Vec<&Candidate>, OwnershipConfidence) {
    use OwnershipConfidence::*;
    if let [only] = candidates {
        let confidence = match (only.installed, only.dependency) {
            (false, _) => Low,
            (true, true) => High,
            (true, false) => Medium,
        };
        return (vec![only], confidence);
    }
    let dependency: Vec<&Candidate> = candidates.iter().filter(|c| c.dependency).collect();
    let load_after: Vec<&Candidate> = candidates.iter().filter(|c| c.load_after).collect();
    if !candidates.iter().any(|c| c.installed) {
        return (candidates.iter().collect(), Low);
    }
    match (dependency.len(), load_after.len()) {
        (1, _) => (dependency, High),
        (0, 1) => (load_after, Medium),
        (n, _) if n > 1 => (dependency, Medium),
        (_, n) if n > 1 => (load_after, Medium),
        _ => (Vec::new(), Unknown),
    }
}

/// 推斷語言包模組所對應的目標本體模組與信心度。
pub fn infer_language_pack_ownership(
    pack: &ModAsset,
    all_assets_by_id: &HashMap<String, ModAsset>,
) -> LanguagePackOwnership {
    let language_pack_id = normalize_package_id(&pack.package_id);
    let unknown = |id: String| LanguagePackOwnership {
        language_pack_id: id,
        target_package_ids: Vec::new(),
        confidence: OwnershipConfidence::Unknown,
    };
    if !is_language_pack(pack) {
        return unknown(language_pack_id);
    }
    let mut candidates: Vec<Candidate> = Vec::new();
    let sources = [
        (rule_package_ids(&pack.dependencies_mods), true),
        (rule_package_ids(&pack.load_after_mods), false),
    ];
    for (ids, is_dependency) in sources {
        for id in ids {
            let index = match candidates.iter().position(|c| c.package_id == id) {
                Some(index) => index,
                None => {
                    let installed = all_assets_by_id.contains_key(&id);
                    candidates.push(Candidate {
                        package_id: id,
                        dependency: false,
                        load_after: false,
                        installed,
                    });
                    candidates.len() - 1
                }
            };
            let candidate = &mut candidates[index];
            if is_dependency {
                candidate.dependency = true;
            } else {
                candidate.load_after = true;
            }
        }
    }
    if candidates.is_empty() {
        return unknown(language_pack_id);
    }
    // `_filter_auto_candidates`：排除基礎庫／本體／DLC 與指向其他語言包的候選。
    candidates.retain(|c| {
        !is_hard_noise(&c.package_id)
            && !all_assets_by_id
                .get(&c.package_id)
                .is_some_and(is_language_pack)
    });
    let (owners, confidence) = resolve_candidate_set(&candidates);
    if owners.is_empty() {
        return unknown(language_pack_id);
    }
    LanguagePackOwnership {
        language_pack_id,
        target_package_ids: owners.iter().map(|c| c.package_id.clone()).collect(),
        confidence,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(id: &str, mod_type: &str, deps: &[&str], after: &[&str]) -> ModAsset {
        let rel = |ids: &[&str]| {
            ids.iter()
                .map(|id| ModRelationEntry {
                    package_id: id.to_string(),
                    ..Default::default()
                })
                .collect()
        };
        ModAsset {
            path_hash: id.into(),
            package_id: id.into(),
            package_id_raw: None,
            workshop_id: None,
            name: id.into(),
            authors: vec![],
            version: None,
            description: None,
            descriptions_by_version: Default::default(),
            path: id.into(),
            url: None,
            source: "local".into(),
            store: "local".into(),
            state: rimcrow_core::models::ModAssetState::Present,
            icon_path: None,
            preview_path: None,
            gallery_paths: vec![],
            supported_versions: vec![],
            supported_languages: vec![],
            file_stats: serde_json::json!({}),
            mod_type: mod_type.into(),
            dependencies_mods: rel(deps),
            load_after_mods: rel(after),
            load_before_mods: vec![],
            incompatible_mods: vec![],
            save_breaking: None,
            mod_update_time: 0,
            file_create_time: 0,
            file_modify_time: 0,
            last_active_time: 0,
            last_moved_time: 0,
            last_seen_at: 0,
            last_scanned_at: 0,
            file_size: 0,
            shadow_paths: vec![],
            disabled: false,
        }
    }

    fn index(assets: &[ModAsset]) -> HashMap<String, ModAsset> {
        assets
            .iter()
            .map(|a| (normalize_package_id(&a.package_id), a.clone()))
            .collect()
    }

    #[test]
    fn follows_original_confidence_rules() {
        let main = asset("Author.Main", "Mod", &[], &[]);
        let other = asset("author.other", "Mod", &[], &[]);
        let all = index(&[main, other, asset("other.lang", "LanguagePack", &[], &[])]);

        // 單一已安裝依賴 → high；Harmony 為雜訊。
        let pack = asset(
            "zh.lang",
            "LanguagePack",
            &["brrainz.harmony", "author.main_steam"],
            &[],
        );
        let out = infer_language_pack_ownership(&pack, &all);
        assert_eq!(out.target_package_ids, vec!["author.main"]);
        assert_eq!(out.confidence, OwnershipConfidence::High);

        // 兩個載入於後 → medium，兩者皆為擁有者。
        let pack = asset(
            "zh.lang",
            "LanguagePack",
            &[],
            &["author.main", "author.other"],
        );
        let out = infer_language_pack_ownership(&pack, &all);
        assert_eq!(out.target_package_ids, vec!["author.main", "author.other"]);
        assert_eq!(out.confidence, OwnershipConfidence::Medium);

        // 單一未安裝候選 → low（不可用）；指向其他語言包 → unknown。
        let pack = asset("zh.lang", "LanguagePack", &["missing.mod"], &[]);
        assert_eq!(
            infer_language_pack_ownership(&pack, &all).confidence,
            OwnershipConfidence::Low
        );
        let pack = asset("zh.lang", "LanguagePack", &["other.lang"], &[]);
        assert_eq!(
            infer_language_pack_ownership(&pack, &all).confidence,
            OwnershipConfidence::Unknown
        );

        // 原版沒有依包名語言字尾推斷的規則。
        let pack = asset("author.main.zh", "LanguagePack", &[], &[]);
        assert!(
            !infer_language_pack_ownership(&pack, &all)
                .confidence
                .is_usable()
        );
        // 非語言包不判定。
        let not_pack = asset("x", "Mod", &["author.main"], &[]);
        assert_eq!(
            infer_language_pack_ownership(&not_pack, &all).confidence,
            OwnershipConfidence::Unknown
        );
    }
}
