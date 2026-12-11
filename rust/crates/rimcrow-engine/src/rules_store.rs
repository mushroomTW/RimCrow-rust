//! 社群規則庫與使用者規則檔載入（對齊 `backend/managers/mgr_rules.py` 的
//! `_load_community_rules`／`prepare_community_rules`／`_load_user_rules`／`load_all`
//! 與 `get_effective_mod_rules` 對社群、使用者規則的讀取方式）。

use crate::EngineError;
use crate::rules::{
    DynamicRule, ExternalModRuleSet, LanguagePackOwners, POSITION_WEIGHT_MAX, POSITION_WEIGHT_MIN,
    RuleCondition, RuleContext,
};
use flate2::read::GzDecoder;
use indexmap::IndexMap;
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::io::Read;
use std::path::Path;

/// 原版 `RULE_SOURCES`。
pub const RULE_SOURCES: [&str; 5] = ["user", "native", "community", "dynamic", "workshop"];

/// 原版 `_build_default_settings` 中與社群／使用者規則相關的設定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSettings {
    pub community_mod_rules_enabled: bool,
    pub user_mod_rules_enabled: bool,
    pub dynamic_rules_enabled: bool,
    pub excluded_community_mods: Vec<String>,
    pub excluded_user_mods: Vec<String>,
    pub rule_source_priority: Vec<String>,
}

impl Default for RuleSettings {
    fn default() -> Self {
        Self {
            community_mod_rules_enabled: true,
            user_mod_rules_enabled: true,
            dynamic_rules_enabled: true,
            excluded_community_mods: Vec::new(),
            excluded_user_mods: Vec::new(),
            rule_source_priority: RULE_SOURCES.iter().map(|s| s.to_string()).collect(),
        }
    }
}

/// 使用者規則檔內容（`mod_rules` 保留原始 JSON 物件）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UserRulesFile {
    pub mod_rules: Map<String, Value>,
    /// 經 `_sanitize_dynamic_rules` 清理後的動態規則。
    pub dynamic_rules: Vec<DynamicRule>,
    pub settings: RuleSettings,
}

/// Python 真值判斷。
fn py_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// 原版 `_is_rule_value_enabled`：`value is True or str(value).strip().lower() == "true"`。
fn is_rule_value_enabled(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s.trim().eq_ignore_ascii_case("true"),
        _ => false,
    }
}

/// 原版 `prepare_community_rules`：依內容辨識 GZip、以 utf-8-sig 解碼，
/// 接受 `{"rules": {...}, "timestamp": ...}` 包裝格式或裸規則字典。
pub fn prepare_community_rules(path: &Path) -> Result<Map<String, Value>, EngineError> {
    let raw = std::fs::read(path)?;
    let bytes = if raw.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::new();
        GzDecoder::new(raw.as_slice())
            .read_to_end(&mut out)
            .map_err(|_| EngineError::InvalidFormat("GZip 資料檔損壞或不完整".into()))?;
        out
    } else {
        raw
    };
    let text = std::str::from_utf8(&bytes)
        .map_err(|e| EngineError::InvalidFormat(format!("社群規則不是 UTF-8：{e}")))?;
    let data: Value = serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text))?;
    let Value::Object(mut root) = data else {
        return Err(EngineError::InvalidFormat(
            "社群規則根節點必須是物件".into(),
        ));
    };
    let rules = match root.shift_remove("rules") {
        Some(rules) => rules,
        None => {
            root.shift_remove("timestamp");
            Value::Object(root)
        }
    };
    match rules {
        Value::Object(map) if map.values().all(Value::is_object) => Ok(map),
        _ => Err(EngineError::InvalidFormat(
            "社群規則必須是規則物件字典".into(),
        )),
    }
}

/// 原版 `_load_community_rules`：檔案不存在時為空。
pub fn load_community_rules(path: &Path) -> Result<Map<String, Value>, EngineError> {
    if !path.exists() {
        return Ok(Map::new());
    }
    prepare_community_rules(path)
}

/// 原版 `_load_user_rules`：讀 `mod_rules` 與 `settings`；
/// `rule_source_priority` 與 `RULE_SOURCES` 集合不同時重設為預設值。
pub fn load_user_rules(path: &Path) -> Result<UserRulesFile, EngineError> {
    let mut out = UserRulesFile::default();
    if !path.exists() {
        return Ok(out);
    }
    // 原版以 utf-8（非 utf-8-sig）開檔，BOM 會使 json.load 失敗，serde_json 亦同。
    let data: Value = serde_json::from_slice(&std::fs::read(path)?)?;
    let Value::Object(root) = data else {
        return Err(EngineError::InvalidFormat(
            "User rules root is not an object".into(),
        ));
    };
    if let Some(Value::Object(mod_rules)) = root.get("mod_rules") {
        out.mod_rules = mod_rules.clone();
    }
    out.dynamic_rules = sanitize_dynamic_rules(root.get("dynamic_rules"));
    if let Some(Value::Object(s)) = root.get("settings") {
        let st = &mut out.settings;
        if let Some(v) = s.get("community_mod_rules_enabled") {
            st.community_mod_rules_enabled = py_truthy(v);
        }
        if let Some(v) = s.get("user_mod_rules_enabled") {
            st.user_mod_rules_enabled = py_truthy(v);
        }
        if let Some(v) = s.get("dynamic_rules_enabled") {
            st.dynamic_rules_enabled = py_truthy(v);
        }
        if let Some(v) = s.get("excluded_community_mods") {
            st.excluded_community_mods = string_list(v);
        }
        if let Some(v) = s.get("excluded_user_mods") {
            st.excluded_user_mods = string_list(v);
        }
        if let Some(v) = s.get("rule_source_priority") {
            st.rule_source_priority = string_list(v);
        }
    }
    let expected: HashSet<&str> = RULE_SOURCES.into_iter().collect();
    let actual: HashSet<&str> = out
        .settings
        .rule_source_priority
        .iter()
        .map(String::as_str)
        .collect();
    if actual != expected {
        out.settings.rule_source_priority = RuleSettings::default().rule_source_priority;
    }
    Ok(out)
}

/// Python `str(value)`（僅涵蓋 JSON 純量會出現的形式）。
fn py_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        other => other.to_string(),
    }
}

/// Python `int(value)`：布林轉 0/1、浮點截斷、字串去空白後解析整數；失敗回 `None`。
fn py_int(v: &Value) -> Option<i64> {
    match v {
        Value::Bool(b) => Some(i64::from(*b)),
        Value::Number(n) => n.as_i64().or_else(|| {
            n.as_f64()
                .filter(|f| f.is_finite())
                .map(|f| f.trunc() as i64)
        }),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// 原版 `_clamp_int`。
fn clamp_int(v: Option<&Value>, default: i64, min: i64, max: i64) -> i64 {
    v.and_then(py_int).unwrap_or(default).clamp(min, max)
}

/// 原版 `_sanitize_dynamic_rules`：非清單時重設為空，逐條以 `_sanitize_dynamic_rule` 清理，
/// 再依 `get_effective_mod_rules` 的動態規則分支轉成 [`DynamicRule`]。
pub fn sanitize_dynamic_rules(rules: Option<&Value>) -> Vec<DynamicRule> {
    let Some(Value::Array(rules)) = rules else {
        return Vec::new();
    };
    rules
        .iter()
        .enumerate()
        .map(|(idx, rule)| sanitize_dynamic_rule(rule, idx))
        .collect()
}

fn sanitize_dynamic_rule(rule: &Value, idx: usize) -> DynamicRule {
    // 原版缺 rule_id 時補 `dynamic_<uuid 前 8 碼>`（每次不同）；此處改用序號以求可重現。
    let fallback_id = || format!("dynamic_{idx:08x}");
    let mut out = DynamicRule {
        rule_id: fallback_id(),
        enabled: true,
        priority: 100,
        logic: "AND".into(),
        filters: Vec::new(),
        load_after: Vec::new(),
        load_before: Vec::new(),
        weight_set: None,
        weight_shift: None,
        absolute_position: None,
    };
    // 非物件或空物件：原版重設為只有 rule_id／enabled 的空規則，沒有條件因此永不生效。
    let Some(obj) = rule.as_object().filter(|o| !o.is_empty()) else {
        return out;
    };
    if let Some(id) = obj.get("rule_id").filter(|v| py_truthy(v)) {
        out.rule_id = py_str(id);
    }
    out.enabled = obj.get("enabled").is_none_or(py_truthy);
    out.priority = clamp_int(obj.get("priority"), 100, i32::MIN.into(), i32::MAX.into()) as i32;
    let logic = obj
        .get("logic")
        .filter(|v| py_truthy(v))
        .map(py_str)
        .unwrap_or_else(|| "AND".into())
        .to_uppercase();
    out.logic = if logic == "OR" { logic } else { "AND".into() };

    if let Some(Value::Array(filters)) = obj.get("filters") {
        out.filters = filters
            .iter()
            .map(|f| match f.as_object() {
                Some(f) => {
                    let field = f
                        .get("field")
                        .filter(|v| py_truthy(v))
                        .map(py_str)
                        .unwrap_or_default();
                    let field = field.trim();
                    RuleCondition {
                        field: if field == "user_mod_type" {
                            "mod_type".into()
                        } else {
                            field.to_string()
                        },
                        operator: f.get("operator").map(py_str).unwrap_or_default(),
                        value: f.get("value").map(py_str).unwrap_or_default(),
                    }
                }
                // 原版遇到非物件條件會在比對時拋錯；以永不成立的空條件代替。
                None => RuleCondition {
                    field: String::new(),
                    operator: String::new(),
                    value: String::new(),
                },
            })
            .collect();
    }

    let Some(action) = obj.get("action").and_then(Value::as_object) else {
        return out;
    };
    let value = action.get("value");
    // 原版 `_merge_rule`：`str(target_id or "")`，假值視為空目標而略過。
    let target = || value.filter(|v| py_truthy(v)).map(py_str);
    match action.get("type").and_then(Value::as_str) {
        Some("load_after") => out.load_after.extend(target()),
        Some("load_before") => out.load_before.extend(target()),
        Some("weight_set") => {
            out.weight_set = Some(clamp_int(
                value,
                500,
                POSITION_WEIGHT_MIN,
                POSITION_WEIGHT_MAX,
            ))
        }
        Some("weight_shift") => {
            out.weight_shift = Some(clamp_int(
                value,
                0,
                -POSITION_WEIGHT_MAX,
                POSITION_WEIGHT_MAX,
            ))
        }
        Some(pos @ ("top" | "bottom")) => out.absolute_position = Some(pos.into()),
        _ => {}
    }
    out
}

fn string_list(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn object_keys(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_object)
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default()
}

fn top_bottom(entry: &Value) -> (bool, bool) {
    let flag = |key: &str| is_rule_value_enabled(entry.get(key).and_then(|v| v.get("value")));
    (flag("loadTop"), flag("loadBottom"))
}

/// 社群規則條目：`loadAfter`／`loadBefore` 取鍵，`loadTop`／`loadBottom` 取 `value`。
fn community_rule_set(entry: &Value) -> ExternalModRuleSet {
    let (load_top, load_bottom) = top_bottom(entry);
    ExternalModRuleSet {
        load_after: object_keys(entry.get("loadAfter")),
        load_before: object_keys(entry.get("loadBefore")),
        load_top,
        load_bottom,
        language_pack_owners: None,
    }
}

/// 原版 `_get_user_rule_override`：`owners` 非清單時視為單一值。
fn language_pack_owners(entry: &Value) -> Option<LanguagePackOwners> {
    let obj = entry.get("languagePackOwners")?.as_object()?;
    let values: Vec<&Value> = match obj.get("owners") {
        None => Vec::new(),
        Some(Value::Array(a)) => a.iter().collect(),
        Some(v) => vec![v],
    };
    let owners = values
        .into_iter()
        .filter_map(|v| match v {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .collect();
    Some(LanguagePackOwners {
        owners,
        replace: obj.get("replace").is_some_and(py_truthy),
    })
}

/// 使用者規則條目：關係取自 `rules`（舊格式則為條目本身），置頂／置底與
/// `languagePackOwners` 取自條目頂層。`with_rules` 為假時只保留語言包覆寫，
/// 因為原版語言包歸屬不受使用者規則總開關影響。
fn user_rule_set(entry: &Value, with_rules: bool) -> ExternalModRuleSet {
    let mut set = ExternalModRuleSet {
        language_pack_owners: language_pack_owners(entry),
        ..Default::default()
    };
    let rules = entry.get("rules").unwrap_or(entry);
    if with_rules && rules.is_object() {
        set.load_after = object_keys(rules.get("loadAfter"));
        set.load_before = object_keys(rules.get("loadBefore"));
        (set.load_top, set.load_bottom) = top_bottom(entry);
    }
    set
}

/// 依原版開關與排除清單組成 `RuleContext` 的社群／使用者規則部分。
pub fn apply_rule_files(
    ctx: &mut RuleContext,
    community: &Map<String, Value>,
    user: &UserRulesFile,
) {
    let s = &user.settings;
    ctx.source_priority = s.rule_source_priority.clone();
    ctx.excluded_community_mods = s.excluded_community_mods.iter().cloned().collect();
    ctx.excluded_user_mods = s.excluded_user_mods.iter().cloned().collect();
    ctx.community_rules = if s.community_mod_rules_enabled {
        community
            .iter()
            .map(|(k, v)| (k.clone(), community_rule_set(v)))
            .collect()
    } else {
        IndexMap::new()
    };
    ctx.dynamic_rules = if s.dynamic_rules_enabled {
        user.dynamic_rules.clone()
    } else {
        Vec::new()
    };
    ctx.user_rules = user
        .mod_rules
        .iter()
        .map(|(k, v)| (k.clone(), user_rule_set(v, s.user_mod_rules_enabled)))
        .collect();
}

/// 原版 `load_all`：社群與使用者規則各自載入，一方失敗不影響另一方；
/// 失敗的一方回到空白基線，錯誤訊息回傳給呼叫端顯示。
pub fn load_rule_context(
    community_path: &Path,
    user_path: &Path,
    game_version: Option<String>,
) -> (RuleContext, Vec<String>) {
    let mut errors = Vec::new();
    let community = load_community_rules(community_path).unwrap_or_else(|e| {
        errors.push(format!("載入社群規則失敗：{e}"));
        Map::new()
    });
    let user = load_user_rules(user_path).unwrap_or_else(|e| {
        errors.push(format!("載入使用者規則失敗：{e}"));
        UserRulesFile::default()
    });
    let mut ctx = RuleContext {
        game_version,
        ..Default::default()
    };
    apply_rule_files(&mut ctx, &community, &user);
    (ctx, errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use serde_json::json;
    use std::io::Write;

    fn write(dir: &Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, bytes).unwrap();
        p
    }

    #[test]
    fn community_wrapped_bare_gzip_and_bom() {
        let dir = tempfile::tempdir().unwrap();
        let wrapped =
            json!({"timestamp": 1700000000, "rules": {"a.mod": {"loadAfter": {"b.mod": {}}}}});
        let p = write(dir.path(), "w.json", wrapped.to_string().as_bytes());
        assert_eq!(prepare_community_rules(&p).unwrap().len(), 1);

        // 裸規則字典：排除 timestamp 鍵
        let bare = json!({"timestamp": 1, "a.mod": {}, "c.mod": {}});
        let p = write(dir.path(), "b.json", bare.to_string().as_bytes());
        let keys: Vec<_> = prepare_community_rules(&p)
            .unwrap()
            .keys()
            .cloned()
            .collect();
        assert_eq!(keys, ["a.mod", "c.mod"]);

        // utf-8-sig
        let mut bom = b"\xef\xbb\xbf".to_vec();
        bom.extend_from_slice(bare.to_string().as_bytes());
        let p = write(dir.path(), "bom.json", &bom);
        assert_eq!(prepare_community_rules(&p).unwrap().len(), 2);

        // 依內容辨識 GZip，與副檔名無關
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(wrapped.to_string().as_bytes()).unwrap();
        let p = write(dir.path(), "gz.json", &enc.finish().unwrap());
        assert_eq!(prepare_community_rules(&p).unwrap().len(), 1);

        // 合法空規則
        let p = write(dir.path(), "e.json", br#"{"rules": {}}"#);
        assert!(prepare_community_rules(&p).unwrap().is_empty());
    }

    #[test]
    fn community_rejects_invalid_shapes() {
        let dir = tempfile::tempdir().unwrap();
        for (name, body) in [
            ("arr.json", "[]"),
            ("val.json", r#"{"a.mod": 1}"#),
            ("rules.json", r#"{"rules": []}"#),
        ] {
            let p = write(dir.path(), name, body.as_bytes());
            assert!(prepare_community_rules(&p).is_err(), "{name}");
        }
        assert!(
            load_community_rules(&dir.path().join("missing.json"))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn user_rules_settings_and_priority_reset() {
        let dir = tempfile::tempdir().unwrap();
        let body = json!({
            "mod_rules": {"a.mod": {"loadAfter": {"b.mod": {}}}},
            "dynamic_rules": [],
            "settings": {
                "community_mod_rules_enabled": 0,
                "excluded_user_mods": ["x.mod"],
                "rule_source_priority": ["native", "user", "community", "dynamic", "workshop"]
            }
        });
        let p = write(dir.path(), "u.json", body.to_string().as_bytes());
        let u = load_user_rules(&p).unwrap();
        assert!(!u.settings.community_mod_rules_enabled);
        assert!(u.settings.user_mod_rules_enabled);
        assert_eq!(u.settings.excluded_user_mods, ["x.mod"]);
        assert_eq!(u.settings.rule_source_priority[0], "native");
        assert_eq!(u.mod_rules.len(), 1);

        // 來源集合與 RULE_SOURCES 不同時重設；mod_rules 非物件時視為空
        let body =
            json!({"mod_rules": [], "settings": {"rule_source_priority": ["user", "native"]}});
        let p = write(dir.path(), "u2.json", body.to_string().as_bytes());
        let u = load_user_rules(&p).unwrap();
        assert!(u.mod_rules.is_empty());
        assert_eq!(u.settings, RuleSettings::default());

        // 根節點非物件、BOM（原版以 utf-8 開檔）皆失敗
        let p = write(dir.path(), "u3.json", b"[]");
        assert!(load_user_rules(&p).is_err());
        let p = write(dir.path(), "u4.json", b"\xef\xbb\xbf{}");
        assert!(load_user_rules(&p).is_err());
        assert_eq!(
            load_user_rules(&dir.path().join("none.json")).unwrap(),
            UserRulesFile::default()
        );
    }

    #[test]
    fn apply_converts_entries_like_get_effective_mod_rules() {
        let community = json!({
            "a.mod": {
                "loadAfter": {"b.mod": {"comment": "x"}},
                "loadBefore": {"c.mod": {}},
                "loadTop": {"value": " TRUE "},
                "loadBottom": {"value": true}
            }
        });
        let user = UserRulesFile {
            mod_rules: json!({
                // 新格式：關係在 rules 內，置底在條目頂層
                "a.mod": {"rules": {"loadAfter": {"d.mod": {}}}, "loadBottom": {"value": true}},
                // 舊格式：條目本身即規則
                "e.mod": {"loadBefore": {"f.mod": {}}, "loadTop": {"value": "false"}},
                "pack.mod": {"languagePackOwners": {"owners": "Owner.Mod", "replace": 1}}
            })
            .as_object()
            .unwrap()
            .clone(),
            dynamic_rules: Vec::new(),
            settings: RuleSettings::default(),
        };
        let mut ctx = RuleContext::default();
        apply_rule_files(&mut ctx, community.as_object().unwrap(), &user);

        let c = &ctx.community_rules["a.mod"];
        assert_eq!(c.load_after, ["b.mod"]);
        assert_eq!(c.load_before, ["c.mod"]);
        assert!(c.load_top && c.load_bottom);

        let ua = &ctx.user_rules["a.mod"];
        assert_eq!(ua.load_after, ["d.mod"]);
        assert!(!ua.load_top && ua.load_bottom);
        let ue = &ctx.user_rules["e.mod"];
        assert_eq!(ue.load_before, ["f.mod"]);
        assert!(!ue.load_top);
        assert_eq!(
            ctx.user_rules["pack.mod"].language_pack_owners,
            Some(LanguagePackOwners {
                owners: vec!["Owner.Mod".into()],
                replace: true
            })
        );
    }

    #[test]
    fn disabled_switches_keep_language_pack_overrides() {
        let community = json!({"a.mod": {"loadAfter": {"b.mod": {}}}});
        let user = UserRulesFile {
            mod_rules: json!({
                "p.mod": {
                    "loadAfter": {"b.mod": {}},
                    "languagePackOwners": {"owners": ["o.mod"], "replace": false}
                }
            })
            .as_object()
            .unwrap()
            .clone(),
            dynamic_rules: Vec::new(),
            settings: RuleSettings {
                community_mod_rules_enabled: false,
                user_mod_rules_enabled: false,
                excluded_community_mods: vec!["z.mod".into()],
                ..Default::default()
            },
        };
        let mut ctx = RuleContext::default();
        apply_rule_files(&mut ctx, community.as_object().unwrap(), &user);
        assert!(ctx.community_rules.is_empty());
        assert!(ctx.excluded_community_mods.contains("z.mod"));
        let p = &ctx.user_rules["p.mod"];
        assert!(p.load_after.is_empty());
        assert_eq!(p.language_pack_owners.as_ref().unwrap().owners, ["o.mod"]);
    }

    #[test]
    fn load_rule_context_isolates_failures() {
        let dir = tempfile::tempdir().unwrap();
        let bad = write(dir.path(), "c.json", b"not json");
        let user = write(
            dir.path(),
            "u.json",
            br#"{"mod_rules": {"a.mod": {"loadTop": {"value": true}}}}"#,
        );
        let (ctx, errors) = load_rule_context(&bad, &user, Some("1.6".into()));
        assert_eq!(errors.len(), 1);
        assert!(ctx.community_rules.is_empty());
        assert!(ctx.user_rules["a.mod"].load_top);
        assert_eq!(ctx.game_version.as_deref(), Some("1.6"));
    }

    #[test]
    fn dynamic_rules_sanitized_like_original() {
        let raw = json!([
            {
                "rule_id": "r1", "priority": " 7 ", "logic": "or",
                "filters": [{"field": " user_mod_type ", "operator": "equals", "value": "LanguagePack"}],
                "action": {"type": "weight_set", "value": 5000}
            },
            {"rule_id": "r2", "priority": "x", "logic": "XOR", "enabled": 0,
             "filters": [{"field": "tags", "operator": "contains", "value": 3}],
             "action": {"type": "weight_shift", "value": "abc"}},
            {"priority": 2.9, "filters": ["bad"], "action": {"type": "load_after", "value": "A.Mod"}},
            {"rule_id": "r4", "filters": [], "action": {"type": "load_before", "value": null}},
            {"rule_id": "r5", "action": {"type": "bottom"}},
            {"rule_id": "r6", "action": {"type": "weight_shift", "value": -5000}},
            "not a rule",
            {}
        ]);
        let rules = sanitize_dynamic_rules(Some(&raw));
        assert_eq!(rules.len(), 8);

        let r1 = &rules[0];
        assert_eq!(
            (r1.priority, r1.logic.as_str(), r1.enabled),
            (7, "OR", true)
        );
        assert_eq!(r1.filters[0].field, "mod_type");
        assert_eq!(r1.weight_set, Some(POSITION_WEIGHT_MAX));

        let r2 = &rules[1];
        assert_eq!(
            (r2.priority, r2.logic.as_str(), r2.enabled),
            (100, "AND", false)
        );
        assert_eq!(r2.filters[0].value, "3");
        assert_eq!(r2.weight_shift, Some(0));

        // 缺 rule_id 補上；浮點 priority 截斷；非物件條件永不成立
        let r3 = &rules[2];
        assert_eq!(r3.rule_id, "dynamic_00000002");
        assert_eq!(r3.priority, 2);
        assert_eq!(r3.filters[0].field, "");
        assert_eq!(r3.load_after, ["A.Mod"]);

        assert!(rules[3].load_before.is_empty());
        assert_eq!(rules[4].absolute_position.as_deref(), Some("bottom"));
        assert_eq!(rules[5].weight_shift, Some(-POSITION_WEIGHT_MAX));
        for r in &rules[6..] {
            assert!(r.enabled && r.filters.is_empty());
        }

        assert!(sanitize_dynamic_rules(Some(&json!({"a": 1}))).is_empty());
        assert!(sanitize_dynamic_rules(None).is_empty());
    }

    #[test]
    fn dynamic_rules_switch_from_user_rules_file() {
        let dir = tempfile::tempdir().unwrap();
        let rule = json!({"rule_id": "d", "filters": [{"field": "name", "operator": "contains", "value": "x"}],
                          "action": {"type": "top"}});
        let on = write(
            dir.path(),
            "on.json",
            json!({"dynamic_rules": [rule]}).to_string().as_bytes(),
        );
        let (ctx, _) = load_rule_context(&dir.path().join("none"), &on, None);
        assert_eq!(ctx.dynamic_rules.len(), 1);
        assert_eq!(
            ctx.dynamic_rules[0].absolute_position.as_deref(),
            Some("top")
        );

        let off = write(
            dir.path(),
            "off.json",
            json!({"dynamic_rules": [rule], "settings": {"dynamic_rules_enabled": false}})
                .to_string()
                .as_bytes(),
        );
        let (ctx, _) = load_rule_context(&dir.path().join("none"), &off, None);
        assert!(ctx.dynamic_rules.is_empty());
    }
}
