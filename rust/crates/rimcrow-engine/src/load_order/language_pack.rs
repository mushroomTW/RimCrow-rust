//! 語言包歸屬推斷（對齊 `backend/load_order/language_pack_ownership.py` 的
//! `resolve_language_pack_ownership_for_mod`；演算法已由 `rust/language-pack-ownership-rs` 以原版錄製案例驗證）。
//!
//! 原版排序器傳入合併後的規則（`ResolvedModRules` 的 dependencies／load_after）、
//! 使用者規則的 `languagePackOwners` 覆寫、使用者指定的模組類型與「寬泛語言包判定」設定。

use crate::rules::ResolvedModRules;
use rimcrow_core::ModAsset;
use rimcrow_core::package_tokens::normalize_package_id;
use rimcrow_core::py_text::{decimal_value, py_strip};
use serde::{Deserialize, Serialize};
use serde_json::Value;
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

/// Python `int(text)` 的正負號；無法解析時（`ValueError`）回傳 `None`。
fn py_int_text_sign(text: &str) -> Option<i8> {
    let body = py_strip(text);
    let (negative, digits) = match body.as_bytes().first() {
        Some(b'-') => (true, &body[1..]),
        Some(b'+') => (false, &body[1..]),
        _ => (false, body),
    };
    if digits.is_empty()
        || digits.starts_with('_')
        || digits.ends_with('_')
        || digits.contains("__")
    {
        return None;
    }
    let mut nonzero = false;
    for c in digits.chars().filter(|c| *c != '_') {
        nonzero |= decimal_value(c)? != 0;
    }
    Some(match (nonzero, negative) {
        (false, _) => 0,
        (true, true) => -1,
        (true, false) => 1,
    })
}

/// `_int_count(value)` 的正負號：`int(value or 0)`，`TypeError`／`ValueError` 視為 0。
fn int_count_sign(v: Option<&Value>) -> i8 {
    match v {
        Some(Value::Bool(b)) => i8::from(*b),
        Some(Value::Number(n)) => n
            .as_f64()
            .map(f64::trunc)
            .and_then(|f| f.partial_cmp(&0.0))
            .map_or(0, |o| o as i8),
        Some(Value::String(s)) if !s.is_empty() => py_int_text_sign(s).unwrap_or(0),
        _ => 0,
    }
}

/// `get_effective_mod_type`：使用者類型優先，其次 About.xml 類型，最後依寬泛判定看檔案統計。
pub fn effective_mod_type(
    asset: &ModAsset,
    user_mod_type: Option<&str>,
    wide_detection: bool,
) -> String {
    let user_mod_type = py_strip(user_mod_type.unwrap_or_default());
    if !user_mod_type.is_empty() {
        return user_mod_type.to_string();
    }
    let mod_type = py_strip(&asset.mod_type);
    if mod_type == "LanguagePack" {
        return mod_type.to_string();
    }
    if wide_detection {
        let stat = |key: &str| int_count_sign(asset.file_stats.get(key));
        if stat("lang_xml") > 0
            && ["code_dll", "image", "audio", "game_xml"]
                .iter()
                .all(|key| stat(key) == 0)
        {
            return "LanguagePack".into();
        }
    }
    if mod_type.is_empty() {
        "Unknown".into()
    } else {
        mod_type.to_string()
    }
}

/// `is_language_pack_mod`，使用者類型取自該 Mod 的 `ResolvedModRules`。
pub fn is_language_pack(
    asset: &ModAsset,
    rules_by_id: &HashMap<String, ResolvedModRules>,
    wide_detection: bool,
) -> bool {
    let user_mod_type = rules_by_id
        .get(&normalize_package_id(&asset.package_id))
        .and_then(|r| r.user_mod_type.as_deref());
    effective_mod_type(asset, user_mod_type, wide_detection) == "LanguagePack"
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
fn unique_ids<'a>(ids: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut result: Vec<String> = Vec::new();
    for raw in ids {
        let id = normalize_package_id(raw);
        if !id.is_empty() && !result.contains(&id) {
            result.push(id);
        }
    }
    result
}

/// `_extract_candidate_package_ids_from_mod`：有合併後的規則時用規則，否則退回 About.xml。
fn candidate_ids(pack: &ModAsset, rules: Option<&ResolvedModRules>) -> (Vec<String>, Vec<String>) {
    match rules {
        Some(r) => (
            unique_ids(r.dependencies.iter().map(|c| c.target_id.as_str())),
            unique_ids(r.load_after.iter().map(|c| c.target_id.as_str())),
        ),
        None => (
            unique_ids(pack.dependencies_mods.iter().map(|e| e.package_id.as_str())),
            unique_ids(pack.load_after_mods.iter().map(|e| e.package_id.as_str())),
        ),
    }
}

#[derive(Clone)]
struct Candidate {
    package_id: String,
    dependency: bool,
    load_after: bool,
    user_override: bool,
    installed: bool,
    is_language_pack_target: bool,
}

/// `_resolve_candidate_set`：回傳（擁有者、信心）。
fn resolve_candidate_set(candidates: &[Candidate]) -> (Vec<&Candidate>, OwnershipConfidence) {
    use OwnershipConfidence::*;
    if let [only] = candidates {
        let confidence = if only.user_override {
            High
        } else if !only.installed {
            Low
        } else if only.dependency {
            High
        } else {
            Medium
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

/// `_get_user_rule_override`：正規化去重後的擁有者，以及是否取代自動分析結果。
fn user_override(rules: Option<&ResolvedModRules>) -> (Vec<String>, bool) {
    match rules.and_then(|r| r.language_pack_owners.as_ref()) {
        Some(o) => {
            let owners = unique_ids(o.owners.iter().map(String::as_str));
            let replace = o.replace && !owners.is_empty();
            (owners, replace)
        }
        None => (Vec::new(), false),
    }
}

/// 推斷語言包模組所對應的目標本體模組與信心度。
pub fn infer_language_pack_ownership(
    pack: &ModAsset,
    all_assets_by_id: &HashMap<String, ModAsset>,
    rules_by_id: &HashMap<String, ResolvedModRules>,
    wide_detection: bool,
) -> LanguagePackOwnership {
    let language_pack_id = normalize_package_id(&pack.package_id);
    let result = |targets: Vec<&Candidate>, confidence| LanguagePackOwnership {
        language_pack_id: language_pack_id.clone(),
        target_package_ids: targets.iter().map(|c| c.package_id.clone()).collect(),
        confidence,
    };
    if !is_language_pack(pack, rules_by_id, wide_detection) {
        return result(Vec::new(), OwnershipConfidence::Unknown);
    }
    let rules = rules_by_id.get(&language_pack_id);
    let (dependency_ids, load_after_ids) = candidate_ids(pack, rules);
    let (override_ids, override_replace) = user_override(rules);

    let build = |package_id: &str| {
        let target = all_assets_by_id.get(package_id);
        Candidate {
            package_id: package_id.to_string(),
            dependency: false,
            load_after: false,
            user_override: false,
            installed: target.is_some(),
            is_language_pack_target: target
                .is_some_and(|t| is_language_pack(t, rules_by_id, wide_detection)),
        }
    };
    let mut candidates: Vec<Candidate> = Vec::new();
    let sources = [
        (&dependency_ids, 0),
        (&load_after_ids, 1),
        (&override_ids, 2),
    ];
    for (ids, source) in sources {
        for id in ids {
            let index = match candidates.iter().position(|c| &c.package_id == id) {
                Some(index) => index,
                None => {
                    candidates.push(build(id));
                    candidates.len() - 1
                }
            };
            let candidate = &mut candidates[index];
            match source {
                0 => candidate.dependency = true,
                1 => candidate.load_after = true,
                _ => candidate.user_override = true,
            }
        }
    }
    if candidates.is_empty() {
        return result(Vec::new(), OwnershipConfidence::Unknown);
    }
    // `_filter_auto_candidates`：排除基礎庫／本體／DLC 與指向其他語言包的候選。
    let effective: Vec<Candidate> = candidates
        .into_iter()
        .filter(|c| !is_hard_noise(&c.package_id) && !c.is_language_pack_target)
        .collect();
    let (analyzed, analyzed_confidence) = resolve_candidate_set(&effective);

    if !override_ids.is_empty() {
        // 使用者覆寫的候選不經過雜訊過濾，一律視為高信心。
        let overrides: Vec<Candidate> = override_ids.iter().map(|id| build(id)).collect();
        let mut owners: Vec<&Candidate> = if override_replace {
            Vec::new()
        } else {
            analyzed.clone()
        };
        for candidate in &overrides {
            if !owners.iter().any(|o| o.package_id == candidate.package_id) {
                owners.push(candidate);
            }
        }
        return result(owners, OwnershipConfidence::High);
    }
    if analyzed.is_empty() {
        return result(Vec::new(), OwnershipConfidence::Unknown);
    }
    result(analyzed, analyzed_confidence)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{LanguagePackOwners, ResolvedConstraint};
    use rimcrow_core::models::ModRelationEntry;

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

    fn infer(pack: &ModAsset, all: &HashMap<String, ModAsset>) -> LanguagePackOwnership {
        infer_language_pack_ownership(pack, all, &HashMap::new(), false)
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
        let out = infer(&pack, &all);
        assert_eq!(out.target_package_ids, vec!["author.main"]);
        assert_eq!(out.confidence, OwnershipConfidence::High);

        // 兩個載入於後 → medium，兩者皆為擁有者。
        let pack = asset(
            "zh.lang",
            "LanguagePack",
            &[],
            &["author.main", "author.other"],
        );
        let out = infer(&pack, &all);
        assert_eq!(out.target_package_ids, vec!["author.main", "author.other"]);
        assert_eq!(out.confidence, OwnershipConfidence::Medium);

        // 單一未安裝候選 → low（不可用）；指向其他語言包 → unknown。
        let pack = asset("zh.lang", "LanguagePack", &["missing.mod"], &[]);
        assert_eq!(infer(&pack, &all).confidence, OwnershipConfidence::Low);
        let pack = asset("zh.lang", "LanguagePack", &["other.lang"], &[]);
        assert_eq!(infer(&pack, &all).confidence, OwnershipConfidence::Unknown);

        // 原版沒有依包名語言字尾推斷的規則。
        let pack = asset("author.main.zh", "LanguagePack", &[], &[]);
        assert!(!infer(&pack, &all).confidence.is_usable());
        // 非語言包不判定。
        let not_pack = asset("x", "Mod", &["author.main"], &[]);
        assert_eq!(
            infer(&not_pack, &all).confidence,
            OwnershipConfidence::Unknown
        );
    }

    #[test]
    fn uses_merged_rules_user_overrides_and_type_inputs() {
        let all = index(&[
            asset("author.main", "Mod", &[], &[]),
            asset("author.other", "Mod", &[], &[]),
        ]);
        let constraint = |id: &str| ResolvedConstraint {
            target_id: id.into(),
            source: "community".into(),
            priority_idx: 0,
            is_force: false,
        };
        // 合併後的規則取代 About.xml：社群規則補上的載入於後 → medium。
        let pack = asset("zh.lang", "LanguagePack", &["missing.mod"], &[]);
        let mut rules = HashMap::from([(
            "zh.lang".to_string(),
            ResolvedModRules {
                load_after: vec![constraint("author.main")],
                ..Default::default()
            },
        )]);
        let out = infer_language_pack_ownership(&pack, &all, &rules, false);
        assert_eq!(out.target_package_ids, vec!["author.main"]);
        assert_eq!(out.confidence, OwnershipConfidence::Medium);

        // 使用者覆寫：合併到分析結果後一律 high；replace 只留覆寫的擁有者。
        let override_rule = |replace| LanguagePackOwners {
            owners: vec!["Author.Other_steam".into(), "author.other".into()],
            replace,
        };
        if let Some(r) = rules.get_mut("zh.lang") {
            r.language_pack_owners = Some(override_rule(false));
        }
        let out = infer_language_pack_ownership(&pack, &all, &rules, false);
        assert_eq!(out.target_package_ids, vec!["author.main", "author.other"]);
        assert_eq!(out.confidence, OwnershipConfidence::High);
        if let Some(r) = rules.get_mut("zh.lang") {
            r.language_pack_owners = Some(override_rule(true));
        }
        let out = infer_language_pack_ownership(&pack, &all, &rules, false);
        assert_eq!(out.target_package_ids, vec!["author.other"]);

        // 使用者類型優先於 About.xml；寬泛判定看檔案統計。
        let mut plain = asset("zh.plain", "Mod", &["author.main"], &[]);
        let typed = HashMap::from([(
            "zh.plain".to_string(),
            ResolvedModRules {
                dependencies: vec![constraint("author.main")],
                user_mod_type: Some(" LanguagePack ".into()),
                ..Default::default()
            },
        )]);
        assert!(
            infer_language_pack_ownership(&plain, &all, &typed, false).confidence
                == OwnershipConfidence::High
        );
        plain.file_stats = serde_json::json!({"lang_xml": "３", "code_dll": 0, "image": "0"});
        assert!(!is_language_pack(&plain, &HashMap::new(), false));
        assert!(is_language_pack(&plain, &HashMap::new(), true));
        plain.file_stats = serde_json::json!({"lang_xml": 2, "audio": 0.5});
        assert!(is_language_pack(&plain, &HashMap::new(), true));
        plain.file_stats = serde_json::json!({"lang_xml": 2, "game_xml": 1});
        assert!(!is_language_pack(&plain, &HashMap::new(), true));
    }
}
