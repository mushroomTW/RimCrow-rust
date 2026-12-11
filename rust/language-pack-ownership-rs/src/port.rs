//! `backend/load_order/language_pack_ownership.py` 的 Rust 移植。
//!
//! 只改 `src/port.rs`；改簽名後執行 `rust-anything refresh`，再以 `rust-anything diff` 對照錄製結果。

#![forbid(unsafe_code)]

use serde_json::{Map, Value, json};
use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};

/// Python `str.strip()`：空白比 Rust 的 White_Space 多出 U+001C..U+001F。
fn py_strip(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

/// Python `str.isprintable`（單一非 ASCII 字元）。
fn py_isprintable(c: char) -> bool {
    use GeneralCategory as G;
    #[rustfmt::skip]
    const HIDDEN: [G; 8] = [G::Control, G::Format, G::Surrogate, G::PrivateUse, G::Unassigned,
        G::LineSeparator, G::ParagraphSeparator, G::SpaceSeparator];
    !HIDDEN.contains(&c.general_category())
}

/// Python `repr(str)`。
fn py_repr_str(s: &str) -> String {
    let quote = ['\'', '"'][usize::from(s.contains('\'') && !s.contains('"'))];
    let mut out = quote.to_string();
    for c in s.chars() {
        let n = c as u32;
        match c {
            '\\' | '\t' | '\n' | '\r' => out.extend(c.escape_default()),
            _ if c == quote => out.extend(['\\', c]),
            _ if n >= 0x20 && n != 0x7f && (c.is_ascii() || py_isprintable(c)) => out.push(c),
            _ if n <= 0xff => out.push_str(&format!("\\x{n:02x}")),
            _ if n <= 0xffff => out.push_str(&format!("\\u{n:04x}")),
            _ => out.push_str(&format!("\\U{n:08x}")),
        }
    }
    out.push(quote);
    out
}

/// Python `repr(float)`：最短往返位數，指數小於 -4 或大於等於 16 時用科學記號。
fn py_repr_float(f: f64) -> String {
    let sci = format!("{:e}", f.abs());
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let digits = mantissa.replace('.', "");
    let body = if !(-4..16).contains(&exp) {
        let exp_sign = if exp < 0 { '-' } else { '+' };
        format!("{mantissa}e{exp_sign}{:02}", exp.abs())
    } else if exp < 0 {
        format!("0.{}{digits}", "0".repeat((-exp - 1) as usize))
    } else {
        let int_len = (exp + 1) as usize;
        let padded = format!("{digits:0<int_len$}");
        let (int_part, frac) = padded.split_at(int_len);
        format!("{int_part}.{}", if frac.is_empty() { "0" } else { frac })
    };
    format!("{}{body}", if f.is_sign_negative() { "-" } else { "" })
}

fn py_repr_value(v: &Value) -> String {
    match v {
        Value::String(s) => py_repr_str(s),
        _ => py_str_value(v),
    }
}

/// Python `str()` 套用在 `json.loads` 產生的值上。
fn py_str_value(v: &Value) -> String {
    match v {
        Value::Null => "None".to_string(),
        Value::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        Value::Number(n) if !n.is_f64() => n.to_string(),
        Value::Number(n) => py_repr_float(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => s.clone(),
        Value::Array(items) => {
            let inner: Vec<String> = items.iter().map(py_repr_value).collect();
            format!("[{}]", inner.join(", "))
        }
        Value::Object(map) if big_int(v).is_some() => {
            map["$int"].as_str().unwrap_or_default().into()
        }
        Value::Object(map) => {
            let inner: Vec<String> = map
                .iter()
                .map(|(k, x)| format!("{}: {}", py_repr_str(k), py_repr_value(x)))
                .collect();
            format!("{{{}}}", inner.join(", "))
        }
    }
}

/// 超出 i64 的 Python `int` 由 bridge 包成 `{"$int": "<十進位>"}`，視為整數純量。
fn big_int(v: &Value) -> Option<&str> {
    match v {
        Value::Object(map) if map.len() == 1 => map.get("$int")?.as_str(),
        _ => None,
    }
}

/// `str(value or "")`：假值（None、False、0、空字串、空容器）得空字串。
fn py_str_or_empty(v: &Value) -> String {
    let falsy = match v {
        Value::Null => true,
        Value::Bool(b) => !b,
        Value::Number(n) => n.as_f64() == Some(0.0),
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
    };
    if falsy {
        String::new()
    } else {
        py_str_value(v)
    }
}

/// Python 3.11（Unicode 14）每組十進位數字（Nd）的 0；每組為 10 個連續字元。
const DECIMAL_ZEROS: [u32; 66] = [
    0x30, 0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66,
    0xde6, 0xe50, 0xed0, 0xf20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946, 0x19d0, 0x1a80, 0x1a90,
    0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0, 0xff10,
    0x104a0, 0x10d30, 0x11066, 0x110f0, 0x11136, 0x111d0, 0x112f0, 0x11450, 0x114d0, 0x11650,
    0x116c0, 0x11730, 0x118e0, 0x11950, 0x11c50, 0x11d50, 0x11da0, 0x16a60, 0x16ac0, 0x16b50,
    0x1d7ce, 0x1d7d8, 0x1d7e2, 0x1d7ec, 0x1d7f6, 0x1e140, 0x1e2f0, 0x1e950, 0x1fbf0,
];

/// Python `int()` 認得的十進位數字值；不是則為 `None`。
fn decimal_value(c: char) -> Option<u32> {
    let n = c as u32;
    let i = DECIMAL_ZEROS.partition_point(|z| *z <= n).checked_sub(1)?;
    let value = n - DECIMAL_ZEROS[i];
    (value < 10).then_some(value)
}

/// 原版在 `wide_detection=None` 時讀 `settings.config.wide_language_pack_detection`；
/// 此單元無法讀 Python 設定，採其預設值（錄製環境的 `data/config.json` 亦為 `false`）。
const WIDE_DETECTION_SETTING: bool = false;

const HARD_NOISE_IDS: [&str; 3] = [
    "brrainz.harmony",
    "unlimitedhugs.hugslib",
    "ludeon.rimworld",
];

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_f64() => "float",
        Value::Number(_) => "int",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) if big_int(v).is_some() => "int",
        Value::Object(_) => "dict",
    }
}

/// Python `obj.get(key)`：不是 dict 時拋出 `AttributeError`。
fn get<'a>(obj: &'a Value, key: &str) -> Result<&'a Value, String> {
    match obj {
        Value::Object(map) if big_int(obj).is_none() => Ok(map.get(key).unwrap_or(&Value::Null)),
        other => Err(format!(
            "AttributeError: '{}' object has no attribute 'get'",
            type_name(other)
        )),
    }
}

/// Python `x or {}`。
fn or_empty(v: &Value) -> Value {
    if truthy(v) {
        v.clone()
    } else {
        Value::Object(Map::new())
    }
}

/// `normalize_text`：`str(value or "").strip()`。
fn normalize_text(v: &Value) -> String {
    py_strip(&py_str_or_empty(v)).to_string()
}

/// `normalize_package_id`：轉小寫並去掉一個 `_steam`／`_local` 後綴。
fn normalize_package_id(v: &Value) -> String {
    normalize_id_text(&normalize_text(v).to_lowercase())
}

fn normalize_id_text(text: &str) -> String {
    let text = py_strip(text).to_lowercase();
    match text
        .strip_suffix("_steam")
        .or_else(|| text.strip_suffix("_local"))
    {
        Some(rest) => rest.to_string(),
        None => text,
    }
}

/// `build_steam_package_token`（`backend/load_order/package_tokens.py`）。
fn build_steam_package_token(package_id: &str) -> String {
    let token = py_strip(package_id).to_lowercase();
    let canonical = match token
        .strip_suffix("_steam")
        .or_else(|| token.strip_suffix("_local"))
    {
        Some(rest) => normalize_id_text(rest),
        None => normalize_id_text(&token),
    };
    if canonical.is_empty() {
        canonical
    } else {
        format!("{canonical}_steam")
    }
}

/// Python `int(text)` 是否為正數；無法解析時（`ValueError`）回傳 `None`。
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
fn int_count_sign(v: &Value) -> Result<i8, String> {
    if !truthy(v) {
        return Ok(0);
    }
    Ok(match v {
        Value::Bool(_) => 1,
        Value::Number(n) => match n.as_f64() {
            Some(f) if n.is_f64() => f.trunc().partial_cmp(&0.0).map_or(0, |o| o as i8),
            Some(f) => f.partial_cmp(&0.0).map_or(0, |o| o as i8),
            None => 0,
        },
        Value::String(s) => py_int_text_sign(s).unwrap_or(0),
        Value::Object(_) => match big_int(v) {
            Some(text) => py_int_text_sign(text).unwrap_or(0),
            None => 0,
        },
        _ => 0,
    })
}

fn effective_mod_type(r#mod: &Value, wide_detection: Option<bool>) -> Result<String, String> {
    let r#mod = or_empty(r#mod);
    let user_mod_type = normalize_text(get(&r#mod, "user_mod_type")?);
    if !user_mod_type.is_empty() {
        return Ok(user_mod_type);
    }
    let mod_type = normalize_text(get(&r#mod, "mod_type")?);
    if mod_type == "LanguagePack" {
        return Ok(mod_type);
    }
    if wide_detection.is_none() && get(&r#mod, "is_language_pack")? == &Value::Bool(true) {
        return Ok("LanguagePack".into());
    }
    if wide_detection.unwrap_or(WIDE_DETECTION_SETTING) {
        let stats = or_empty(get(&r#mod, "file_stats")?);
        let lang_xml = int_count_sign(get(&stats, "lang_xml")?)?;
        let mut others_zero = true;
        for key in ["code_dll", "image", "audio", "game_xml"] {
            others_zero &= int_count_sign(get(&stats, key)?)? == 0;
        }
        if lang_xml > 0 && others_zero {
            return Ok("LanguagePack".into());
        }
    }
    Ok(if mod_type.is_empty() {
        "Unknown".into()
    } else {
        mod_type
    })
}

fn is_language_pack(r#mod: &Value, wide_detection: Option<bool>) -> Result<bool, String> {
    Ok(effective_mod_type(r#mod, wide_detection)? == "LanguagePack")
}

/// `_is_hard_noise`：原版在此與 `_is_core_or_dlc` 各再正規化一次（每次都可能再去掉一個後綴）。
fn is_hard_noise(package_id: &str) -> bool {
    let once = normalize_id_text(package_id);
    let twice = normalize_id_text(&once);
    HARD_NOISE_IDS.contains(&once.as_str())
        || twice == "ludeon.rimworld"
        || twice.starts_with("ludeon.rimworld.")
}

/// `_extract_rule_package_ids`：`for rule in rules or []`，字串與 dict 會逐一迭代（皆非 dict 而略過）。
fn extract_rule_package_ids(rules: &Value) -> Result<Vec<String>, String> {
    let items: &[Value] = match rules {
        Value::Array(items) => items,
        _ if !truthy(rules) => &[],
        Value::String(_) | Value::Object(_) if big_int(rules).is_none() => &[],
        other => {
            return Err(format!(
                "TypeError: '{}' object is not iterable",
                type_name(other)
            ));
        }
    };
    let mut result: Vec<String> = Vec::new();
    for rule in items
        .iter()
        .filter(|r| r.is_object() && big_int(r).is_none())
    {
        let mut raw = get(rule, "package_id")?;
        if !truthy(raw) {
            raw = get(rule, "target_id")?;
        }
        let package_id = normalize_package_id(raw);
        if !package_id.is_empty() && !result.contains(&package_id) {
            result.push(package_id);
        }
    }
    Ok(result)
}

fn candidate_ids_from_mod(r#mod: &Value, category: &str) -> Result<Vec<String>, String> {
    let rules = or_empty(get(r#mod, "rules")?);
    if big_int(&rules).is_none()
        && let Value::Object(map) = &rules
        && let Some(list @ Value::Array(_)) = map.get(category)
    {
        return extract_rule_package_ids(list);
    }
    match category {
        "dependencies" => extract_rule_package_ids(get(r#mod, "dependencies_mods")?),
        _ => extract_rule_package_ids(get(r#mod, "load_after_mods")?),
    }
}

/// `_get_user_rule_override`：回傳（覆寫擁有者、是否取代自動判定）。
fn user_rule_override(
    user_mod_rules: &Value,
    package_id: &str,
) -> Result<(Vec<String>, bool), String> {
    if !truthy(user_mod_rules) {
        return Ok((Vec::new(), false));
    }
    let rule = match user_mod_rules {
        Value::Object(map) if big_int(user_mod_rules).is_none() => {
            or_empty(map.get(package_id).unwrap_or(&Value::Object(Map::new())))
        }
        other => get(other, package_id)?.clone(),
    };
    let raw = get(&rule, "languagePackOwners")?;
    let Value::Object(raw_map) = raw else {
        return Ok((Vec::new(), false));
    };
    if big_int(raw).is_some() {
        return Ok((Vec::new(), false));
    }
    let replace = truthy(raw_map.get("replace").unwrap_or(&Value::Null));
    let owners = raw_map
        .get("owners")
        .cloned()
        .unwrap_or(Value::Array(Vec::new()));
    let values = match owners {
        Value::Array(items) => items,
        other => vec![other],
    };
    let mut ids: Vec<String> = Vec::new();
    for owner in &values {
        let id = normalize_package_id(owner);
        if !id.is_empty() && !ids.contains(&id) {
            ids.push(id);
        }
    }
    let replace = replace && !ids.is_empty();
    Ok((ids, replace))
}

struct Candidate {
    package_id: String,
    flags: Vec<&'static str>,
    is_hard_noise: bool,
    is_language_pack_target: bool,
    is_installed: bool,
}

impl Candidate {
    fn has(&self, flag: &str) -> bool {
        self.flags.contains(&flag)
    }
}

/// `_build_candidate`（名稱相似度只在預設關閉的決勝流程使用，不影響輸出，故不計算）。
fn build_candidate(
    package_id: &str,
    flags: Vec<&'static str>,
    asset_index: &Value,
    wide_detection: Option<bool>,
) -> Result<Candidate, String> {
    let empty = Value::Object(Map::new());
    let target = match asset_index {
        Value::Object(map) if big_int(asset_index).is_none() => {
            map.get(package_id).unwrap_or(&empty)
        }
        other => get(other, package_id)?,
    };
    let is_language_pack_target = is_language_pack(target, wide_detection)?;
    // 原版接著呼叫 `target.get("name")`，target 不是 dict 時在此拋出。
    get(target, "name")?;
    Ok(Candidate {
        package_id: package_id.to_string(),
        flags,
        is_hard_noise: is_hard_noise(package_id),
        is_language_pack_target,
        is_installed: truthy(target),
    })
}

/// `_resolve_candidate_set`：回傳（擁有者索引、關係類型、信心）。
fn resolve_candidate_set(candidates: &[&Candidate]) -> (Vec<usize>, &'static str, &'static str) {
    if let [only] = candidates {
        let confidence = if only.has("user_override") {
            "high"
        } else if !only.is_installed {
            "low"
        } else if only.has("dependency") {
            "high"
        } else {
            "medium"
        };
        return (vec![0], "single", confidence);
    }
    let pick = |flag: &str| -> Vec<usize> {
        (0..candidates.len())
            .filter(|&i| candidates[i].has(flag))
            .collect()
    };
    let (dependency, load_after) = (pick("dependency"), pick("load_after"));
    if !candidates.iter().any(|c| c.is_installed) {
        return ((0..candidates.len()).collect(), "multiple", "low");
    }
    match (dependency.len(), load_after.len()) {
        (1, _) => (dependency, "single", "high"),
        (0, 1) => (load_after, "single", "medium"),
        (n, _) if n > 1 => (dependency, "multiple", "medium"),
        (_, n) if n > 1 => (load_after, "multiple", "medium"),
        _ => (Vec::new(), "unknown", "unknown"),
    }
}

fn owner_rows(ids: &[&str]) -> Value {
    Value::Array(ids.iter().map(|id| json!({"package_id": id})).collect())
}

fn finalize(
    owners: &[&str],
    relation: &str,
    confidence: &str,
    analyzed: (&[&str], &str, &str),
) -> Value {
    json!({
        "owners": owner_rows(owners),
        "analyzed_owners": owner_rows(analyzed.0),
        "relation_type": relation,
        "summary_confidence": confidence,
        "analyzed_relation_type": analyzed.1,
        "analyzed_summary_confidence": analyzed.2,
    })
}

fn resolve_for_mod(
    language_pack: &Value,
    asset_index: &Value,
    user_mod_rules: &Value,
    wide_detection: Option<bool>,
) -> Result<Value, String> {
    if !is_language_pack(language_pack, wide_detection)? {
        return Ok(finalize(
            &[],
            "unknown",
            "unknown",
            (&[], "unknown", "unknown"),
        ));
    }
    let mut sources: Vec<(String, Vec<&'static str>)> = Vec::new();
    let mut add = |id: String, flag: &'static str| match sources.iter_mut().find(|(k, _)| *k == id)
    {
        Some((_, flags)) if !flags.contains(&flag) => flags.push(flag),
        Some(_) => {}
        None => sources.push((id, vec![flag])),
    };
    for id in candidate_ids_from_mod(language_pack, "dependencies")? {
        add(id, "dependency");
    }
    for id in candidate_ids_from_mod(language_pack, "load_after")? {
        add(id, "load_after");
    }
    let pack_id = normalize_package_id(get(language_pack, "package_id")?);
    let (override_ids, override_replace) = user_rule_override(user_mod_rules, &pack_id)?;
    for id in &override_ids {
        add(id.clone(), "user_override");
    }
    if sources.is_empty() {
        return Ok(finalize(
            &[],
            "unknown",
            "unknown",
            (&[], "unknown", "unknown"),
        ));
    }
    let analyzed: Vec<Candidate> = sources
        .into_iter()
        .map(|(id, flags)| build_candidate(&id, flags, asset_index, wide_detection))
        .collect::<Result<_, _>>()?;
    let effective: Vec<&Candidate> = analyzed
        .iter()
        .filter(|c| !c.is_hard_noise && !c.is_language_pack_target)
        .collect();
    let (indexes, relation, confidence) = resolve_candidate_set(&effective);
    let analyzed_ids: Vec<&str> = indexes
        .iter()
        .map(|&i| effective[i].package_id.as_str())
        .collect();
    let analyzed_result = (analyzed_ids.as_slice(), relation, confidence);

    if !override_ids.is_empty() {
        for id in &override_ids {
            build_candidate(id, vec!["user_override"], asset_index, wide_detection)?;
        }
        let override_refs: Vec<&str> = override_ids.iter().map(String::as_str).collect();
        let owners: Vec<&str> = if override_replace {
            override_refs
        } else {
            // `_merge_unique_candidates`：以再正規化後的 ID 去重，輸出原 ID。
            let (mut merged, mut seen): (Vec<&str>, Vec<String>) = (Vec::new(), Vec::new());
            for id in analyzed_ids.iter().chain(&override_refs) {
                let key = normalize_id_text(id);
                if !key.is_empty() && !seen.contains(&key) {
                    seen.push(key);
                    merged.push(id);
                }
            }
            merged
        };
        if !owners.is_empty() {
            let relation = if owners.len() == 1 {
                "single"
            } else {
                "multiple"
            };
            return Ok(finalize(&owners, relation, "high", analyzed_result));
        }
    }
    if !analyzed_ids.is_empty() {
        return Ok(finalize(
            &analyzed_ids,
            relation,
            confidence,
            analyzed_result,
        ));
    }
    Ok(finalize(&[], "unknown", "unknown", analyzed_result))
}

/// Port of `get_effective_mod_type` (`backend/load_order/language_pack_ownership.py:45`).
pub fn get_effective_mod_type(
    r#mod: Option<Value>,
    wide_detection: Option<bool>,
) -> Result<String, String> {
    effective_mod_type(&r#mod.unwrap_or(Value::Null), wide_detection)
}

/// Port of `is_language_pack_mod` (`backend/load_order/language_pack_ownership.py:72`).
pub fn is_language_pack_mod(
    r#mod: Option<Value>,
    wide_detection: Option<bool>,
) -> Result<bool, String> {
    is_language_pack(&r#mod.unwrap_or(Value::Null), wide_detection)
}

/// Port of `is_usable_language_pack_ownership` (`backend/load_order/language_pack_ownership.py:76`).
pub fn is_usable_language_pack_ownership(owner_result: Option<Value>) -> Result<bool, String> {
    let owner_result = or_empty(&owner_result.unwrap_or(Value::Null));
    let confidence = normalize_text(get(&owner_result, "summary_confidence")?).to_lowercase();
    Ok(confidence == "high" || confidence == "medium")
}

/// Port of `resolve_language_pack_ownership_for_mod` (`backend/load_order/language_pack_ownership.py:315`).
pub fn resolve_language_pack_ownership_for_mod(
    language_pack: Value,
    asset_index: Value,
    user_mod_rules: Option<Value>,
    wide_detection: Option<bool>,
) -> Result<Value, String> {
    resolve_for_mod(
        &language_pack,
        &asset_index,
        &user_mod_rules.unwrap_or(Value::Null),
        wide_detection,
    )
}

/// Port of `resolve_language_pack_ownership_for_mods` (`backend/load_order/language_pack_ownership.py:406`).
pub fn resolve_language_pack_ownership_for_mods(
    mods: Value,
    user_mod_rules: Option<Value>,
    wide_detection: Option<bool>,
) -> Result<Value, String> {
    // `for mod in mods`：list 取元素、dict 取鍵、字串取字元，其他型別不可迭代。
    let mods: Vec<Value> = match mods {
        Value::Array(items) => items,
        Value::Object(_) if big_int(&mods).is_some() => {
            return Err("TypeError: 'int' object is not iterable".into());
        }
        Value::Object(map) => map.into_iter().map(|(key, _)| Value::String(key)).collect(),
        Value::String(text) => text.chars().map(|c| Value::String(c.into())).collect(),
        other => {
            return Err(format!(
                "TypeError: '{}' object is not iterable",
                type_name(&other)
            ));
        }
    };
    let user_mod_rules = user_mod_rules.unwrap_or(Value::Null);
    let mut index = Map::new();
    for r#mod in &mods {
        let package_id = normalize_package_id(get(r#mod, "package_id")?);
        if package_id.is_empty() {
            continue;
        }
        let field = |key: &str| -> Result<Value, String> {
            let value = get(r#mod, key)?;
            Ok(if truthy(value) {
                value.clone()
            } else {
                json!("")
            })
        };
        let entry = json!({
            "package_id": package_id,
            "name": field("name")?,
            "mod_type": field("mod_type")?,
            "user_mod_type": field("user_mod_type")?,
            "file_stats": or_empty(get(r#mod, "file_stats")?),
            "is_language_pack": is_language_pack(r#mod, wide_detection)?,
        });
        index.insert(package_id, entry);
    }
    let index = Value::Object(index);
    let mut result = Map::new();
    for r#mod in &mods {
        let package_id = normalize_package_id(get(r#mod, "package_id")?);
        if package_id.is_empty() {
            continue;
        }
        if is_language_pack(r#mod, wide_detection)? {
            let owned = resolve_for_mod(r#mod, &index, &user_mod_rules, wide_detection)?;
            result.insert(package_id.clone(), owned);
        }
        let variant = get(r#mod, "coexist_workshop_variant")?;
        if variant.is_object()
            && big_int(variant).is_none()
            && is_language_pack(variant, wide_detection)?
        {
            let owned = resolve_for_mod(variant, &index, &user_mod_rules, wide_detection)?;
            result.insert(build_steam_package_token(&package_id), owned);
        }
    }
    Ok(Value::Object(result))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(extra: Value) -> Value {
        let mut base =
            json!({"package_id": "zh.pack", "name": "中文語言包", "mod_type": "LanguagePack"});
        base.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        base
    }

    #[test]
    fn mod_type_and_int_counts() {
        assert_eq!(get_effective_mod_type(None, None).unwrap(), "Unknown");
        assert_eq!(
            get_effective_mod_type(Some(json!({"user_mod_type": " X "})), None).unwrap(),
            "X"
        );
        let stats = json!({"file_stats": {"lang_xml": " １_0 ", "image": "0.0", "code_dll": []}});
        assert_eq!(
            get_effective_mod_type(Some(stats), Some(true)).unwrap(),
            "LanguagePack"
        );
        assert!(
            get_effective_mod_type(Some(json!([1])), None)
                .unwrap_err()
                .starts_with("AttributeError")
        );
        assert_eq!(py_int_text_sign("1__0"), None);
        assert_eq!(py_int_text_sign(" -0 "), Some(0));
    }

    #[test]
    fn resolves_single_dependency_owner() {
        let mods = vec![
            pack(json!({"dependencies_mods": [{"package_id": "Author.Main_steam"}]})),
            json!({"package_id": "author.main", "name": "Main", "mod_type": "Mod"}),
        ];
        let out = resolve_language_pack_ownership_for_mods(Value::Array(mods), None, None).unwrap();
        assert_eq!(
            out["zh.pack"]["owners"],
            json!([{"package_id": "author.main"}])
        );
        assert_eq!(out["zh.pack"]["summary_confidence"], "high");
        assert!(is_usable_language_pack_ownership(Some(out["zh.pack"].clone())).unwrap());
    }

    #[test]
    fn user_override_replaces_and_noise_is_filtered() {
        let lp = pack(
            json!({"load_after_mods": [{"package_id": "brrainz.harmony"}, {"target_id": "a.b"}]}),
        );
        let rules = json!({"zh.pack": {"languagePackOwners": {"owners": ["X.Y", "x.y_local"], "replace": 1}}});
        let out =
            resolve_language_pack_ownership_for_mod(lp, json!({}), Some(rules), None).unwrap();
        assert_eq!(out["owners"], json!([{"package_id": "x.y"}]));
        // 覆寫擁有者也參與自動分析；兩者皆未安裝 → multiple／low。
        let analyzed = json!([{"package_id": "a.b"}, {"package_id": "x.y"}]);
        assert_eq!(out["analyzed_owners"], analyzed);
        assert_eq!(out["analyzed_summary_confidence"], "low");
        assert_eq!(build_steam_package_token("a_steam_steam"), "a_steam");
    }
}
