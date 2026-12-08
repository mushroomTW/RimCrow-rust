//! 外部翻譯任務契約、JSON 任務交換與 RimWorld Keyed XML 批次寫回工作流。

use crate::AiError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 單一翻譯任務條目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranslationEntry {
    pub key: String,
    pub source_text: String,
    pub translated_text: String,
}

/// 翻譯任務工作集。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TranslationBatch {
    pub target_language: String,
    pub entries: Vec<TranslationEntry>,
}

/// 將翻譯結果套用回扁平語言字典。
pub fn apply_translation_batch(
    target: &mut BTreeMap<String, String>,
    batch: &TranslationBatch,
) -> usize {
    let mut updated = 0usize;
    for entry in &batch.entries {
        let val = entry.translated_text.trim();
        if !entry.key.trim().is_empty() && !val.is_empty() {
            target.insert(entry.key.clone(), val.to_string());
            updated += 1;
        }
    }
    updated
}

/// 匯出外部翻譯任務 JSON 檔。
pub fn export_translation_batch_json(path: &Path, batch: &TranslationBatch) -> Result<(), AiError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| AiError::Gateway(e.to_string()))?;
    }
    let text = serde_json::to_string_pretty(batch)?;
    std::fs::write(path, text).map_err(|e| AiError::Gateway(e.to_string()))
}

/// 匯入外部翻譯任務 JSON 檔。
pub fn import_translation_batch_json(path: &Path) -> Result<TranslationBatch, AiError> {
    let text = std::fs::read_to_string(path).map_err(|e| AiError::Gateway(e.to_string()))?;
    Ok(serde_json::from_str(&text)?)
}

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// 將翻譯批次套用寫入指定模組的 `Languages/<target_language>/Keyed/RimCrow_Translated.xml`。
pub fn apply_translation_batch_to_mod_dir(
    mod_dir: &Path,
    batch: &TranslationBatch,
) -> Result<(PathBuf, usize), AiError> {
    let lang = batch.target_language.trim();
    if lang.is_empty() {
        return Err(AiError::Gateway("target_language 不可為空".to_string()));
    }
    let keyed_dir = mod_dir.join("Languages").join(lang).join("Keyed");
    std::fs::create_dir_all(&keyed_dir).map_err(|e| AiError::Gateway(e.to_string()))?;
    let out_path = keyed_dir.join("RimCrow_Translated.xml");

    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<LanguageData>\n");
    let mut count = 0usize;
    for entry in &batch.entries {
        let k = entry.key.trim();
        let v = entry.translated_text.trim();
        if !k.is_empty() && !v.is_empty() {
            xml.push_str(&format!("  <{k}>{}</{k}>\n", xml_escape(v)));
            count += 1;
        }
    }
    xml.push_str("</LanguageData>\n");
    std::fs::write(&out_path, xml).map_err(|e| AiError::Gateway(e.to_string()))?;
    Ok((out_path, count))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translation_batch_roundtrip_and_xml_write() {
        let dir = std::env::temp_dir().join("rimcrow_ai_translation_test");
        let _ = std::fs::remove_dir_all(&dir);
        let batch = TranslationBatch {
            target_language: "ChineseTraditional".into(),
            entries: vec![TranslationEntry {
                key: "Crow_Greeting".into(),
                source_text: "Hello & Welcome".into(),
                translated_text: "你好 & 歡迎".into(),
            }],
        };
        let json_path = dir.join("task.json");
        export_translation_batch_json(&json_path, &batch).unwrap();
        let loaded = import_translation_batch_json(&json_path).unwrap();
        assert_eq!(loaded, batch);

        let (xml_path, count) = apply_translation_batch_to_mod_dir(&dir, &loaded).unwrap();
        assert_eq!(count, 1);
        let xml = std::fs::read_to_string(&xml_path).unwrap();
        assert!(xml.contains("<Crow_Greeting>你好 &amp; 歡迎</Crow_Greeting>"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
