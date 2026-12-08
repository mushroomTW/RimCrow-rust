//! `ModsConfig.xml` / RimSort / RimPy / 純文字載入順序解析、寫入與 Diff。

use crate::EngineError;
use quick_xml::Reader;
use quick_xml::Writer;
use quick_xml::events::{BytesEnd, BytesStart, BytesText, Event};
use regex::Regex;
use rimcrow_core::package_tokens::parse_package_token;
use rimcrow_core::text_decode::decode_text_bytes;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::sync::LazyLock;

static RIMSORT_LINE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?P<name>.+?)\s+\[(?P<package_id>[\w.\-]+)\]\[(?P<url>.+)\]\s*$")
        .expect("valid rimsort line regex")
});
static WORKSHOP_URL_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"id=(\d+)").expect("valid workshop id regex"));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoadOrderFormat {
    ModsConfigXml,
    RimPyXml,
    RimSortJson,
    RimCrowJson,
    ShareCode,
    PlainText,
}

/// 統一解析後的載入順序資料。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedLoadOrderData {
    pub format: LoadOrderFormat,
    pub list_name: String,
    pub game_version: String,
    pub package_ids: Vec<String>,
    pub package_tokens: Vec<String>,
    pub mod_names: Vec<String>,
    pub workshop_ids: Vec<String>,
    pub source_urls: Vec<String>,
}

fn push_unique_entry(
    data: &mut ParsedLoadOrderData,
    seen: &mut HashSet<String>,
    raw_token: &str,
    name: &str,
    workshop_id: &str,
    source_url: &str,
) {
    let info = parse_package_token(raw_token);
    if info.canonical_package_id.is_empty() || !seen.insert(info.canonical_package_id.clone()) {
        return;
    }
    data.package_ids.push(info.canonical_package_id.clone());
    data.package_tokens
        .push(if info.normalized_token.is_empty() {
            info.canonical_package_id
        } else {
            info.normalized_token
        });
    data.mod_names.push(name.trim().to_string());
    data.workshop_ids.push(workshop_id.trim().to_string());
    data.source_urls.push(source_url.trim().to_string());
}

/// 解析 `ModsConfig.xml` 檔案，回傳 `(game_version, active_package_tokens)`。
pub fn parse_mods_config_xml(path: &Path) -> Result<(String, Vec<String>), EngineError> {
    let bytes = fs::read(path)?;
    let (text, _) = decode_text_bytes(&bytes);
    let mut reader = Reader::from_str(&text);
    reader.config_mut().check_end_names = false;

    let mut game_version = String::new();
    let mut active_mods = Vec::new();
    let mut in_version = false;
    let mut in_active_mods = false;
    let mut in_li = false;
    let mut buf_text = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let tag = e.name().as_ref().to_string();
                match tag.as_str() {
                    "version" => {
                        in_version = true;
                        buf_text.clear();
                    }
                    "activeMods" => in_active_mods = true,
                    "li" if in_active_mods => {
                        in_li = true;
                        buf_text.clear();
                    }
                    _ => {}
                }
            }
            Ok(Event::End(e)) => {
                let tag = e.name().as_ref().to_string();
                match tag.as_str() {
                    "version" => {
                        game_version = buf_text.trim().to_string();
                        in_version = false;
                    }
                    "activeMods" => in_active_mods = false,
                    "li" if in_li => {
                        let tok = buf_text.trim().to_ascii_lowercase();
                        if !tok.is_empty() {
                            active_mods.push(tok);
                        }
                        in_li = false;
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(e)) => {
                if in_version || in_li {
                    buf_text.push_str(e.as_ref());
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(EngineError::Xml(e.to_string())),
            _ => {}
        }
    }
    Ok((game_version, active_mods))
}

/// 以原子替換方式寫入 `ModsConfig.xml`。
pub fn write_mods_config_xml_atomic(
    path: &Path,
    game_version: &str,
    active_tokens: &[String],
    known_expansions: &[String],
) -> Result<(), EngineError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut writer = Writer::new_with_indent(Cursor::new(Vec::new()), b' ', 2);
    writer
        .write_event(Event::Start(BytesStart::new("ModsConfigData")))
        .map_err(|e| EngineError::Xml(e.to_string()))?;

    writer
        .write_event(Event::Start(BytesStart::new("version")))
        .map_err(|e| EngineError::Xml(e.to_string()))?;
    writer
        .write_event(Event::Text(BytesText::new(game_version)))
        .map_err(|e| EngineError::Xml(e.to_string()))?;
    writer
        .write_event(Event::End(BytesEnd::new("version")))
        .map_err(|e| EngineError::Xml(e.to_string()))?;

    writer
        .write_event(Event::Start(BytesStart::new("activeMods")))
        .map_err(|e| EngineError::Xml(e.to_string()))?;
    for tok in active_tokens {
        writer
            .write_event(Event::Start(BytesStart::new("li")))
            .map_err(|e| EngineError::Xml(e.to_string()))?;
        writer
            .write_event(Event::Text(BytesText::new(tok)))
            .map_err(|e| EngineError::Xml(e.to_string()))?;
        writer
            .write_event(Event::End(BytesEnd::new("li")))
            .map_err(|e| EngineError::Xml(e.to_string()))?;
    }
    writer
        .write_event(Event::End(BytesEnd::new("activeMods")))
        .map_err(|e| EngineError::Xml(e.to_string()))?;

    writer
        .write_event(Event::Start(BytesStart::new("knownExpansions")))
        .map_err(|e| EngineError::Xml(e.to_string()))?;
    for exp in known_expansions {
        writer
            .write_event(Event::Start(BytesStart::new("li")))
            .map_err(|e| EngineError::Xml(e.to_string()))?;
        writer
            .write_event(Event::Text(BytesText::new(exp)))
            .map_err(|e| EngineError::Xml(e.to_string()))?;
        writer
            .write_event(Event::End(BytesEnd::new("li")))
            .map_err(|e| EngineError::Xml(e.to_string()))?;
    }
    writer
        .write_event(Event::End(BytesEnd::new("knownExpansions")))
        .map_err(|e| EngineError::Xml(e.to_string()))?;

    writer
        .write_event(Event::End(BytesEnd::new("ModsConfigData")))
        .map_err(|e| EngineError::Xml(e.to_string()))?;

    let mut xml_out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    xml_out.push_str(&String::from_utf8_lossy(&writer.into_inner().into_inner()));
    xml_out.push('\n');

    let tmp_path = path.with_extension("xml.tmp");
    fs::write(&tmp_path, xml_out)?;
    fs::rename(&tmp_path, path)?;
    Ok(())
}

/// 從文字自動偵測並解析載入順序（RimCrow JSON / RimSort JSON / RimSort 剪貼簿 / XML / 純文字）。
pub fn parse_load_order_text(text: &str) -> Result<ParsedLoadOrderData, EngineError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(EngineError::InvalidFormat("輸入內容為空".to_string()));
    }

    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        let val: Value = serde_json::from_str(trimmed)?;
        let mut data = ParsedLoadOrderData {
            format: LoadOrderFormat::RimCrowJson,
            list_name: "Imported JSON".to_string(),
            game_version: String::new(),
            package_ids: Vec::new(),
            package_tokens: Vec::new(),
            mod_names: Vec::new(),
            workshop_ids: Vec::new(),
            source_urls: Vec::new(),
        };
        let mut seen = HashSet::new();
        if let Some(arr) = val
            .get("mods")
            .and_then(Value::as_array)
            .or_else(|| val.get("active_mods").and_then(Value::as_array))
            .or_else(|| val.as_array())
        {
            for item in arr {
                if let Some(pid) = item.as_str() {
                    push_unique_entry(&mut data, &mut seen, pid, "", "", "");
                } else if let Some(obj) = item.as_object() {
                    let pid = obj
                        .get("package_id")
                        .or_else(|| obj.get("packageId"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let name = obj.get("name").and_then(Value::as_str).unwrap_or("");
                    let wid = obj
                        .get("workshop_id")
                        .or_else(|| obj.get("workshopId"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    push_unique_entry(&mut data, &mut seen, pid, name, wid, "");
                }
            }
            return Ok(data);
        }
    }

    let mut data = ParsedLoadOrderData {
        format: LoadOrderFormat::PlainText,
        list_name: "Imported List".to_string(),
        game_version: String::new(),
        package_ids: Vec::new(),
        package_tokens: Vec::new(),
        mod_names: Vec::new(),
        workshop_ids: Vec::new(),
        source_urls: Vec::new(),
    };
    let mut seen = HashSet::new();
    for line in trimmed.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if let Some(caps) = RIMSORT_LINE_RE.captures(l) {
            let url = caps.name("url").map(|m| m.as_str()).unwrap_or("");
            let wid = WORKSHOP_URL_ID_RE
                .captures(url)
                .and_then(|c| c.get(1))
                .map(|m| m.as_str())
                .unwrap_or("");
            push_unique_entry(
                &mut data,
                &mut seen,
                &caps["package_id"],
                &caps["name"],
                wid,
                url,
            );
        } else {
            push_unique_entry(&mut data, &mut seen, l, "", "", "");
        }
    }
    Ok(data)
}

/// 載入順序差異比對結果。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LoadOrderDiff {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub moved: Vec<(String, usize, usize)>,
}

/// 比對前後兩個載入順序清單的差異。
pub fn diff_load_order(before: &[String], after: &[String]) -> LoadOrderDiff {
    let before_pos: HashMap<&str, usize> = before
        .iter()
        .enumerate()
        .map(|(i, s)| (s.as_str(), i))
        .collect();
    let after_pos: HashMap<&str, usize> = after
        .iter()
        .enumerate()
        .map(|(i, s)| (s.as_str(), i))
        .collect();

    let added = after
        .iter()
        .filter(|id| !before_pos.contains_key(id.as_str()))
        .cloned()
        .collect();
    let removed = before
        .iter()
        .filter(|id| !after_pos.contains_key(id.as_str()))
        .cloned()
        .collect();
    let moved = after
        .iter()
        .enumerate()
        .filter_map(|(new_idx, id)| {
            before_pos
                .get(id.as_str())
                .filter(|&&old_idx| old_idx != new_idx)
                .map(|&old_idx| (id.clone(), old_idx, new_idx))
        })
        .collect();

    LoadOrderDiff {
        added,
        removed,
        moved,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn mods_config_xml_roundtrip() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("ModsConfig.xml");
        let active = vec![
            "brrainz.harmony".to_string(),
            "ludeon.rimworld".to_string(),
            "author.mod_steam".to_string(),
        ];
        write_mods_config_xml_atomic(
            &path,
            "1.5.4104",
            &active,
            &["ludeon.rimworld.biotech".into()],
        )
        .unwrap();
        let (ver, parsed) = parse_mods_config_xml(&path).unwrap();
        assert_eq!(ver, "1.5.4104");
        assert_eq!(parsed, active);
    }
}
