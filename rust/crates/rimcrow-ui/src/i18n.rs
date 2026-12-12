//! 嵌入式 6 國語系載入器（直接複用原版 `frontend/src/locales/*.json`）。

use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// 翻譯管理表的一列（對齊原版 TranslationManagerModal 的 rows）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslationRow {
    pub key: String,
    /// 來源語言（zh-CN）文字。
    pub source: String,
    /// 目前顯示的文字（使用者覆寫 > 內建語言包；未翻譯時為空）。
    pub current: String,
    /// `user`（使用者覆寫）、`builtin`（內建已有）或 `untranslated`。
    pub status: &'static str,
}

/// 原版內建來源語言（翻譯工作檔的 source 欄位）。
const SOURCE_LOCALE: &str = "zh-CN";

pub const AVAILABLE_LOCALES: &[(&str, &str)] = &[
    ("zh-TW", "繁體中文"),
    ("zh-CN", "简体中文"),
    ("en", "English"),
    ("de", "Deutsch"),
    ("ko", "한국어"),
    ("ru", "Русский"),
];

/// 多語系字典管理器。
pub struct LocaleCatalog {
    bundles: HashMap<&'static str, Value>,
    /// 使用者覆寫語言包（對齊原版 `data/locales/<code>.json`，只存想覆寫的 key）。
    user: HashMap<String, Value>,
    user_dir: Option<PathBuf>,
    /// 翻譯模式開啟時記錄畫面上用到的 key（原版翻譯模式可直接點選畫面文字）。
    recording: bool,
    seen: Mutex<BTreeSet<String>>,
    pub current_lang: String,
}

impl LocaleCatalog {
    pub fn load(initial_lang: &str) -> Self {
        let mut bundles = HashMap::new();
        for &(code, raw) in &[
            (
                "zh-TW",
                include_str!("../../../../frontend/src/locales/zh-TW.json"),
            ),
            (
                "zh-CN",
                include_str!("../../../../frontend/src/locales/zh-CN.json"),
            ),
            (
                "en",
                include_str!("../../../../frontend/src/locales/en.json"),
            ),
            (
                "de",
                include_str!("../../../../frontend/src/locales/de.json"),
            ),
            (
                "ko",
                include_str!("../../../../frontend/src/locales/ko.json"),
            ),
            (
                "ru",
                include_str!("../../../../frontend/src/locales/ru.json"),
            ),
        ] {
            if let Ok(val) = serde_json::from_str::<Value>(raw) {
                bundles.insert(code, val);
            }
        }
        Self {
            bundles,
            user: HashMap::new(),
            user_dir: None,
            recording: false,
            seen: Mutex::new(BTreeSet::new()),
            current_lang: initial_lang.to_string(),
        }
    }

    /// 載入 `dir` 下所有使用者覆寫語言包（`<code>.json`）。
    pub fn load_user_overrides(&mut self, dir: &Path) {
        self.user_dir = Some(dir.to_path_buf());
        self.user.clear();
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for path in entries.flatten().map(|e| e.path()) {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let Some(code) = name.strip_suffix(".json") else {
                continue;
            };
            if code.contains('.') {
                continue; // 跳過 *.work.json 等工作檔
            }
            if let Some(v) = std::fs::read_to_string(&path)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .filter(Value::is_object)
            {
                self.user.insert(code.to_string(), v);
            }
        }
    }

    fn lookup<'a>(root: &'a Value, dotted_key: &str) -> Option<&'a str> {
        root.pointer(&format!("/{}", dotted_key.replace('.', "/")))
            .and_then(Value::as_str)
    }

    /// 依點分鍵值查詢翻譯，找不到時回退 `zh-TW` / `default`。
    pub fn t(&self, dotted_key: &str, default: &str) -> String {
        if self.recording
            && let Ok(mut seen) = self.seen.lock()
        {
            seen.insert(dotted_key.to_string());
        }
        if let Some(s) = self
            .user
            .get(&self.current_lang)
            .and_then(|v| Self::lookup(v, dotted_key))
            .filter(|s| !s.is_empty())
        {
            return s.to_string();
        }
        let ptr = format!("/{}", dotted_key.replace('.', "/"));
        if let Some(s) = self
            .bundles
            .get(self.current_lang.as_str())
            .and_then(|v| v.pointer(&ptr))
            .and_then(Value::as_str)
        {
            return s.to_string();
        }
        if let Some(s) = self
            .bundles
            .get("zh-TW")
            .and_then(|v| v.pointer(&ptr))
            .and_then(Value::as_str)
        {
            return s.to_string();
        }
        default.to_string()
    }

    /// 開關翻譯模式；開啟時清空並開始記錄畫面上用到的 key。
    pub fn set_recording(&mut self, on: bool) {
        self.recording = on;
        if let Ok(mut seen) = self.seen.lock() {
            seen.clear();
        }
    }

    pub fn is_recording(&self) -> bool {
        self.recording
    }

    /// 翻譯模式開啟後畫面上出現過的 key。
    pub fn seen_keys(&self) -> BTreeSet<String> {
        self.seen.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// 目前語言的所有可翻譯 key（以來源語言包為準，略過 `_meta`）。
    pub fn rows(&self) -> Vec<TranslationRow> {
        let Some(source) = self.bundles.get(SOURCE_LOCALE) else {
            return Vec::new();
        };
        let mut flat = BTreeMap::new();
        flatten("", source, &mut flat);
        let user = self.user.get(&self.current_lang);
        let builtin = self.bundles.get(self.current_lang.as_str());
        flat.into_iter()
            .filter(|(k, _)| !k.starts_with("_meta."))
            .map(|(key, src)| {
                let user_text = user
                    .and_then(|v| Self::lookup(v, &key))
                    .filter(|s| !s.is_empty());
                let builtin_text = builtin.and_then(|v| Self::lookup(v, &key));
                let (current, status) = match (user_text, builtin_text) {
                    (Some(u), _) => (u.to_string(), "user"),
                    (None, Some(b)) => (b.to_string(), "builtin"),
                    (None, None) => (String::new(), "untranslated"),
                };
                TranslationRow {
                    key,
                    source: src,
                    current,
                    status,
                }
            })
            .collect()
    }

    /// 批次寫入使用者覆寫（原版 `save_user_locale_messages`），回傳筆數。
    pub fn save_user_messages(&mut self, messages: &[(String, String)]) -> Result<usize, String> {
        let dir = self.user_dir.clone().ok_or("找不到語言包目錄")?;
        if messages.is_empty() {
            return Err("語言包內容不能為空".into());
        }
        let code = self.current_lang.clone();
        let mut user = self.user.get(&code).cloned().unwrap_or_else(|| json!({}));
        for (key, text) in messages {
            if key.trim().is_empty() || key.starts_with("_meta") {
                return Err("語言包 key 不能為空".into());
            }
            set_nested(&mut user, key.trim(), text);
        }
        user["_meta"] = json!({"language": code, "label": code, "type": "user_locale"});
        write_json(&dir.join(format!("{code}.json")), &user)?;
        self.user.insert(code, user);
        Ok(messages.len())
    }

    /// 刪除單條使用者覆寫，讓文字回到內建語言包（原版 `delete_user_locale_message`）。
    pub fn delete_user_message(&mut self, key: &str) -> Result<bool, String> {
        let dir = self.user_dir.clone().ok_or("找不到語言包目錄")?;
        let code = self.current_lang.clone();
        let Some(user) = self.user.get_mut(&code) else {
            return Ok(false);
        };
        let deleted = delete_nested(user, key.trim());
        if deleted {
            write_json(&dir.join(format!("{code}.json")), user)?;
        }
        Ok(deleted)
    }

    /// 預設的翻譯工作檔路徑（`data/locales/rimcrow-locale-<code>.work.json`）。
    pub fn default_workfile_path(&self) -> Option<PathBuf> {
        self.user_dir
            .as_ref()
            .map(|d| d.join(format!("rimcrow-locale-{}.work.json", self.current_lang)))
    }

    /// 匯出目前語言的翻譯工作檔（格式同原版 `locale_export_workfile`）。
    pub fn export_workfile(&self, path: &Path) -> Result<(), String> {
        let code = self.current_lang.clone();
        let mut messages = Map::new();
        for row in self.rows() {
            let target = if row.status == "untranslated" {
                String::new()
            } else {
                row.current
            };
            messages.insert(row.key, json!({"source": row.source, "target": target}));
        }
        let workfile = json!({
            "_meta": {
                "type": "translation_workfile",
                "language": code,
                "source": SOURCE_LOCALE,
                "usage": format!("Translate each messages.*.target value. Keep keys unchanged. Blank target values are ignored when importing. Imported translations are saved to data/locales/{code}.json."),
            },
            "messages": messages,
        });
        write_json(path, &workfile)
    }

    /// 匯入翻譯工作檔，非空 target 寫入目前語言的使用者覆寫，回傳筆數。
    pub fn import_workfile(&mut self, path: &Path) -> Result<usize, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("讀取 {} 失敗：{e}", path.display()))?;
        let payload: Value =
            serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
        let obj = payload.as_object().ok_or("翻譯檔內容不是 JSON 物件")?;
        let messages = match obj.get("messages").and_then(Value::as_object) {
            Some(m) => m.clone(),
            None => obj
                .iter()
                .filter(|(k, _)| k.as_str() != "_meta")
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        };
        let pairs: Vec<(String, String)> = messages
            .into_iter()
            .filter(|(key, _)| key != "_meta" && !key.starts_with("_meta."))
            .filter_map(|(key, value)| {
                let target = value.get("target").unwrap_or(&value);
                target
                    .as_str()
                    .filter(|t| !t.trim().is_empty())
                    .map(|t| (key, t.to_string()))
            })
            .collect();
        if pairs.is_empty() {
            return Err("翻譯檔沒有可匯入的譯文".into());
        }
        self.save_user_messages(&pairs)
    }
}

fn flatten(prefix: &str, v: &Value, out: &mut BTreeMap<String, String>) {
    match v {
        Value::Object(map) => {
            for (k, child) in map {
                let key = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten(&key, child, out);
            }
        }
        Value::String(s) => {
            out.insert(prefix.to_string(), s.clone());
        }
        _ => {}
    }
}

fn set_nested(root: &mut Value, dotted_key: &str, text: &str) {
    let parts: Vec<&str> = dotted_key.split('.').filter(|p| !p.is_empty()).collect();
    let Some((last, parents)) = parts.split_last() else {
        return;
    };
    let mut cur = root;
    for p in parents {
        if !cur.get(*p).is_some_and(Value::is_object) {
            cur[*p] = json!({});
        }
        cur = &mut cur[*p];
    }
    cur[*last] = Value::String(text.to_string());
}

/// 原版 `delete_nested`：刪除後順便清掉變空的上層物件。
fn delete_nested(root: &mut Value, dotted_key: &str) -> bool {
    let parts: Vec<&str> = dotted_key.split('.').filter(|p| !p.is_empty()).collect();
    fn walk(node: &mut Value, parts: &[&str]) -> bool {
        let Some(obj) = node.as_object_mut() else {
            return false;
        };
        match parts {
            [] => false,
            [last] => obj.remove(*last).is_some(),
            [head, rest @ ..] => {
                let Some(child) = obj.get_mut(*head) else {
                    return false;
                };
                let deleted = walk(child, rest);
                if deleted && child.as_object().is_some_and(|o| o.is_empty()) {
                    obj.remove(*head);
                }
                deleted
            }
        }
    }
    walk(root, &parts)
}

fn write_json(path: &Path, v: &Value) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(v).map_err(|e| e.to_string())?;
    std::fs::write(path, text + "\n").map_err(|e| format!("寫入 {} 失敗：{e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workfile_round_trip_overrides_text() {
        let dir = std::env::temp_dir().join(format!("rimcrow-i18n-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut cat = LocaleCatalog::load("en");
        cat.load_user_overrides(&dir);
        let path = cat.default_workfile_path().unwrap();
        cat.export_workfile(&path).unwrap();
        let mut wf: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let key = wf["messages"]
            .as_object()
            .unwrap()
            .keys()
            .next()
            .unwrap()
            .clone();
        wf["messages"] = json!({ key.clone(): {"source": "x", "target": "覆寫文字"} });
        std::fs::write(&path, wf.to_string()).unwrap();
        assert_eq!(cat.import_workfile(&path).unwrap(), 1);
        assert_eq!(cat.t(&key, ""), "覆寫文字");
        let row = cat.rows().into_iter().find(|r| r.key == key).unwrap();
        assert_eq!(row.status, "user");
        let mut fresh = LocaleCatalog::load("en");
        fresh.load_user_overrides(&dir);
        assert_eq!(fresh.t(&key, ""), "覆寫文字");
        assert!(fresh.delete_user_message(&key).unwrap());
        assert_ne!(fresh.t(&key, ""), "覆寫文字");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recording_collects_rendered_keys() {
        let mut cat = LocaleCatalog::load("zh-TW");
        cat.t("a.b", "");
        assert!(cat.seen_keys().is_empty());
        cat.set_recording(true);
        cat.t("a.b", "");
        assert!(cat.seen_keys().contains("a.b"));
    }
}
