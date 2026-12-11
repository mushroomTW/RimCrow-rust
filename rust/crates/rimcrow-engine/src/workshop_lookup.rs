//! 匯入檢查用的工坊查表（對應原版 `backend/database/dao_ext.py` 的
//! `get_workshop_details_by_package_ids`／`get_install_sources_by_package_ids`／
//! `get_workshop_details_by_workshop_ids`，以及 `mgr_load_order._load_replacements_by_workshop_id`）。
//!
//! 資料庫查詢由 [`WorkshopDataSource`] 提供（列為原版 peewee `.dicts()` 的鍵名），
//! 這裡只負責重現原版的合併、篩選與排序語意。

use crate::load_order::import_check::normalize_workshop_id;
use crate::workshop_selection::{
    build_install_source, build_workshop_detail_lookup, dedupe_install_sources,
    install_source_sort_key, normalize_cached_workshop_id,
};
use indexmap::IndexMap;
use rimcrow_core::package_tokens::normalize_package_id;
use serde_json::{Map, Value, json};
use std::cmp::Ordering;
use std::collections::HashSet;

/// 外置工坊快取庫的原始查詢。每列為 JSON 物件，鍵名與原版資料表欄位相同，JSON 欄位已解析。
pub trait WorkshopDataSource {
    /// `WorkshopManifest`：`lower(package_id) IN ids`，欄位 workshop_id／package_id／name／author／game_versions。
    fn manifests_by_package_ids(&self, lower_ids: &[String]) -> Result<Vec<Value>, String>;
    /// `WorkshopManifest`：`workshop_id IN ids`，欄位同上。
    fn manifests_by_workshop_ids(&self, ids: &[String]) -> Result<Vec<Value>, String>;
    /// `WorkshopOnlineCache`：`workshop_id IN ids` 的全部欄位。
    fn online_rows(&self, ids: &[String]) -> Result<Vec<Value>, String>;
    /// `WorkshopAuthorCache`：`steam_id IN ids` 的全部欄位。
    fn author_rows(&self, steam_ids: &[String]) -> Result<Vec<Value>, String>;
    /// `ModReplacement`：`lower(old_package_id) IN ids`。
    fn replacements_by_package_ids(&self, lower_ids: &[String]) -> Result<Vec<Value>, String>;
    /// `ModReplacement`：`old_workshop_id IN ids`，依 old_workshop_id、id 排序（與原版走索引的順序相同）。
    fn replacements_by_old_workshop_ids(&self, ids: &[String]) -> Result<Vec<Value>, String>;
}

// ---- Python 語意小工具 ----

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// Python `a or b or c`。
fn or(values: &[&Value]) -> Value {
    values
        .iter()
        .find(|v| truthy(v))
        .copied()
        .or(values.last().copied())
        .cloned()
        .unwrap_or(Value::Null)
}

fn get<'a>(obj: &'a Value, key: &str) -> &'a Value {
    obj.get(key).unwrap_or(&Value::Null)
}

/// Python `str(x)`（僅處理資料庫會出現的純量）。
fn py_str(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Python `str(x or "").strip()`。
fn str_or_empty(v: &Value) -> String {
    if truthy(v) {
        py_str(v).trim().to_string()
    } else {
        String::new()
    }
}

/// Python `int(x or 0)`。
fn int_or_zero(v: &Value) -> Value {
    match v {
        Value::Number(n) if n.is_i64() || n.is_u64() => v.clone(),
        Value::Number(n) => json!(n.as_f64().unwrap_or(0.0).trunc() as i64),
        Value::Bool(b) => json!(i64::from(*b)),
        Value::String(s) => json!(s.trim().parse::<i64>().unwrap_or(0)),
        _ => json!(0),
    }
}

fn norm_pkg(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        other => normalize_package_id(&py_str(other)),
    }
}

/// 原版 `normalize_package_ids`：正規化後保序去重。
fn normalize_package_ids(ids: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    ids.iter()
        .map(|id| normalize_package_id(id))
        .filter(|id| !id.is_empty() && seen.insert(id.clone()))
        .collect()
}

/// 原版 `_normalize_workshop_ids`。
fn normalize_workshop_ids(ids: &[Value]) -> Vec<String> {
    let mut seen = HashSet::new();
    ids.iter()
        .filter_map(|id| normalize_cached_workshop_id(id.clone()).ok())
        .filter(|id| !id.is_empty() && seen.insert(id.clone()))
        .collect()
}

/// 排序鍵的整數：一般整數，或超出 i64 的正整數（`{"$int": "數字"}`，必大於一般整數）。
fn key_int(v: &Value) -> (bool, usize, String, i64) {
    match v {
        Value::Object(map) => {
            let digits = map.get("$int").and_then(Value::as_str).unwrap_or("");
            (true, digits.len(), digits.to_string(), 0)
        }
        Value::Bool(b) => (false, 0, String::new(), i64::from(*b)),
        Value::Number(n) => (false, 0, String::new(), n.as_i64().unwrap_or(0)),
        _ => (false, 0, String::new(), 0),
    }
}

/// Python 元組比較；排序鍵為 `{"$tuple": [...]}`，元素為整數或字串。
fn py_cmp(a: &Value, b: &Value) -> Ordering {
    let items = |v: &Value| v.get("$tuple").cloned().unwrap_or_else(|| v.clone());
    match (items(a), items(b)) {
        (Value::Array(x), Value::Array(y)) => {
            for (l, r) in x.iter().zip(&y) {
                let ord = py_cmp(l, r);
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            x.len().cmp(&y.len())
        }
        (Value::String(x), Value::String(y)) => x.cmp(&y),
        (x, y) => key_int(&x).cmp(&key_int(&y)),
    }
}

/// 原版 `list.sort(key=install_source_sort_key, reverse=True)`（穩定排序）。
fn sort_sources(sources: &mut [Value], game_version: &str) -> Result<(), String> {
    let mut keyed = Vec::with_capacity(sources.len());
    for source in sources.iter() {
        keyed.push((
            install_source_sort_key(game_version.to_string(), source.clone())?,
            source.clone(),
        ));
    }
    keyed.sort_by(|(ka, _), (kb, _)| py_cmp(kb, ka));
    for (slot, (_, source)) in sources.iter_mut().zip(keyed) {
        *slot = source;
    }
    Ok(())
}

// ---- dao_ext.py 的載入與合併 ----

/// 原版 `_normalize_author_profile`。
fn normalize_author_profile(row: &Value) -> Option<Value> {
    if !truthy(row) {
        return None;
    }
    let steam_id = str_or_empty(get(row, "steam_id"));
    if steam_id.is_empty() {
        return None;
    }
    Some(json!({
        "steam_id": steam_id,
        "name": str_or_empty(get(row, "personaname")),
        "profile_url": str_or_empty(get(row, "profile_url")),
        "avatar": str_or_empty(get(row, "avatar")),
        "country_code": str_or_empty(get(row, "country_code")),
        "time_created": int_or_zero(get(row, "time_created")),
    }))
}

/// 原版 `_get_author_cache_map`：查詢失敗時降級為空。
fn author_cache_map(src: &dyn WorkshopDataSource, steam_ids: &[String]) -> IndexMap<String, Value> {
    let mut seen = HashSet::new();
    let ids: Vec<String> = steam_ids
        .iter()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty() && seen.insert(id.clone()))
        .collect();
    if ids.is_empty() {
        return IndexMap::new();
    }
    let Ok(rows) = src.author_rows(&ids) else {
        return IndexMap::new();
    };
    rows.iter()
        .filter_map(|row| {
            normalize_author_profile(row).map(|profile| (py_str(get(row, "steam_id")), profile))
        })
        .collect()
}

/// 原版 `_get_online_cache_map`。
fn online_cache_map(
    src: &dyn WorkshopDataSource,
    ids: &[Value],
) -> Result<IndexMap<String, Value>, String> {
    let normalized = normalize_workshop_ids(ids);
    if normalized.is_empty() {
        return Ok(IndexMap::new());
    }
    let mut rows = src.online_rows(&normalized)?;
    let steam_ids: Vec<String> = rows
        .iter()
        .map(|row| str_or_empty(get(row, "author_steam_id")))
        .collect();
    let authors = author_cache_map(src, &steam_ids);
    for row in &mut rows {
        let steam_id = str_or_empty(get(row, "author_steam_id"));
        if let (false, Some(profile)) = (steam_id.is_empty(), authors.get(&steam_id))
            && let Value::Object(map) = row
        {
            map.insert("author_profile".into(), profile.clone());
        }
    }
    Ok(rows
        .into_iter()
        .map(|row| (py_str(get(&row, "workshop_id")), row))
        .collect())
}

/// 原版 `_merge_manifest_with_online`。
fn merge_manifest_with_online(
    src: &dyn WorkshopDataSource,
    manifest: &Value,
    online: &Value,
) -> Value {
    let workshop_id = str_or_empty(&or(&[
        get(online, "workshop_id"),
        get(manifest, "workshop_id"),
        &Value::String(String::new()),
    ]));
    let embedded = get(online, "author_profile");
    let mut author_profile = if embedded.is_object() {
        normalize_author_profile(embedded)
    } else {
        None
    };
    if author_profile.is_none() {
        let steam_id = match online.get("author_steam_id") {
            Some(v) => str_or_empty(v),
            None => String::new(),
        };
        author_profile = author_cache_map(src, std::slice::from_ref(&steam_id))
            .get(&steam_id)
            .cloned();
    }
    let profile_value = author_profile.clone().unwrap_or(Value::Null);
    let author = or(&[
        get(manifest, "author"),
        get(&profile_value, "name"),
        &Value::String(String::new()),
    ]);
    let stats = match get(online, "stats") {
        v @ Value::Object(_) => v.clone(),
        _ => json!({}),
    };
    let or_default = |key: &str, default: Value| or(&[get(online, key), &default]);
    json!({
        "workshop_id": workshop_id,
        "package_id": get(manifest, "package_id"),
        "name": get(manifest, "name"),
        "title": or(&[get(online, "title"), get(manifest, "name")]),
        "author": author,
        "author_steam_id": get(online, "author_steam_id"),
        "author_profile": profile_value,
        "game_versions": or(&[get(manifest, "game_versions"), &json!([])]),
        "dependencies_mods": or(&[get(manifest, "dependencies_mods"), &json!({})]),
        "short_description": get(online, "short_description"),
        "description": get(online, "description"),
        "preview_url": get(online, "preview_url"),
        "tags": or_default("tags", json!([])),
        "children": or_default("children", json!([])),
        "screenshots": or_default("screenshots", json!([])),
        "time_created": int_or_zero(get(online, "time_created")),
        "time_updated": int_or_zero(get(online, "time_updated")),
        "stats": stats,
        "item_type": or_default("item_type", json!("mod")),
        "consumer_app_id": int_or_zero(get(online, "consumer_app_id")),
        "file_size": int_or_zero(get(online, "file_size")),
        "status": or_default("status", json!({})),
        "maybe_inappropriate_sex": truthy(get(online, "maybe_inappropriate_sex")),
        "maybe_inappropriate_violence": truthy(get(online, "maybe_inappropriate_violence")),
        "revision_change_number": int_or_zero(get(online, "revision_change_number")),
        "kv_tags": or_default("kv_tags", json!([])),
        "translations": or_default("translations", json!({})),
        "playtime_stats": get(online, "playtime_stats"),
        "summary_last_sync_time": int_or_zero(get(online, "summary_last_sync_time")),
        "detail_last_sync_time": int_or_zero(get(online, "detail_last_sync_time")),
        "last_sync_time": int_or_zero(get(online, "last_sync_time")),
    })
}

/// 原版 `_merge_manifest_rows`。
fn merge_manifest_rows(
    src: &dyn WorkshopDataSource,
    manifests: &[Value],
) -> Result<Vec<Value>, String> {
    if manifests.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<Value> = manifests
        .iter()
        .map(|m| Value::String(str_or_empty(get(m, "workshop_id"))))
        .collect();
    let online = online_cache_map(src, &ids)?;
    Ok(manifests
        .iter()
        .map(|m| {
            let key = str_or_empty(get(m, "workshop_id"));
            merge_manifest_with_online(src, m, online.get(&key).unwrap_or(&Value::Null))
        })
        .collect())
}

fn group_by_package(rows: Vec<Value>, key: &str) -> IndexMap<String, Vec<Value>> {
    let mut map: IndexMap<String, Vec<Value>> = IndexMap::new();
    for row in rows {
        let package_id = norm_pkg(get(&row, key));
        if !package_id.is_empty() {
            map.entry(package_id).or_default().push(row);
        }
    }
    map
}

/// 原版 `_load_manifest_candidates_by_package_ids`。
fn manifest_candidates(
    src: &dyn WorkshopDataSource,
    ids: &[String],
) -> Result<IndexMap<String, Vec<Value>>, String> {
    let rows = src.manifests_by_package_ids(ids)?;
    Ok(group_by_package(
        merge_manifest_rows(src, &rows)?,
        "package_id",
    ))
}

/// 原版 `_load_replacement_candidates_by_package_ids`。
fn replacement_candidates(
    src: &dyn WorkshopDataSource,
    ids: &[String],
) -> Result<IndexMap<String, Vec<Value>>, String> {
    Ok(group_by_package(
        src.replacements_by_package_ids(ids)?,
        "old_package_id",
    ))
}

/// 原版 `_load_workshop_meta_map`。
fn workshop_meta_map(
    src: &dyn WorkshopDataSource,
    ids: &[Value],
) -> Result<IndexMap<String, Value>, String> {
    let normalized = normalize_workshop_ids(ids);
    if normalized.is_empty() {
        return Ok(IndexMap::new());
    }
    let rows = src.manifests_by_workshop_ids(&normalized)?;
    Ok(merge_manifest_rows(src, &rows)?
        .into_iter()
        .map(|m| (py_str(get(&m, "workshop_id")), m))
        .collect())
}

fn replacement_meta_map(
    src: &dyn WorkshopDataSource,
    replacements: &IndexMap<String, Vec<Value>>,
) -> Result<IndexMap<String, Value>, String> {
    let ids: Vec<Value> = replacements
        .values()
        .flatten()
        .map(|r| get(r, "new_workshop_id"))
        .filter(|v| truthy(v))
        .cloned()
        .collect();
    workshop_meta_map(src, &ids)
}

fn to_object(map: IndexMap<String, Value>) -> Value {
    Value::Object(map.into_iter().collect())
}

/// 原版 `WorkshopCacheDAO.get_workshop_details_by_package_ids`。
pub fn workshop_details_by_package_ids(
    src: &dyn WorkshopDataSource,
    package_ids: &[String],
    game_version: &str,
) -> Result<Map<String, Value>, String> {
    let ids = normalize_package_ids(package_ids);
    if ids.is_empty() {
        return Ok(Map::new());
    }
    let meta = manifest_candidates(src, &ids)?;
    let replacements = replacement_candidates(src, &ids)?;
    let replacement_meta = to_object(replacement_meta_map(src, &replacements)?);
    let mut result = Map::new();
    for id in ids {
        let lookup = build_workshop_detail_lookup(
            id.clone(),
            Some(Value::Array(meta.get(&id).cloned().unwrap_or_default())),
            Some(Value::Array(
                replacements.get(&id).cloned().unwrap_or_default(),
            )),
            Some(replacement_meta.clone()),
            game_version.to_string(),
        )?;
        if ["direct", "replacement", "display"]
            .iter()
            .any(|k| truthy(get(get(&lookup, k), "selected")))
        {
            result.insert(id, lookup);
        }
    }
    Ok(result)
}

/// 原版 `_build_replacement_install_source`。
fn replacement_install_source(
    package_id: &str,
    replacement: &Value,
    meta_map: &Value,
) -> Result<Value, String> {
    let new_id = normalize_cached_workshop_id(get(replacement, "new_workshop_id").clone())?;
    let meta = if new_id.is_empty() {
        json!({})
    } else {
        meta_map.get(&new_id).cloned().unwrap_or(json!({}))
    };
    let raw = json!({
        "package_id": or(&[get(&meta, "package_id"), get(replacement, "new_package_id"), &json!(package_id)]),
        "workshop_id": new_id,
        "url": get(&meta, "url"),
        "name": or(&[get(&meta, "title"), get(&meta, "name"), get(replacement, "new_name")]),
        "supported_versions": or(&[get(&meta, "game_versions"), get(replacement, "new_versions"), &json!([])]),
    });
    Ok(build_install_source(
        Some(raw),
        Some(package_id.to_string()),
        Some("replacement".into()),
        Some(true),
    )?
    .unwrap_or(Value::Null))
}

/// 原版 `_load_asset_source_candidates_by_package_ids` 的篩選：排除遺失／已刪除與沒有來源的資產。
/// `assets` 每列含 package_id／workshop_id／url／name／supported_versions／state。
fn asset_candidates(assets: &[Value], ids: &[String]) -> IndexMap<String, Vec<Value>> {
    let wanted: HashSet<&String> = ids.iter().collect();
    let mut map: IndexMap<String, Vec<Value>> = IndexMap::new();
    for asset in assets {
        let package_id = norm_pkg(get(asset, "package_id"));
        if package_id.is_empty() || !wanted.contains(&package_id) {
            continue;
        }
        let state = str_or_empty(get(asset, "state")).to_lowercase();
        let has_source = truthy(get(asset, "workshop_id")) || truthy(get(asset, "url"));
        if state == "missing" || state == "deleted" || !has_source {
            continue;
        }
        map.entry(package_id).or_default().push(asset.clone());
    }
    map
}

/// 原版 `WorkshopCacheDAO.get_install_sources_by_package_ids`。
/// Rust 版沒有 Git 推薦清單快取，該兜底來源恆為空（原版讀取失敗時也是如此降級）。
pub fn install_sources_by_package_ids(
    src: &dyn WorkshopDataSource,
    package_ids: &[String],
    assets: &[Value],
    game_version: &str,
) -> Result<Map<String, Value>, String> {
    let ids = normalize_package_ids(package_ids);
    if ids.is_empty() {
        return Ok(Map::new());
    }
    let asset_map = asset_candidates(assets, &ids);
    let meta = manifest_candidates(src, &ids)?;
    let replacements = replacement_candidates(src, &ids)?;
    let replacement_meta = to_object(replacement_meta_map(src, &replacements)?);

    let mut result = Map::new();
    for id in ids {
        let id_replacements = replacements.get(&id).cloned().unwrap_or_default();
        let built = id_replacements
            .iter()
            .map(|r| replacement_install_source(&id, r, &replacement_meta))
            .collect::<Result<Vec<_>, _>>()?;
        let mut replacement_sources: Vec<Value> = dedupe_install_sources(Value::Array(built))?
            .into_iter()
            .filter(truthy)
            .collect();
        sort_sources(&mut replacement_sources, game_version)?;
        let mut replacement_workshop_ids = HashSet::new();
        let mut replacement_urls = HashSet::new();
        for source in &replacement_sources {
            match get(source, "kind").as_str() {
                Some("workshop") => {
                    replacement_workshop_ids.insert(normalize_cached_workshop_id(
                        get(source, "workshop_id").clone(),
                    )?);
                }
                Some("url") if truthy(get(source, "url")) => {
                    replacement_urls.insert(str_or_empty(get(source, "url")));
                }
                _ => {}
            }
        }

        let asset_sources = dedupe_install_sources(Value::Array(
            asset_map
                .get(&id)
                .map(|list| {
                    list.iter()
                        .map(|a| {
                            json!({
                                "package_id": id,
                                "workshop_id": get(a, "workshop_id"),
                                "url": get(a, "url"),
                                "name": get(a, "name"),
                                "supported_versions": or(&[get(a, "supported_versions"), &json!([])]),
                                "source_origin": "asset",
                            })
                        })
                        .collect()
                })
                .unwrap_or_default(),
        ))?;
        let mut workshop_raw: Vec<Value> = id_replacements
            .iter()
            .filter(|r| truthy(get(r, "old_workshop_id")))
            .map(|r| {
                json!({
                    "package_id": id,
                    "workshop_id": get(r, "old_workshop_id"),
                    "name": or(&[get(r, "old_name"), get(r, "old_package_id"), &json!(id)]),
                    "supported_versions": or(&[get(r, "old_versions"), &json!([])]),
                    "source_origin": "replacement_old",
                })
            })
            .collect();
        for m in meta.get(&id).map(Vec::as_slice).unwrap_or_default() {
            workshop_raw.push(json!({
                "package_id": id,
                "workshop_id": get(m, "workshop_id"),
                "name": or(&[get(m, "title"), get(m, "name")]),
                "supported_versions": or(&[get(m, "game_versions"), &json!([])]),
                "source_origin": "meta",
            }));
        }
        let workshop_sources = dedupe_install_sources(Value::Array(workshop_raw))?;
        let chosen = if !asset_sources.is_empty() {
            asset_sources
        } else {
            workshop_sources
        };
        let mut original_sources = Vec::new();
        for source in chosen {
            let excluded = match get(&source, "kind").as_str() {
                Some("workshop") => replacement_workshop_ids.contains(
                    &normalize_cached_workshop_id(get(&source, "workshop_id").clone())?,
                ),
                Some("url") => replacement_urls.contains(&str_or_empty(get(&source, "url"))),
                _ => false,
            };
            if !excluded {
                original_sources.push(source);
            }
        }
        sort_sources(&mut original_sources, game_version)?;
        result.insert(
            id.clone(),
            json!({
                "package_id": id,
                "original_sources": original_sources,
                "replacement_sources": replacement_sources,
            }),
        );
    }
    Ok(result)
}

/// 原版 `WorkshopCacheDAO.get_workshop_details_by_workshop_ids`。
pub fn workshop_details_by_workshop_ids(
    src: &dyn WorkshopDataSource,
    workshop_ids: &[String],
) -> Result<Map<String, Value>, String> {
    let ids: Vec<Value> = workshop_ids.iter().map(|id| json!(id)).collect();
    Ok(workshop_meta_map(src, &ids)?
        .into_iter()
        .map(|(_, meta)| {
            let workshop_id = py_str(get(&meta, "workshop_id"));
            let author = get(&meta, "author");
            let value = json!({
                "workshop_id": workshop_id,
                "package_id": norm_pkg(get(&meta, "package_id")),
                "name": or(&[get(&meta, "title"), get(&meta, "name"), &json!("")]),
                "author": if truthy(author) { json!([author]) } else { json!([]) },
                "preview_url": get(&meta, "preview_url"),
                "url": format!("https://steamcommunity.com/sharedfiles/filedetails/?id={workshop_id}"),
            });
            (workshop_id, value)
        })
        .collect())
}

/// 原版 `LoadOrderManager._load_replacements_by_workshop_id`：舊工坊 ID → 替代規則。
pub fn replacements_by_old_workshop_id(
    src: &dyn WorkshopDataSource,
    workshop_ids: &[String],
) -> Result<Map<String, Value>, String> {
    let ids: Vec<String> = workshop_ids
        .iter()
        .filter_map(|id| normalize_workshop_id(&json!(id)).ok())
        .filter(|id| !id.is_empty())
        .collect();
    if ids.is_empty() {
        return Ok(Map::new());
    }
    let mut result = Map::new();
    for row in src.replacements_by_old_workshop_ids(&ids)? {
        if truthy(get(&row, "old_workshop_id")) {
            result.insert(py_str(get(&row, "old_workshop_id")), row);
        }
    }
    Ok(result)
}
