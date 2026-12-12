//! 嵌入式 6 國語系載入器（直接複用原版 `frontend/src/locales/*.json`）。

use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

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

    /// 匯出目前語言的翻譯工作檔（格式同原版 `locale_export_workfile`），回傳檔案路徑。
    pub fn export_workfile(&self) -> Result<PathBuf, String> {
        let dir = self.user_dir.clone().ok_or("找不到語言包目錄")?;
        let code = self.current_lang.clone();
        let source = self.bundles.get(SOURCE_LOCALE).ok_or("缺少來源語言包")?;
        let mut flat = BTreeMap::new();
        flatten("", source, &mut flat);
        let mut messages = Map::new();
        for (key, src) in flat.into_iter().filter(|(k, _)| !k.starts_with("_meta.")) {
            let target = self
                .user
                .get(&code)
                .and_then(|v| Self::lookup(v, &key))
                .or_else(|| {
                    self.bundles
                        .get(code.as_str())
                        .and_then(|v| Self::lookup(v, &key))
                })
                .unwrap_or("");
            messages.insert(key, json!({"source": src, "target": target}));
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
        let path = dir.join(format!("rimcrow-locale-{code}.work.json"));
        write_json(&path, &workfile)?;
        Ok(path)
    }

    /// 匯入目前語言的翻譯工作檔，非空 target 寫入使用者覆寫語言包，回傳筆數。
    pub fn import_workfile(&mut self) -> Result<usize, String> {
        let dir = self.user_dir.clone().ok_or("找不到語言包目錄")?;
        let code = self.current_lang.clone();
        let path = dir.join(format!("rimcrow-locale-{code}.work.json"));
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("讀取 {} 失敗：{e}", path.display()))?;
        let payload: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let obj = payload.as_object().ok_or("翻譯檔內容不是 JSON 物件")?;
        let messages = match obj.get("messages").and_then(Value::as_object) {
            Some(m) => m.clone(),
            None => obj
                .iter()
                .filter(|(k, _)| k.as_str() != "_meta")
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        };
        let mut user = self.user.get(&code).cloned().unwrap_or_else(|| json!({}));
        let mut count = 0usize;
        for (key, value) in messages {
            if key == "_meta" || key.starts_with("_meta.") {
                continue;
            }
            let target = value.get("target").unwrap_or(&value);
            let Some(text) = target.as_str().filter(|t| !t.trim().is_empty()) else {
                continue;
            };
            set_nested(&mut user, &key, text);
            count += 1;
        }
        if count == 0 {
            return Err("翻譯檔沒有可匯入的譯文".into());
        }
        user["_meta"] = json!({"language": code, "label": code, "type": "user_locale"});
        write_json(&dir.join(format!("{code}.json")), &user)?;
        self.user.insert(code, user);
        Ok(count)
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
        let path = cat.export_workfile().unwrap();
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
        assert_eq!(cat.import_workfile().unwrap(), 1);
        assert_eq!(cat.t(&key, ""), "覆寫文字");
        let mut fresh = LocaleCatalog::load("en");
        fresh.load_user_overrides(&dir);
        assert_eq!(fresh.t(&key, ""), "覆寫文字");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
