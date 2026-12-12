//! Multiplayer 聯機相容性對照（對齊原版 `mgr_multiplayer_compat.py`）：
//! 官方相容表依工坊 ID／名稱對應狀態，MP Compat 原始碼中的 `MpCompatFor("...")` 視為可修正。

use regex::Regex;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

pub const MULTIPLAYER_PACKAGE_ID: &str = "rwmt.multiplayer";
pub const MP_COMPAT_PACKAGE_ID: &str = "rwmt.multiplayercompatibility";
pub const MP_COMPAT_DEFAULT_SOURCE_URL: &str =
    "https://github.com/rwmt/Multiplayer-Compatibility/archive/refs/heads/master.zip";

pub fn status_label(status: u8) -> &'static str {
    match status {
        1 => "不相容",
        2 => "勉強可用",
        3 => "基本可用",
        4 => "完全可用",
        _ => "未知",
    }
}

pub fn status_description(status: u8) -> &'static str {
    match status {
        1 => "官方相容表標記為無法正常聯機使用。",
        2 => "官方相容表標記為可執行，但較多或重要功能不可用。",
        3 => "官方相容表標記為可執行，但少量功能可能不可用。",
        4 => "官方相容表標記為功能可正常使用。",
        _ => "官方相容表暫無明確結論。",
    }
}

/// 原版 `_normalize_package_id`：小寫並去掉 `_steam` / `_local` 尾碼。
pub fn normalize_mp_package_id(value: &str) -> String {
    let lower = value.trim().to_lowercase();
    let s = lower.strip_suffix("_steam").unwrap_or(&lower);
    s.strip_suffix("_local").unwrap_or(s).to_string()
}

fn normalize_status(v: Option<&Value>) -> u8 {
    let n = match v {
        Some(Value::Number(n)) => n.as_i64(),
        Some(Value::String(s)) => s.trim().parse().ok(),
        Some(Value::Bool(b)) => Some(i64::from(*b)),
        _ => None,
    };
    n.filter(|n| (0..=4).contains(n)).map_or(0, |n| n as u8)
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct OfficialRecord {
    pub status: u8,
    pub name: String,
    pub notes: String,
}

/// 已載入的官方相容表與 MP Compat 適配包名。
#[derive(Debug, Clone, Default)]
pub struct MpCompatIndex {
    pub by_workshop: HashMap<String, OfficialRecord>,
    pub by_name: HashMap<String, OfficialRecord>,
    pub patched_ids: HashSet<String>,
}

/// 原版 `_load_official_records`：`payload.mods` 或頂層陣列。
pub fn parse_official_records(payload: &Value) -> MpCompatIndex {
    let records = payload.get("mods").unwrap_or(payload);
    let mut idx = MpCompatIndex::default();
    for item in records
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v.is_object())
    {
        let s = |k: &str| match item.get(k) {
            Some(Value::String(s)) => s.trim().to_string(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        let workshop_id = match s("workshopId") {
            w if w.is_empty() => s("workshop_id"),
            w => w,
        };
        let record = OfficialRecord {
            status: normalize_status(item.get("status")),
            name: s("name"),
            notes: s("notes"),
        };
        if !workshop_id.is_empty() {
            idx.by_workshop.insert(workshop_id, record.clone());
        }
        let name_key = record.name.to_lowercase();
        if !name_key.is_empty() {
            idx.by_name.insert(name_key, record);
        }
    }
    idx
}

/// 原版 `_load_mp_compat_package_ids`：接受陣列或含 package_ids 等鍵的物件。
pub fn parse_mp_compat_package_ids(payload: &Value) -> HashSet<String> {
    let mut values: Vec<&Value> = Vec::new();
    match payload {
        Value::Array(list) => values.extend(list),
        Value::Object(map) => {
            for key in ["package_ids", "packageIds", "packages", "mods"] {
                if let Some(Value::Array(list)) = map.get(key) {
                    values.extend(list);
                }
            }
        }
        _ => {}
    }
    let mut ids: HashSet<String> = values
        .into_iter()
        .filter_map(|v| match v {
            Value::String(s) => Some(s.clone()),
            Value::Object(o) => ["package_id", "packageId", "id"]
                .iter()
                .find_map(|k| o.get(*k).and_then(Value::as_str).map(str::to_string)),
            _ => None,
        })
        .map(|s| normalize_mp_package_id(&s))
        .filter(|s| !s.is_empty())
        .collect();
    if let Some(Value::Object(db)) = payload.get("database") {
        ids.extend(
            db.keys()
                .map(|k| normalize_mp_package_id(k))
                .filter(|s| !s.is_empty()),
        );
    }
    ids
}

fn read_json(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

/// 讀取兩份資料檔；任一不存在時對應部分為空。
pub fn load_index(official_path: &Path, package_ids_path: &Path) -> MpCompatIndex {
    let mut idx = read_json(official_path)
        .map(|v| parse_official_records(&v))
        .unwrap_or_default();
    idx.patched_ids = read_json(package_ids_path)
        .map(|v| parse_mp_compat_package_ids(&v))
        .unwrap_or_default();
    idx
}

/// 解 C# 一般字串跳脫（原版以 `unicode_escape` 解碼）。
fn decode_csharp_string(raw: &str) -> String {
    let mut out = String::new();
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('0') => out.push('\0'),
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    Some(ch) => out.push(ch),
                    None => {
                        out.push_str("\\u");
                        out.push_str(&hex);
                    }
                }
            }
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// 原版 `extract_mp_compat_package_ids_from_source`。
pub fn extract_package_ids_from_source(source: &str) -> HashSet<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r#"MpCompatFor\s*\(\s*@?"((?:[^"\\]|\\.)*)"\s*\)"#)
            .expect("MpCompatFor 正規表示式")
    });
    re.captures_iter(source)
        .map(|c| normalize_mp_package_id(&decode_csharp_string(&c[1])))
        .filter(|s| !s.is_empty())
        .collect()
}

/// 原版 `prepare_mp_compat_cache`：從 MP Compat 原始碼 ZIP 的 Source / Source_Referenced
/// 底下 `.cs` 擷取包名，產生快取 JSON（GitHub ZIP 註解為 40 碼提交 SHA 時一併記錄；`source_url` 空白時不記錄）。
pub fn build_mp_compat_cache(archive: &Path, source_url: &str) -> Result<Value, String> {
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(archive).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes))
        .map_err(|e| format!("不是有效的 ZIP：{e}"))?;
    let mut ids = HashSet::new();
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).map_err(|e| e.to_string())?;
        let name = format!("/{}", file.name().replace('\\', "/"));
        if !name.to_lowercase().ends_with(".cs")
            || !(name.contains("/Source/") || name.contains("/Source_Referenced/"))
        {
            continue;
        }
        let mut buf = Vec::new();
        file.read_to_end(&mut buf).map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&buf);
        ids.extend(extract_package_ids_from_source(
            text.trim_start_matches('\u{feff}'),
        ));
    }
    if ids.is_empty() {
        return Err("未能從 MP Compat 原始碼中解析到適配包名".into());
    }
    let comment = String::from_utf8_lossy(zip.comment()).trim().to_string();
    let mut sorted: Vec<String> = ids.into_iter().collect();
    sorted.sort();
    let generated_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let mut source = json!({
        "signature": hex::encode(Sha256::digest(&bytes)),
        "generated_at": generated_at,
    });
    if !source_url.is_empty() {
        source["url"] = json!(source_url);
    }
    if comment.len() == 40 && comment.chars().all(|c| c.is_ascii_hexdigit()) {
        source["source_id"] = json!(comment);
        source["source_id_type"] = json!("github_commit");
    }
    Ok(json!({"package_ids": sorted, "source": source}))
}

/// 單一模組的聯機相容狀態（原版 `_build_mod_status` 的展示欄位）。
#[derive(Debug, Clone, PartialEq)]
pub struct MpModStatus {
    pub effective_status: u8,
    /// official / xml_only / unknown
    pub status_source: &'static str,
    pub notes: String,
    pub has_patch: bool,
    pub patch_effective: bool,
}

/// `code_dll` 統計為 0 視為純 XML 模組（原版 `_is_multiplayer_xml_only`）。
pub fn is_xml_only(file_stats: &Value) -> bool {
    match file_stats.get("code_dll") {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) <= 0,
        Some(Value::String(s)) => s.trim().parse::<i64>().is_ok_and(|n| n <= 0),
        None | Some(Value::Null) => true,
        _ => false,
    }
}

pub fn mod_status(
    idx: &MpCompatIndex,
    package_id: &str,
    workshop_id: Option<&str>,
    name: &str,
    file_stats: &Value,
    active_ids: &HashSet<String>,
) -> MpModStatus {
    let pid = normalize_mp_package_id(package_id);
    let official = workshop_id
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .and_then(|w| idx.by_workshop.get(w))
        .or_else(|| idx.by_name.get(&name.trim().to_lowercase()));
    let official_status = official.map_or(0, |r| r.status);
    let xml_only = is_xml_only(file_stats);
    let (effective_status, status_source) = if (1..=4).contains(&official_status) {
        (official_status, "official")
    } else if xml_only {
        (4, "xml_only")
    } else {
        (0, "unknown")
    };
    let has_patch = idx.patched_ids.contains(&pid);
    MpModStatus {
        effective_status,
        status_source,
        notes: official.map(|r| r.notes.clone()).unwrap_or_default(),
        has_patch,
        patch_effective: has_patch
            && active_ids.contains(&pid)
            && active_ids.contains(MP_COMPAT_PACKAGE_ID),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_mp_compat_ids_with_escapes() {
        let src = r#"
            [MpCompatFor("Owlchemist.SimpleUtilitiesCore")] class A {}
            [MpCompatFor( @"Foo.Bar_steam" )] class B {}
            [MpCompatFor("EscApe.Mod")] class C {}
        "#;
        let ids = extract_package_ids_from_source(src);
        assert!(ids.contains("owlchemist.simpleutilitiescore"));
        assert!(ids.contains("foo.bar"));
        assert!(ids.contains("escape.mod"));
    }

    #[test]
    fn status_prefers_workshop_then_name_then_xml_only() {
        let payload = json!({"mods": [
            {"workshopId": "123", "name": "Alpha", "status": 2, "notes": "部分問題"},
            {"name": "Beta", "status": "3"},
            {"name": "Gamma", "status": 9}
        ]});
        let mut idx = parse_official_records(&payload);
        idx.patched_ids = parse_mp_compat_package_ids(&json!({"package_ids": ["a.b"]}));
        let dll = json!({"code_dll": 2});
        let active: HashSet<String> = ["a.b".to_string(), MP_COMPAT_PACKAGE_ID.to_string()].into();
        let s = mod_status(&idx, "a.b", Some("123"), "x", &dll, &active);
        assert_eq!((s.effective_status, s.status_source), (2, "official"));
        assert_eq!(s.notes, "部分問題");
        assert!(s.has_patch && s.patch_effective);
        let s = mod_status(&idx, "c.d", None, "beta", &dll, &active);
        assert_eq!(s.effective_status, 3);
        let s = mod_status(&idx, "c.d", None, "Gamma", &json!({"code_dll": 0}), &active);
        assert_eq!((s.effective_status, s.status_source), (4, "xml_only"));
        let s = mod_status(&idx, "c.d", None, "none", &dll, &HashSet::new());
        assert_eq!((s.effective_status, s.status_source), (0, "unknown"));
    }

    #[test]
    fn builds_cache_from_zip() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("rimcrow-mpc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("src.zip");
        {
            let f = std::fs::File::create(&zip_path).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let opt = zip::write::SimpleFileOptions::default();
            w.start_file("repo-master/Source/Mods/A.cs", opt).unwrap();
            w.write_all(br#"[MpCompatFor("X.Y")]"#).unwrap();
            w.start_file("repo-master/Other/B.cs", opt).unwrap();
            w.write_all(br#"[MpCompatFor("Ignored.Mod")]"#).unwrap();
            let _ = w.set_comment("0123456789abcdef0123456789abcdef01234567");
            w.finish().unwrap();
        }
        let v = build_mp_compat_cache(&zip_path, "u").unwrap();
        assert_eq!(v["package_ids"], json!(["x.y"]));
        assert_eq!(v["source"]["source_id_type"], "github_commit");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod live_tests {
    /// 實連網路：`cargo test -p rimcrow-services mp_compat_live -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn mp_compat_live_build() {
        let bytes = reqwest::get(super::MP_COMPAT_DEFAULT_SOURCE_URL)
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .bytes()
            .await
            .unwrap();
        let dir = std::env::temp_dir().join(format!("rimcrow-mpc-live-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("src.zip");
        std::fs::write(&zip_path, &bytes).unwrap();
        let v = super::build_mp_compat_cache(&zip_path, "").unwrap();
        let ids = v["package_ids"].as_array().unwrap();
        println!("ids={} source={}", ids.len(), v["source"]);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(ids.len() > 50);
    }
}
