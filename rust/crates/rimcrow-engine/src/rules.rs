//! 動態規則權重計算與多來源規則優先級合併（對齊 `backend/managers/mgr_rules.py`）。

use indexmap::IndexMap;
use regex::RegexBuilder;
use rimcrow_core::package_tokens::normalize_package_id;
use rimcrow_core::versioning::matches_major_game_version;
use rimcrow_core::{ModAsset, ModUserMeta};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const POSITION_WEIGHT_TOP: i64 = 0;
pub const POSITION_WEIGHT_MIN: i64 = 1;
pub const POSITION_WEIGHT_DEFAULT: i64 = 500;
pub const POSITION_WEIGHT_MAX: i64 = 999;
pub const POSITION_WEIGHT_BOTTOM: i64 = 1000;

/// 動態規則單一過濾條件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleCondition {
    pub field: String,
    pub operator: String,
    pub value: String,
}

/// 動態規則定義。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DynamicRule {
    pub rule_id: String,
    pub enabled: bool,
    pub priority: i32,
    pub logic: String, // "AND" | "OR"
    pub filters: Vec<RuleCondition>,
    pub load_after: Vec<String>,
    pub load_before: Vec<String>,
    pub weight_set: Option<i64>,
    pub weight_shift: Option<i64>,
    pub absolute_position: Option<String>, // "top" | "bottom"
}

/// 單一條規則約束（來源與是否強制）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedConstraint {
    pub target_id: String,
    pub source: String,
    pub priority_idx: i32,
    pub is_force: bool,
}

/// 被較高優先級覆蓋的規則紀錄。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShadowedRule {
    pub category: String,
    pub target_id: String,
    pub winner_source: String,
    pub loser_source: String,
}

/// 使用者規則的語言包歸屬覆寫（原版 `languagePackOwners`）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LanguagePackOwners {
    pub owners: Vec<String>,
    /// 為真時只採用覆寫的擁有者，否則與自動分析結果合併。
    pub replace: bool,
}

/// 外置社區/使用者規則資料。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ExternalModRuleSet {
    pub load_after: Vec<String>,
    pub load_before: Vec<String>,
    pub load_top: bool,
    pub load_bottom: bool,
    /// 僅使用者規則會用到；原版不論使用者規則是否被排除都會讀取。
    #[serde(default)]
    pub language_pack_owners: Option<LanguagePackOwners>,
}

/// 單一 Mod 解析後的完整規則與最終位置權重。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ResolvedModRules {
    pub package_id: String,
    pub dependencies: Vec<ResolvedConstraint>,
    pub load_after: Vec<ResolvedConstraint>,
    pub load_before: Vec<ResolvedConstraint>,
    pub shadowed_rules: Vec<ShadowedRule>,
    pub base_weight: i64,
    pub weight_shift: i64,
    pub final_weight: i64,
    pub absolute_type: Option<String>, // "top" | "bottom"
    /// 使用者指定的模組類型（語言包判定優先採用）。
    #[serde(default)]
    pub user_mod_type: Option<String>,
    /// 使用者規則的語言包歸屬覆寫。
    #[serde(default)]
    pub language_pack_owners: Option<LanguagePackOwners>,
}

/// 規則解析設定上下文。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleContext {
    pub game_version: Option<String>,
    pub source_priority: Vec<String>,
    pub community_rules: IndexMap<String, ExternalModRuleSet>,
    pub user_rules: IndexMap<String, ExternalModRuleSet>,
    pub dynamic_rules: Vec<DynamicRule>,
    pub excluded_community_mods: HashSet<String>,
    pub excluded_user_mods: HashSet<String>,
}

impl Default for RuleContext {
    fn default() -> Self {
        Self {
            game_version: None,
            source_priority: vec![
                "user".into(),
                "native".into(),
                "community".into(),
                "dynamic".into(),
                "workshop".into(),
            ],
            community_rules: IndexMap::new(),
            user_rules: IndexMap::new(),
            dynamic_rules: Vec::new(),
            excluded_community_mods: HashSet::new(),
            excluded_user_mods: HashSet::new(),
        }
    }
}

/// 計算 Mod 基礎位置權重（對齊 `mgr_rules.py:729-748`）。
pub fn calculate_mod_base_weight(asset: &ModAsset, user_meta: Option<&ModUserMeta>) -> i64 {
    let pkg_id = normalize_package_id(&asset.package_id);
    match pkg_id.as_str() {
        "brrainz.harmony" => return 0,
        "ludeon.rimworld" => return 50,
        "ludeon.rimworld.royalty" => return 51,
        "ludeon.rimworld.ideology" => return 52,
        "ludeon.rimworld.biotech" => return 53,
        "ludeon.rimworld.anomaly" => return 54,
        "unlimitedhugs.hugslib" => return 110,
        _ => {}
    }

    if asset
        .authors
        .iter()
        .any(|a| a.eq_ignore_ascii_case("Ludeon Studios") || a.contains("Ludeon Studios"))
    {
        return 60;
    }

    let eff_type = user_meta
        .and_then(|m| m.user_mod_type.as_deref())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&asset.mod_type);

    match eff_type {
        "LanguagePack" => return 900,
        "Texture" => return 850,
        "Audio" => return 860,
        _ => {}
    }

    if pkg_id.contains(".lib") || pkg_id.contains("library") {
        return 150;
    }
    if pkg_id.contains("framework") {
        return 160;
    }
    POSITION_WEIGHT_DEFAULT
}

fn get_source_priority(source: &str, order: &[String]) -> i32 {
    if source == "builtin" {
        return -1;
    }
    order
        .iter()
        .position(|s| s == source)
        .map(|i| i as i32)
        .unwrap_or(999)
}

fn resolve_condition_values(
    asset: &ModAsset,
    user_meta: Option<&ModUserMeta>,
    field: &str,
) -> Vec<String> {
    match field {
        "package_id" => vec![asset.package_id.clone()],
        "name" => vec![asset.name.clone()],
        "author" | "authors" => asset.authors.clone(),
        "mod_type" | "user_mod_type" => {
            let eff = user_meta
                .and_then(|m| m.user_mod_type.as_deref())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&asset.mod_type);
            vec![eff.to_string()]
        }
        "source" => vec![asset.source.clone()],
        "alias_name" => {
            let mut out = Vec::new();
            if let Some(alias) = user_meta.and_then(|m| m.alias_name.as_deref())
                && !alias.trim().is_empty()
            {
                out.push(alias.to_string());
            }
            out.push(asset.name.clone());
            out
        }
        "tags" => user_meta.map(|m| m.tags.clone()).unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn match_condition(
    asset: &ModAsset,
    user_meta: Option<&ModUserMeta>,
    cond: &RuleCondition,
) -> bool {
    let candidates = resolve_condition_values(asset, user_meta, &cond.field);
    let target = cond.value.trim().to_lowercase();
    let op = cond.operator.trim().to_ascii_lowercase();

    let check_one = |val: &str| -> bool {
        let vl = val.to_lowercase();
        match op.as_str() {
            "equals" => vl == target,
            "not_equals" => vl != target,
            "contains" => vl.contains(&target),
            "not_contains" => !vl.contains(&target),
            "starts_with" => vl.starts_with(&target),
            "ends_with" => vl.ends_with(&target),
            "regex" => RegexBuilder::new(&cond.value)
                .case_insensitive(true)
                .build()
                .is_ok_and(|re| re.is_match(val)),
            _ => false,
        }
    };

    if op == "not_equals" || op == "not_contains" {
        candidates.iter().all(|c| check_one(c))
    } else {
        candidates.iter().any(|c| check_one(c))
    }
}

fn is_version_compatible(reqs: &[String], game_version: Option<&str>) -> bool {
    let Some(gv) = game_version.filter(|s| !s.trim().is_empty()) else {
        return true;
    };
    if reqs.is_empty() || reqs.iter().any(|r| r.eq_ignore_ascii_case("all")) {
        return true;
    }
    reqs.iter().any(|r| matches_major_game_version(gv, r))
}

fn merge_constraint(
    map: &mut IndexMap<(String, String), ResolvedConstraint>,
    shadowed: &mut Vec<ShadowedRule>,
    category: &str,
    target_id: String,
    source: &str,
    priority_idx: i32,
    is_force: bool,
) {
    if target_id.is_empty() {
        return;
    }
    let key = (category.to_string(), target_id.clone());
    if let Some(existing) = map.get(&key) {
        let new_wins = (is_force && !existing.is_force)
            || (is_force == existing.is_force && priority_idx < existing.priority_idx);
        if new_wins {
            shadowed.push(ShadowedRule {
                category: category.to_string(),
                target_id: target_id.clone(),
                winner_source: source.to_string(),
                loser_source: existing.source.clone(),
            });
            map.insert(
                key,
                ResolvedConstraint {
                    target_id,
                    source: source.to_string(),
                    priority_idx,
                    is_force,
                },
            );
        } else {
            shadowed.push(ShadowedRule {
                category: category.to_string(),
                target_id,
                winner_source: existing.source.clone(),
                loser_source: source.to_string(),
            });
        }
    } else {
        map.insert(
            key,
            ResolvedConstraint {
                target_id,
                source: source.to_string(),
                priority_idx,
                is_force,
            },
        );
    }
}

/// 合併六大來源並計算單一 Mod 的有效規則與最終權重。
pub fn resolve_mod_rules(
    asset: &ModAsset,
    user_meta: Option<&ModUserMeta>,
    ctx: &RuleContext,
) -> ResolvedModRules {
    let pkg_id = normalize_package_id(&asset.package_id);
    let mut base_weight = calculate_mod_base_weight(asset, user_meta);
    let mut weight_shift: i64 = 0;
    let mut dynamic_weight_touched = false;

    let mut abs_priority = i32::MAX;
    let mut abs_type: Option<String> = None;

    let mut constraints: IndexMap<(String, String), ResolvedConstraint> = IndexMap::new();
    let mut shadowed: Vec<ShadowedRule> = Vec::new();

    // 1. Native（About.xml）
    let native_p = get_source_priority("native", &ctx.source_priority);
    for dep in &asset.dependencies_mods {
        if is_version_compatible(&dep.version_requirement, ctx.game_version.as_deref()) {
            merge_constraint(
                &mut constraints,
                &mut shadowed,
                "dependencies",
                normalize_package_id(&dep.package_id),
                "native",
                native_p,
                true,
            );
            for alt in &dep.alternatives {
                merge_constraint(
                    &mut constraints,
                    &mut shadowed,
                    "dependencies",
                    normalize_package_id(alt),
                    "native",
                    native_p,
                    true,
                );
            }
        }
    }
    for after in &asset.load_after_mods {
        if is_version_compatible(&after.version_requirement, ctx.game_version.as_deref()) {
            merge_constraint(
                &mut constraints,
                &mut shadowed,
                "load_after",
                normalize_package_id(&after.package_id),
                "native",
                native_p,
                after.is_force,
            );
        }
    }
    for before in &asset.load_before_mods {
        if is_version_compatible(&before.version_requirement, ctx.game_version.as_deref()) {
            merge_constraint(
                &mut constraints,
                &mut shadowed,
                "load_before",
                normalize_package_id(&before.package_id),
                "native",
                native_p,
                before.is_force,
            );
        }
    }

    // 2. Community & 3. User
    let ext_sources: &[(
        &str,
        &IndexMap<String, ExternalModRuleSet>,
        &HashSet<String>,
    )] = &[
        (
            "community",
            &ctx.community_rules,
            &ctx.excluded_community_mods,
        ),
        ("user", &ctx.user_rules, &ctx.excluded_user_mods),
    ];
    for &(src_name, rule_map, excluded) in ext_sources {
        if excluded.contains(&pkg_id) {
            continue;
        }
        if let Some(rules) = rule_map.get(&pkg_id) {
            let p_idx = get_source_priority(src_name, &ctx.source_priority);
            for t in &rules.load_after {
                merge_constraint(
                    &mut constraints,
                    &mut shadowed,
                    "load_after",
                    normalize_package_id(t),
                    src_name,
                    p_idx,
                    false,
                );
            }
            for t in &rules.load_before {
                merge_constraint(
                    &mut constraints,
                    &mut shadowed,
                    "load_before",
                    normalize_package_id(t),
                    src_name,
                    p_idx,
                    false,
                );
            }
            if rules.load_top && p_idx < abs_priority {
                abs_priority = p_idx;
                abs_type = Some("top".to_string());
            } else if rules.load_bottom && p_idx < abs_priority {
                abs_priority = p_idx;
                abs_type = Some("bottom".to_string());
            }
        }
    }

    // 4. Dynamic 規則（依 (priority, rule_id) 升序）
    let mut matching_dyn: Vec<&DynamicRule> = ctx
        .dynamic_rules
        .iter()
        .filter(|r| r.enabled && !r.filters.is_empty())
        .filter(|r| {
            let is_or = r.logic.eq_ignore_ascii_case("OR");
            if is_or {
                r.filters
                    .iter()
                    .any(|f| match_condition(asset, user_meta, f))
            } else {
                r.filters
                    .iter()
                    .all(|f| match_condition(asset, user_meta, f))
            }
        })
        .collect();
    matching_dyn.sort_by(|a, b| a.priority.cmp(&b.priority).then(a.rule_id.cmp(&b.rule_id)));

    let dyn_p = get_source_priority("dynamic", &ctx.source_priority);
    for rule in matching_dyn {
        for t in &rule.load_after {
            merge_constraint(
                &mut constraints,
                &mut shadowed,
                "load_after",
                normalize_package_id(t),
                "dynamic",
                dyn_p,
                false,
            );
        }
        for t in &rule.load_before {
            merge_constraint(
                &mut constraints,
                &mut shadowed,
                "load_before",
                normalize_package_id(t),
                "dynamic",
                dyn_p,
                false,
            );
        }
        if let Some(ws) = rule.weight_set {
            base_weight = ws.clamp(POSITION_WEIGHT_MIN, POSITION_WEIGHT_MAX);
            dynamic_weight_touched = true;
        }
        if let Some(shift) = rule.weight_shift {
            weight_shift += shift.clamp(-POSITION_WEIGHT_MAX, POSITION_WEIGHT_MAX);
            dynamic_weight_touched = true;
        }
        if let Some(pos) = rule.absolute_position.as_deref()
            && matches!(pos, "top" | "bottom")
            && dyn_p < abs_priority
        {
            abs_priority = dyn_p;
            abs_type = Some(pos.to_string());
        }
    }

    // 5. Builtin（優先級 -1）
    if pkg_id == "rimcrow.companion" && -1 < abs_priority {
        abs_type = Some("bottom".to_string());
    }

    let raw_final = base_weight + weight_shift;
    let final_weight = match abs_type.as_deref() {
        Some("top") => POSITION_WEIGHT_TOP,
        Some("bottom") => POSITION_WEIGHT_BOTTOM,
        _ if dynamic_weight_touched => raw_final.clamp(POSITION_WEIGHT_MIN, POSITION_WEIGHT_MAX),
        _ => raw_final,
    };

    let mut dependencies = Vec::new();
    let mut load_after = Vec::new();
    let mut load_before = Vec::new();
    for ((cat, _), c) in constraints {
        match cat.as_str() {
            "dependencies" => dependencies.push(c),
            "load_after" => load_after.push(c),
            "load_before" => load_before.push(c),
            _ => {}
        }
    }

    let language_pack_owners = ctx
        .user_rules
        .get(&pkg_id)
        .and_then(|r| r.language_pack_owners.clone());
    ResolvedModRules {
        package_id: pkg_id,
        dependencies,
        load_after,
        load_before,
        shadowed_rules: shadowed,
        base_weight,
        weight_shift,
        final_weight,
        absolute_type: abs_type,
        user_mod_type: user_meta.and_then(|m| m.user_mod_type.clone()),
        language_pack_owners,
    }
}
