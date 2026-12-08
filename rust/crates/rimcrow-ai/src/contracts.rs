//! AI 契約與資料結構（對齊 `backend/ai/ai_contracts.py`）。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 支援的 AI Provider 類型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AiProvider {
    #[default]
    OpenAiCompatible,
    Anthropic,
    Gemini,
    Ollama,
}

impl AiProvider {
    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "anthropic" => Self::Anthropic,
            "gemini" => Self::Gemini,
            "ollama" => Self::Ollama,
            _ => Self::OpenAiCompatible,
        }
    }

    pub fn default_base_url(&self) -> &'static str {
        match self {
            Self::OpenAiCompatible => "https://api.openai.com/v1",
            Self::Anthropic => "https://api.anthropic.com",
            Self::Gemini => "https://generativelanguage.googleapis.com",
            Self::Ollama => "http://127.0.0.1:11434",
        }
    }
}

/// OpenAI 相容協議 Endpoint 模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EndpointMode {
    #[default]
    Auto,
    ChatCompletions,
    Responses,
}

/// 深度思考等級。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningMode {
    #[default]
    Off,
    Auto,
    Low,
    Medium,
    High,
    Xhigh,
}

/// 對話訊息。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
}

/// 工具呼叫結構。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments_json: String,
}

/// AI 建議執行的互動式動作卡片。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AiAction {
    #[serde(rename = "type")]
    pub action_type: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub variant: Option<String>,
    #[serde(default)]
    pub payload: Value,
}

/// AI 助手結構化輸出封套。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct AiAssistantEnvelope {
    #[serde(default, alias = "text")]
    pub analysis: String,
    #[serde(default)]
    pub actions: Vec<AiAction>,
}

/// 單輪工具呼叫追蹤。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RequestToolCallTrace {
    pub round: usize,
    pub name: String,
    pub arguments: String,
    pub result_preview: String,
}

/// 請求完整追蹤紀錄（供 Session Trace 檢視器使用）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SessionTraceRecord {
    pub session_id: String,
    pub model: String,
    pub provider: AiProvider,
    pub tool_rounds: usize,
    pub tool_calls: Vec<RequestToolCallTrace>,
    pub final_reasoning: String,
    pub final_output: String,
    pub parse_mode: String,
}
