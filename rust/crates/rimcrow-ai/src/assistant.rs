//! AI 助手結構化輸出解析、工具執行循環（含 RimWorld Def 工具）、重複呼叫攔截與 Session Trace。

use crate::AiError;
use crate::contracts::{
    AiAssistantEnvelope, ChatMessage, RequestToolCallTrace, SessionTraceRecord,
};
use crate::gateway::{AiCallConfig, complete_chat};
use crate::json_repair::repair_json_value;
use reqwest::Client;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const ASSISTANT_MAX_LOOPS: usize = 10;

/// 解析 AI 助手最終回覆文字為 `AiAssistantEnvelope`（優先嚴格反序列化，失敗則寬鬆修復，最後純文字兜底）。
pub fn parse_assistant_envelope(raw_text: &str) -> (AiAssistantEnvelope, &'static str) {
    if let Ok(env) = serde_json::from_str::<AiAssistantEnvelope>(raw_text)
        && (!env.analysis.is_empty() || !env.actions.is_empty())
    {
        return (env, "strict_json");
    }

    if let Some(repaired) = repair_json_value(raw_text)
        && let Ok(env) = serde_json::from_value::<AiAssistantEnvelope>(repaired)
    {
        return (env, "repair_json");
    }

    (
        AiAssistantEnvelope {
            analysis: raw_text.trim().to_string(),
            actions: Vec::new(),
        },
        "plain_text_fallback",
    )
}

/// 檢查工具呼叫簽名是否已執行過，防止死循環。
pub fn tool_call_signature(name: &str, arguments_json: &str) -> String {
    format!("{name}|{}", arguments_json.trim())
}

/// 建立空的 Session Trace 記錄。
pub fn new_trace_record(session_id: &str, model: &str) -> SessionTraceRecord {
    SessionTraceRecord {
        session_id: session_id.to_string(),
        model: model.to_string(),
        ..Default::default()
    }
}

/// 助手工具執行介面（供 Def 檢索、日誌查詢等工具實作）。
pub trait AssistantToolExecutor: Send + Sync {
    fn tool_definitions(&self) -> Vec<Value>;
    fn execute(&self, name: &str, arguments_json: &str) -> String;
}

/// 內建 RimWorld Mod / Def 唯讀檢索工具組。
pub struct RimWorldDefToolbox {
    pub mod_roots: Vec<PathBuf>,
}

impl RimWorldDefToolbox {
    pub fn new(mod_roots: Vec<PathBuf>) -> Self {
        Self { mod_roots }
    }

    fn list_mod_folders(&self) -> Vec<String> {
        let mut names = Vec::new();
        for root in &self.mod_roots {
            if let Ok(rd) = std::fs::read_dir(root) {
                for entry in rd.flatten() {
                    if entry.path().is_dir() {
                        names.push(entry.file_name().to_string_lossy().into_owned());
                    }
                }
            }
        }
        names.sort();
        names.truncate(200);
        names
    }

    fn read_mod_about(&self, folder: &str) -> String {
        for root in &self.mod_roots {
            let candidate = root.join(folder).join("About").join("About.xml");
            if candidate.is_file()
                && let Ok(text) = std::fs::read_to_string(&candidate)
            {
                return text.chars().take(4000).collect();
            }
        }
        format!("找不到模組 {folder} 的 About/About.xml")
    }

    fn search_def_xml(&self, query: &str, max_hits: usize) -> String {
        let needle = query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return "查詢關鍵字不可為空".to_string();
        }
        let mut hits = Vec::new();
        for root in &self.mod_roots {
            collect_def_hits(root, &needle, max_hits.min(50), &mut hits);
            if hits.len() >= max_hits.min(50) {
                break;
            }
        }
        if hits.is_empty() {
            format!("未找到包含 `{query}` 的 Def XML 片段")
        } else {
            hits.join("\n")
        }
    }
}

fn collect_def_hits(dir: &Path, needle: &str, limit: usize, out: &mut Vec<String>) {
    if out.len() >= limit {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        if out.len() >= limit {
            break;
        }
        let path = entry.path();
        if path.is_dir() {
            collect_def_hits(&path, needle, limit, out);
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("xml"))
            && let Ok(content) = std::fs::read_to_string(&path)
        {
            for (idx, line) in content.lines().enumerate() {
                if line.to_ascii_lowercase().contains(needle) {
                    out.push(format!(
                        "{}:{}: {}",
                        path.display(),
                        idx + 1,
                        line.trim().chars().take(160).collect::<String>()
                    ));
                    if out.len() >= limit {
                        break;
                    }
                }
            }
        }
    }
}

impl AssistantToolExecutor for RimWorldDefToolbox {
    fn tool_definitions(&self) -> Vec<Value> {
        vec![
            json!({
                "type": "function",
                "function": {
                    "name": "list_mod_folders",
                    "description": "列出本機掃描根目錄下的模組資料夾名稱",
                    "parameters": { "type": "object", "properties": {} }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "read_mod_about",
                    "description": "讀取指定模組資料夾的 About/About.xml 內容",
                    "parameters": {
                        "type": "object",
                        "properties": { "folder": { "type": "string" } },
                        "required": ["folder"]
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "search_def_xml",
                    "description": "在模組 Defs XML 中搜尋指定關鍵字或 defName",
                    "parameters": {
                        "type": "object",
                        "properties": { "query": { "type": "string" } },
                        "required": ["query"]
                    }
                }
            }),
        ]
    }

    fn execute(&self, name: &str, arguments_json: &str) -> String {
        let args: Value = serde_json::from_str(arguments_json).unwrap_or_else(|_| json!({}));
        match name {
            "list_mod_folders" => {
                serde_json::to_string(&self.list_mod_folders()).unwrap_or_default()
            }
            "read_mod_about" => {
                let folder = args["folder"].as_str().unwrap_or("");
                self.read_mod_about(folder)
            }
            "search_def_xml" => {
                let query = args["query"].as_str().unwrap_or("");
                self.search_def_xml(query, 20)
            }
            _ => format!("未知工具: {name}"),
        }
    }
}

/// 執行完整的 AI 助手多輪工具呼叫循環並產出 `AiAssistantEnvelope` 與 `SessionTraceRecord`。
pub async fn run_assistant_loop(
    client: &Client,
    cfg: &AiCallConfig,
    initial_messages: Vec<ChatMessage>,
    executor: &dyn AssistantToolExecutor,
    session_id: &str,
) -> Result<(AiAssistantEnvelope, SessionTraceRecord), AiError> {
    let mut messages = initial_messages;
    let tools = executor.tool_definitions();
    let mut seen_sigs: HashSet<String> = HashSet::new();
    let mut trace = new_trace_record(session_id, &cfg.model);
    trace.provider = cfg.provider;

    for round in 1..=ASSISTANT_MAX_LOOPS {
        let (content, reasoning, calls) =
            complete_chat(client, cfg, &messages, Some(&tools)).await?;
        if calls.is_empty() {
            let (env, mode) = parse_assistant_envelope(&content);
            trace.final_reasoning = reasoning;
            trace.final_output = content;
            trace.parse_mode = mode.to_string();
            return Ok((env, trace));
        }

        trace.tool_rounds = round;
        messages.push(ChatMessage {
            role: "assistant".to_string(),
            content,
            reasoning_content: if reasoning.is_empty() {
                None
            } else {
                Some(reasoning)
            },
            tool_call_id: None,
            tool_calls: calls.clone(),
        });

        let mut any_new = false;
        for tc in calls {
            let sig = tool_call_signature(&tc.name, &tc.arguments_json);
            let result = if seen_sigs.insert(sig) {
                any_new = true;
                executor.execute(&tc.name, &tc.arguments_json)
            } else {
                "此工具呼叫參數已執行過，請直接根據既有資訊回覆。".to_string()
            };
            trace.tool_calls.push(RequestToolCallTrace {
                round,
                name: tc.name.clone(),
                arguments: tc.arguments_json.clone(),
                result_preview: result.chars().take(200).collect(),
            });
            messages.push(ChatMessage {
                role: "tool".to_string(),
                content: result,
                reasoning_content: None,
                tool_call_id: Some(tc.id),
                tool_calls: Vec::new(),
            });
        }
        if !any_new {
            break;
        }
    }

    let (env, mode) = parse_assistant_envelope("已達工具呼叫上限，請縮小問題範圍後重試。");
    trace.parse_mode = mode.to_string();
    Ok((env, trace))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_repaired_and_plain_fallback() {
        let (env, mode) = parse_assistant_envelope(
            "```json\n{\"analysis\": \"診斷完成\", \"actions\": [],}\n```",
        );
        assert_eq!(mode, "repair_json");
        assert_eq!(env.analysis, "診斷完成");

        let (env2, mode2) = parse_assistant_envelope("純文字回覆");
        assert_eq!(mode2, "plain_text_fallback");
        assert_eq!(env2.analysis, "純文字回覆");
    }

    #[test]
    fn def_toolbox_reads_about_and_searches_defs() {
        let dir = std::env::temp_dir().join("rimcrow_ai_def_toolbox_test");
        let _ = std::fs::remove_dir_all(&dir);
        let mod_dir = dir.join("SampleMod");
        std::fs::create_dir_all(mod_dir.join("About")).unwrap();
        std::fs::create_dir_all(mod_dir.join("Defs")).unwrap();
        std::fs::write(
            mod_dir.join("About/About.xml"),
            "<ModMetaData><name>Sample</name></ModMetaData>",
        )
        .unwrap();
        std::fs::write(
            mod_dir.join("Defs/Items.xml"),
            "<Defs><ThingDef><defName>CrowSword</defName></ThingDef></Defs>",
        )
        .unwrap();

        let tb = RimWorldDefToolbox::new(vec![dir.clone()]);
        assert!(
            tb.execute("read_mod_about", r#"{"folder":"SampleMod"}"#)
                .contains("Sample")
        );
        assert!(
            tb.execute("search_def_xml", r#"{"query":"CrowSword"}"#)
                .contains("CrowSword")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
