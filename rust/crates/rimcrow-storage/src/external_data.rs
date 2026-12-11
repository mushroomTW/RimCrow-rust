//! 外部資料集（社群工坊資料庫 `steamDB.json`、替代 Mod 資料庫 `replacements.json.gz`、
//! Multiplayer 相容表）的讀取、結構驗證與匯入工坊快取庫。
//!
//! 對應原版 `backend/utils/json_io.read_json_dataset`、`backend/managers/mgr_workshop_db.py`
//! 與 `mgr_multiplayer_compat.prepare_official_compatibility`。

use crate::{StorageError, WorkshopCacheDb};
use flate2::read::GzDecoder;
use rusqlite::{params, params_from_iter, types::ValueRef};
use serde_json::{Map, Value, json};
use std::io::Read;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// RimWorld 本體的 Steam AppID；原版匯入工坊資料庫時會略過這一筆。
const RIMWORLD_STEAM_APP_ID: &str = "294100";

/// 與原版相同的匯入器版本；映射規則改變時遞增即可強制重建。
const IMPORT_SCHEMA_VERSION: i64 = 2;

/// 需要匯入工坊快取庫的外部資料集。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalDataset {
    /// 社群工坊資料庫（`steamDB.json`）。
    WorkshopDb,
    /// 替代 Mod 資料庫（`replacements.json.gz`）。
    InsteadDb,
}

impl ExternalDataset {
    /// 原版的 `data_type` 名稱，也是 `ext_dataset_state` 的鍵。
    pub fn name(self) -> &'static str {
        match self {
            Self::WorkshopDb => "workshop_db",
            Self::InsteadDb => "instead_db",
        }
    }

    /// 原版主庫 `SystemInfo` 記錄資料版本用的鍵。
    pub fn version_key(self) -> &'static str {
        match self {
            Self::WorkshopDb => "steamdb_version",
            Self::InsteadDb => "instead_version",
        }
    }
}

/// 已驗證、可直接寫入資料表的資料集內容。
#[derive(Debug, Clone, PartialEq)]
pub struct PreparedDataset {
    pub version: String,
    /// 每列鍵名與資料表欄位相同（JSON 欄位尚未序列化）。
    pub rows: Vec<Map<String, Value>>,
}

/// 原版 `read_json_dataset`：依內容辨識 GZip，以 utf-8-sig 解碼 JSON。
pub fn read_json_dataset(path: &Path) -> Result<Value, String> {
    let raw = std::fs::read(path).map_err(|e| e.to_string())?;
    let bytes = if raw.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::new();
        GzDecoder::new(raw.as_slice())
            .read_to_end(&mut out)
            .map_err(|_| "GZip 資料檔損壞或不完整".to_string())?;
        out
    } else {
        raw
    };
    let text = std::str::from_utf8(&bytes).map_err(|e| format!("資料檔不是 UTF-8：{e}"))?;
    serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text)).map_err(|e| e.to_string())
}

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

/// Python `str(x)`（資料集中只會出現純量）。
fn py_str(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// peewee 文字欄位寫入：None 保留為 NULL，其餘轉成 Python 字串。
fn text_field(v: Option<&Value>, default: &str) -> Value {
    match v {
        None => Value::String(default.into()),
        Some(Value::Null) => Value::Null,
        Some(other) => Value::String(py_str(other)),
    }
}

fn require_field<'a>(
    payload: &'a Value,
    field: &str,
    label: &str,
    ok: fn(&Value) -> bool,
) -> Result<&'a Value, String> {
    match payload.get(field) {
        Some(v) if ok(v) => Ok(v),
        _ => Err(format!("{label} 資料檔缺少有效欄位: {field}")),
    }
}

/// 原版 `_require_dataset_version`：字串或數字（不含布林），去頭尾空白後不可為空。
fn require_version(payload: &Value, label: &str) -> Result<String, String> {
    let value = require_field(payload, "version", label, |v| {
        v.is_string() || v.is_number() || v.is_boolean()
    })?;
    let version = py_str(value).trim().to_string();
    if value.is_boolean() || version.is_empty() {
        return Err(format!("{label} 資料檔缺少有效欄位: version"));
    }
    Ok(version)
}

/// 原版 `WorkshopDBManager.prepare_dataset`：先完成結構檢查與匯入列建構，再動檔案或資料庫。
pub fn prepare_dataset(kind: ExternalDataset, path: &Path) -> Result<PreparedDataset, String> {
    let payload = read_json_dataset(path)?;
    let label = kind.name();
    let version = require_version(&payload, label)?;
    let mut rows = Vec::new();
    match kind {
        ExternalDataset::WorkshopDb => {
            let records = require_field(&payload, "database", label, Value::is_object)?;
            for (wid, info) in records.as_object().into_iter().flatten() {
                let Value::Object(info_map) = info else {
                    return Err("工坊資料庫記錄必須是物件".into());
                };
                let dependencies = match info_map.get("dependencies") {
                    None | Some(Value::Null) => json!({}),
                    Some(v) => v.clone(),
                };
                let versions = match info_map.get("gameVersions") {
                    None | Some(Value::Null) => json!([]),
                    Some(v) => v.clone(),
                };
                let (Value::Object(deps), true) = (&dependencies, versions.is_array()) else {
                    return Err("工坊資料庫的依賴或遊戲版本欄位無效".into());
                };
                if wid == RIMWORLD_STEAM_APP_ID {
                    continue;
                }
                let package_id = info_map.get("packageId").unwrap_or(&Value::Null);
                let package_id = if truthy(package_id) {
                    Value::String(py_str(package_id).to_lowercase())
                } else {
                    Value::Null
                };
                let deps_mods: Map<String, Value> = deps
                    .iter()
                    .map(|(dep_id, dep_info)| {
                        let first = match dep_info {
                            Value::Array(a) if !a.is_empty() => a[0].clone(),
                            _ => json!("Unknown"),
                        };
                        (dep_id.clone(), first)
                    })
                    .collect();
                let mut row = Map::new();
                row.insert("workshop_id".into(), json!(wid));
                row.insert("package_id".into(), package_id);
                row.insert("name".into(), text_field(info_map.get("name"), ""));
                row.insert("author".into(), text_field(info_map.get("authors"), ""));
                row.insert("game_versions".into(), versions);
                row.insert("dependencies_mods".into(), Value::Object(deps_mods));
                rows.push(row);
            }
        }
        ExternalDataset::InsteadDb => {
            let records = require_field(&payload, "rules", label, Value::is_array)?;
            for record in records.as_array().into_iter().flatten() {
                let Value::Object(r) = record else {
                    return Err("替代規則記錄必須是物件".into());
                };
                let list_or_default = |key: &str| r.get(key).cloned().unwrap_or(json!([]));
                let old_versions = list_or_default("oldVersions");
                let new_versions = list_or_default("newVersions");
                if !old_versions.is_array() || !new_versions.is_array() {
                    return Err("替代規則的版本欄位必須是陣列".into());
                }
                // 原版 `str(record.get(key, "")).lower()`：None 會變成 "none"。
                let lower_id =
                    |key: &str| json!(py_str(r.get(key).unwrap_or(&json!(""))).to_lowercase());
                let mut row = Map::new();
                row.insert(
                    "old_workshop_id".into(),
                    text_field(r.get("oldWorkshopId").or(Some(&Value::Null)), ""),
                );
                row.insert("old_package_id".into(), lower_id("oldPackageId"));
                row.insert("old_name".into(), text_field(r.get("oldName"), ""));
                row.insert("old_author".into(), text_field(r.get("oldAuthor"), ""));
                row.insert(
                    "new_workshop_id".into(),
                    text_field(r.get("newWorkshopId").or(Some(&Value::Null)), ""),
                );
                row.insert("new_package_id".into(), lower_id("newPackageId"));
                row.insert("new_name".into(), text_field(r.get("newName"), ""));
                row.insert("old_versions".into(), old_versions);
                row.insert("new_versions".into(), new_versions);
                rows.push(row);
            }
        }
    }
    Ok(PreparedDataset { version, rows })
}

/// 原版 `prepare_official_compatibility`：根節點為陣列，或含 `mods` 陣列的物件，且每筆都是物件。
pub fn prepare_official_compatibility(path: &Path) -> Result<Value, String> {
    let payload = read_json_dataset(path)?;
    let records = match &payload {
        Value::Object(map) => map.get("mods").unwrap_or(&Value::Null),
        other => other,
    };
    match records {
        Value::Array(list) if list.iter().all(Value::is_object) => Ok(payload),
        _ => Err("Multiplayer 相容表必須包含記錄陣列".into()),
    }
}

/// 檔案大小與毫秒修改時間（原版 `_get_dataset_file_stats`）。
fn file_stats(path: &Path) -> (i64, i64) {
    let Ok(meta) = std::fs::metadata(path) else {
        return (0, 0);
    };
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64);
    (meta.len() as i64, mtime)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn sql_text(v: Option<&Value>) -> Option<String> {
    match v {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(other) => Some(other.to_string()),
    }
}

fn sql_json(v: Option<&Value>, default: &str) -> String {
    v.map_or_else(|| default.to_string(), Value::to_string)
}

/// 資料列轉 JSON；`*_json` 欄位解析後去掉後綴，對齊原版 peewee `JSONField`。
fn row_to_value(row: &rusqlite::Row<'_>, columns: &[String]) -> rusqlite::Result<Value> {
    let mut map = Map::new();
    for (i, name) in columns.iter().enumerate() {
        let value = match row.get_ref(i)? {
            ValueRef::Null => Value::Null,
            ValueRef::Integer(n) => json!(n),
            ValueRef::Real(f) => json!(f),
            ValueRef::Text(t) | ValueRef::Blob(t) => {
                Value::String(String::from_utf8_lossy(t).into_owned())
            }
        };
        match name.strip_suffix("_json") {
            Some(base) => {
                let parsed = value
                    .as_str()
                    .and_then(|s| serde_json::from_str(s).ok())
                    .unwrap_or(Value::Null);
                map.insert(base.to_string(), parsed);
            }
            None => {
                map.insert(name.clone(), value);
            }
        }
    }
    Ok(Value::Object(map))
}

fn placeholders(n: usize) -> String {
    vec!["?"; n].join(",")
}

impl WorkshopCacheDb {
    /// 原版 `_should_rebuild_dataset`：狀態不存在、路徑／大小／修改時間／匯入器版本改變，或上次匯入為空時重建。
    pub fn should_rebuild_dataset(
        &self,
        kind: ExternalDataset,
        path: &Path,
    ) -> Result<bool, StorageError> {
        let state = self
            .conn()
            .query_row(
                "SELECT source_path, file_size, file_mtime, import_schema_version, row_count
                 FROM ext_dataset_state WHERE dataset_name = ?1",
                params![kind.name()],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?,
                    ))
                },
            )
            .ok();
        let Some((source_path, size, mtime, schema, row_count)) = state else {
            return Ok(true);
        };
        let (cur_size, cur_mtime) = file_stats(path);
        Ok(
            source_path.unwrap_or_default() != path.display().to_string()
                || size != cur_size
                || mtime != cur_mtime
                || schema != IMPORT_SCHEMA_VERSION
                || row_count < 1,
        )
    }

    /// 原版 `import_prepared_dataset`：整表替換並記錄匯入狀態（同一個交易）。`path` 必須是最終檔案路徑。
    pub fn import_prepared_dataset(
        &mut self,
        kind: ExternalDataset,
        path: &Path,
        prepared: &PreparedDataset,
    ) -> Result<(), StorageError> {
        let tx = self.conn_mut().transaction()?;
        match kind {
            ExternalDataset::WorkshopDb => {
                tx.execute("DELETE FROM workshop_manifest", [])?;
                let mut stmt = tx.prepare(
                    "INSERT INTO workshop_manifest (
                        workshop_id, package_id, name, author, game_versions_json, dependencies_json
                    ) VALUES (?1,?2,?3,?4,?5,?6)",
                )?;
                for row in &prepared.rows {
                    stmt.execute(params![
                        sql_text(row.get("workshop_id")),
                        sql_text(row.get("package_id")),
                        sql_text(row.get("name")),
                        sql_text(row.get("author")),
                        sql_json(row.get("game_versions"), "[]"),
                        sql_json(row.get("dependencies_mods"), "{}"),
                    ])?;
                }
            }
            ExternalDataset::InsteadDb => {
                tx.execute("DELETE FROM mod_replacements", [])?;
                let mut stmt = tx.prepare(
                    "INSERT INTO mod_replacements (
                        old_workshop_id, old_package_id, old_name, old_author,
                        new_workshop_id, new_package_id, new_name, old_versions_json, new_versions_json
                    ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                )?;
                for row in &prepared.rows {
                    stmt.execute(params![
                        sql_text(row.get("old_workshop_id")),
                        sql_text(row.get("old_package_id")),
                        sql_text(row.get("old_name")),
                        sql_text(row.get("old_author")),
                        sql_text(row.get("new_workshop_id")),
                        sql_text(row.get("new_package_id")),
                        sql_text(row.get("new_name")),
                        sql_json(row.get("old_versions"), "[]"),
                        sql_json(row.get("new_versions"), "[]"),
                    ])?;
                }
            }
        }
        let (size, mtime) = file_stats(path);
        tx.execute(
            "INSERT OR REPLACE INTO ext_dataset_state (
                dataset_name, source_path, file_size, file_mtime, source_version,
                import_schema_version, row_count, last_import_time
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                kind.name(),
                path.display().to_string(),
                size,
                mtime,
                prepared.version,
                IMPORT_SCHEMA_VERSION,
                prepared.rows.len() as i64,
                now_ms(),
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    fn query_values(&self, sql: &str, ids: &[String]) -> Result<Vec<Value>, StorageError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let sql = sql.replace("{ids}", &placeholders(ids.len()));
        let mut stmt = self.conn().prepare(&sql)?;
        let columns: Vec<String> = stmt.column_names().map(str::to_string).collect();
        let rows = stmt.query_map(params_from_iter(ids.iter()), |r| row_to_value(r, &columns))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 原版 `fn.LOWER(package_id).in_(ids)`：無法走索引，依寫入順序回傳。
    pub fn manifests_by_package_ids(
        &self,
        lower_ids: &[String],
    ) -> Result<Vec<Value>, StorageError> {
        self.query_values(
            "SELECT workshop_id, package_id, name, author, game_versions_json
             FROM workshop_manifest WHERE lower(package_id) IN ({ids}) ORDER BY rowid",
            lower_ids,
        )
    }

    /// 原版走主鍵索引，結果依 workshop_id 排序。
    pub fn manifests_by_workshop_ids(&self, ids: &[String]) -> Result<Vec<Value>, StorageError> {
        self.query_values(
            "SELECT workshop_id, package_id, name, author, game_versions_json
             FROM workshop_manifest WHERE workshop_id IN ({ids}) ORDER BY workshop_id",
            ids,
        )
    }

    pub fn online_rows(&self, ids: &[String]) -> Result<Vec<Value>, StorageError> {
        self.query_values(
            "SELECT * FROM workshop_online_cache WHERE workshop_id IN ({ids}) ORDER BY workshop_id",
            ids,
        )
    }

    pub fn author_rows(&self, steam_ids: &[String]) -> Result<Vec<Value>, StorageError> {
        self.query_values(
            "SELECT * FROM workshop_author_cache WHERE steam_id IN ({ids}) ORDER BY steam_id",
            steam_ids,
        )
    }

    pub fn replacements_by_package_ids(
        &self,
        lower_ids: &[String],
    ) -> Result<Vec<Value>, StorageError> {
        self.query_values(
            "SELECT old_package_id, old_workshop_id, old_name, old_author, new_workshop_id,
                    new_name, new_package_id, new_versions_json, old_versions_json
             FROM mod_replacements WHERE lower(old_package_id) IN ({ids}) ORDER BY id",
            lower_ids,
        )
    }

    pub fn replacements_by_old_workshop_ids(
        &self,
        ids: &[String],
    ) -> Result<Vec<Value>, StorageError> {
        self.query_values(
            "SELECT old_workshop_id, old_package_id, new_workshop_id, new_package_id, new_name,
                    new_versions_json
             FROM mod_replacements WHERE old_workshop_id IN ({ids}) ORDER BY old_workshop_id, id",
            ids,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn prepare_and_import_workshop_db() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("steamDB.json");
        std::fs::write(
            &path,
            r#"{"version": 17, "database": {
                "294100": {"name": "RimWorld"},
                "111": {"packageId": "Author.ModA", "name": "A", "authors": "Bob",
                        "gameVersions": ["1.5"], "dependencies": {"222": ["B", "x"], "333": []}},
                "222": {"packageId": null, "name": null, "authors": null, "gameVersions": null, "dependencies": null}
            }}"#,
        )
        .unwrap();
        let prepared = prepare_dataset(ExternalDataset::WorkshopDb, &path).unwrap();
        assert_eq!(prepared.version, "17");
        assert_eq!(prepared.rows.len(), 2);
        assert_eq!(prepared.rows[0]["package_id"], json!("author.moda"));
        assert_eq!(
            prepared.rows[0]["dependencies_mods"],
            json!({"222": "B", "333": "Unknown"})
        );
        assert_eq!(prepared.rows[1]["name"], Value::Null);

        let mut db = WorkshopCacheDb::open_in_memory().unwrap();
        assert!(
            db.should_rebuild_dataset(ExternalDataset::WorkshopDb, &path)
                .unwrap()
        );
        db.import_prepared_dataset(ExternalDataset::WorkshopDb, &path, &prepared)
            .unwrap();
        assert!(
            !db.should_rebuild_dataset(ExternalDataset::WorkshopDb, &path)
                .unwrap()
        );
        let rows = db
            .manifests_by_package_ids(&["author.moda".into()])
            .unwrap();
        assert_eq!(rows[0]["game_versions"], json!(["1.5"]));
        assert_eq!(
            db.manifests_by_workshop_ids(&["222".into()]).unwrap().len(),
            1
        );
    }

    #[test]
    fn prepare_rejects_invalid_payloads() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("x.json");
        std::fs::write(&path, r#"{"database": {}}"#).unwrap();
        assert!(prepare_dataset(ExternalDataset::WorkshopDb, &path).is_err());
        std::fs::write(&path, r#"{"version": true, "rules": []}"#).unwrap();
        assert!(prepare_dataset(ExternalDataset::InsteadDb, &path).is_err());
        std::fs::write(
            &path,
            r#"{"version": "v", "rules": [{"oldVersions": null}]}"#,
        )
        .unwrap();
        assert!(prepare_dataset(ExternalDataset::InsteadDb, &path).is_err());
        std::fs::write(
            &path,
            r#"{"version": "v", "rules": [{"oldPackageId": null}]}"#,
        )
        .unwrap();
        let prepared = prepare_dataset(ExternalDataset::InsteadDb, &path).unwrap();
        assert_eq!(prepared.rows[0]["old_package_id"], json!("none"));
        assert_eq!(prepared.rows[0]["old_workshop_id"], Value::Null);

        std::fs::write(&path, r#"{"mods": [{"name": "a"}]}"#).unwrap();
        assert!(prepare_official_compatibility(&path).is_ok());
        std::fs::write(&path, r#"[1]"#).unwrap();
        assert!(prepare_official_compatibility(&path).is_err());
    }
}
