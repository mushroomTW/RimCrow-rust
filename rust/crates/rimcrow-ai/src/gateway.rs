//! 多協議非同步 AI Gateway（OpenAI Chat/Responses、Anthropic、Gemini、Ollama）。

use crate::AiError;
use crate::contracts::{AiProvider, ChatMessage, EndpointMode, ReasoningMode, ToolCall};
use regex::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::LazyLock;

static VERSION_SEG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^v\d+(?:beta\d*)?$").expect("valid version seg regex"));
static OPENAI_REASONING_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:gpt-5|o(?:1|3|4))(?:$|[-.].*)").expect("valid reasoning regex")
});
static INLINE_THINK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*<think>([\s\S]*?)</think>\s*([\s\S]*)$").expect("valid think regex")
});
static DSML_BLOCK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"<[|｜]{2}DSML[|｜]{2}tool_calls>([\s\S]*?)</[|｜]{2}DSML[|｜]{2}tool_calls>")
        .expect("valid dsml block regex")
});
static DSML_INVOKE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"<[|｜]{2}DSML[|｜]{2}invoke\s+name="([^"]+)">([\s\S]*?)</[|｜]{2}DSML[|｜]{2}invoke>"#,
    )
    .expect("valid dsml invoke regex")
});
static DSML_PARAM_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"<[|｜]{2}DSML[|｜]{2}parameter\s+name="([^"]+)"[^>]*>([\s\S]*?)</[|｜]{2}DSML[|｜]{2}parameter>"#,
    )
    .expect("valid dsml param regex")
});

/// AI 呼叫設定。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiCallConfig {
    pub provider: AiProvider,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub endpoint_mode: EndpointMode,
    pub reasoning_mode: ReasoningMode,
    pub temperature: Option<f64>,
    pub max_output_tokens: Option<u32>,
}

/// 正規化 OpenAI 相容 Base URL（必要時補上 `/v1`）。
pub fn normalize_openai_compatible_base_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return AiProvider::OpenAiCompatible.default_base_url().to_string();
    }
    let last_seg = trimmed.rsplit('/').next().unwrap_or("");
    if VERSION_SEG_RE.is_match(last_seg) {
        trimmed.to_string()
    } else {
        format!("{trimmed}/v1")
    }
}

pub fn is_official_openai_base_url(base_url: &str) -> bool {
    let lower = base_url.to_ascii_lowercase();
    lower.contains("://api.openai.com") || lower.contains(".openai.com/")
}

pub fn is_openai_reasoning_model(model: &str) -> bool {
    OPENAI_REASONING_RE.is_match(model.trim())
}

/// 剝除回覆開頭內嵌的 `<think>...</think>` 思考區塊。
pub fn split_inline_reasoning(content: &str) -> (String, String) {
    if let Some(caps) = INLINE_THINK_RE.captures(content) {
        let think = caps.get(1).map(|m| m.as_str().trim()).unwrap_or("");
        let body = caps.get(2).map(|m| m.as_str()).unwrap_or("");
        (think.to_string(), body.to_string())
    } else {
        (String::new(), content.to_string())
    }
}

/// 解析 DeepSeek / 相容模型正文中的 DSML 偽工具呼叫。
pub fn parse_dsml_tool_calls(content: &str) -> (String, Vec<ToolCall>) {
    let Some(block_caps) = DSML_BLOCK_RE.captures(content) else {
        return (content.to_string(), Vec::new());
    };
    let inner = block_caps.get(1).map(|m| m.as_str()).unwrap_or("");
    let mut calls = Vec::new();
    for (idx, inv) in DSML_INVOKE_RE.captures_iter(inner).enumerate() {
        let name = inv.get(1).map(|m| m.as_str()).unwrap_or("").to_string();
        let body = inv.get(2).map(|m| m.as_str()).unwrap_or("");
        let mut args = serde_json::Map::new();
        for p in DSML_PARAM_RE.captures_iter(body) {
            let k = p.get(1).map(|m| m.as_str()).unwrap_or("").to_string();
            let v = p.get(2).map(|m| m.as_str().trim()).unwrap_or("");
            let parsed_v =
                serde_json::from_str::<Value>(v).unwrap_or_else(|_| Value::String(v.to_string()));
            args.insert(k, parsed_v);
        }
        calls.push(ToolCall {
            id: format!("dsml_call_{idx}"),
            name,
            arguments_json: Value::Object(args).to_string(),
        });
    }
    let cleaned = DSML_BLOCK_RE.replace_all(content, "").trim().to_string();
    (cleaned, calls)
}

/// 組裝符合目標模型能力與協議的 OpenAI Chat Completions 請求載荷。
pub fn build_openai_chat_payload(
    cfg: &AiCallConfig,
    messages: &[ChatMessage],
    tools: Option<&[Value]>,
    stream: bool,
) -> Value {
    let official_reasoning =
        is_official_openai_base_url(&cfg.base_url) && is_openai_reasoning_model(&cfg.model);

    let msg_json: Vec<Value> = messages
        .iter()
        .map(|m| {
            let mut obj = json!({ "role": m.role, "content": m.content });
            if let Some(id) = &m.tool_call_id {
                obj["tool_call_id"] = Value::String(id.clone());
            }
            obj
        })
        .collect();

    let mut payload = json!({
        "model": cfg.model,
        "messages": msg_json,
        "stream": stream,
    });

    if let Some(temp) = cfg.temperature
        && !official_reasoning
    {
        payload["temperature"] = json!(temp);
    }
    if let Some(max_tok) = cfg.max_output_tokens {
        if official_reasoning {
            payload["max_completion_tokens"] = json!(max_tok);
        } else {
            payload["max_tokens"] = json!(max_tok);
        }
    }
    if let Some(t) = tools
        && !t.is_empty()
    {
        payload["tools"] = Value::Array(t.to_vec());
    }
    if official_reasoning && !matches!(cfg.reasoning_mode, ReasoningMode::Off | ReasoningMode::Auto)
    {
        let effort = match cfg.reasoning_mode {
            ReasoningMode::Low => "low",
            ReasoningMode::Medium => "medium",
            ReasoningMode::High | ReasoningMode::Xhigh => "high",
            _ => "medium",
        };
        payload["reasoning_effort"] = json!(effort);
    }
    payload
}

/// 建構各協議（OpenAI Chat/Responses、Anthropic、Gemini、Ollama）之請求目標 URL、額外標頭與 JSON 載荷。
pub fn build_protocol_request(
    cfg: &AiCallConfig,
    messages: &[ChatMessage],
    tools: Option<&[Value]>,
) -> (String, Vec<(String, String)>, Value) {
    let raw_base = cfg.base_url.trim().trim_end_matches('/');
    let effective_base = if raw_base.is_empty() {
        cfg.provider.default_base_url().to_string()
    } else {
        raw_base.to_string()
    };
    let key = cfg.api_key.trim();

    match cfg.provider {
        AiProvider::OpenAiCompatible => {
            let base = normalize_openai_compatible_base_url(&effective_base);
            let auth_key = if key.is_empty() { "dummy_key" } else { key };
            let headers = vec![("Authorization".to_string(), format!("Bearer {auth_key}"))];
            if cfg.endpoint_mode == EndpointMode::Responses {
                let url = format!("{base}/responses");
                let input: Vec<Value> = messages
                    .iter()
                    .map(|m| json!({ "role": m.role, "content": m.content }))
                    .collect();
                let mut payload = json!({
                    "model": cfg.model,
                    "input": input,
                });
                if let Some(max_tok) = cfg.max_output_tokens {
                    payload["max_output_tokens"] = json!(max_tok);
                }
                if let Some(t) = tools
                    && !t.is_empty()
                {
                    payload["tools"] = Value::Array(t.to_vec());
                }
                (url, headers, payload)
            } else {
                let url = format!("{base}/chat/completions");
                let payload = build_openai_chat_payload(cfg, messages, tools, false);
                (url, headers, payload)
            }
        }
        AiProvider::Anthropic => {
            let url = if effective_base.ends_with("/v1") {
                format!("{effective_base}/messages")
            } else {
                format!("{effective_base}/v1/messages")
            };
            let mut system_parts = Vec::new();
            let mut anthropic_msgs = Vec::new();
            for m in messages {
                if m.role == "system" {
                    system_parts.push(m.content.as_str());
                } else {
                    let role = if m.role == "assistant" {
                        "assistant"
                    } else {
                        "user"
                    };
                    anthropic_msgs.push(json!({ "role": role, "content": m.content }));
                }
            }
            let mut payload = json!({
                "model": cfg.model,
                "max_tokens": cfg.max_output_tokens.unwrap_or(4096),
                "messages": anthropic_msgs,
            });
            if !system_parts.is_empty() {
                payload["system"] = json!(system_parts.join("\n\n"));
            }
            if let Some(temp) = cfg.temperature {
                payload["temperature"] = json!(temp);
            }
            let headers = vec![
                ("x-api-key".to_string(), key.to_string()),
                ("anthropic-version".to_string(), "2023-06-01".to_string()),
            ];
            (url, headers, payload)
        }
        AiProvider::Gemini => {
            let base = if effective_base.contains("/v1beta") {
                effective_base
            } else {
                format!("{effective_base}/v1beta")
            };
            let url = format!("{base}/models/{}:generateContent?key={key}", cfg.model);
            let mut system_parts = Vec::new();
            let mut contents = Vec::new();
            for m in messages {
                if m.role == "system" {
                    system_parts.push(m.content.as_str());
                } else {
                    let role = if m.role == "assistant" {
                        "model"
                    } else {
                        "user"
                    };
                    contents.push(json!({
                        "role": role,
                        "parts": [{ "text": m.content }]
                    }));
                }
            }
            let mut payload = json!({ "contents": contents });
            if !system_parts.is_empty() {
                payload["systemInstruction"] = json!({
                    "parts": [{ "text": system_parts.join("\n\n") }]
                });
            }
            let mut gen_cfg = serde_json::Map::new();
            if let Some(temp) = cfg.temperature {
                gen_cfg.insert("temperature".into(), json!(temp));
            }
            if let Some(max_tok) = cfg.max_output_tokens {
                gen_cfg.insert("maxOutputTokens".into(), json!(max_tok));
            }
            if !gen_cfg.is_empty() {
                payload["generationConfig"] = Value::Object(gen_cfg);
            }
            (url, Vec::new(), payload)
        }
        AiProvider::Ollama => {
            let url = format!("{effective_base}/api/chat");
            let msg_json: Vec<Value> = messages
                .iter()
                .map(|m| json!({ "role": m.role, "content": m.content }))
                .collect();
            let mut payload = json!({
                "model": cfg.model,
                "messages": msg_json,
                "stream": false,
            });
            if let Some(t) = tools
                && !t.is_empty()
            {
                payload["tools"] = Value::Array(t.to_vec());
            }
            (url, Vec::new(), payload)
        }
    }
}

/// 依協議解析回應 JSON 為 `(content, reasoning, tool_calls)`。
pub fn parse_protocol_response(
    provider: AiProvider,
    endpoint_mode: EndpointMode,
    resp: &Value,
) -> (String, String, Vec<ToolCall>) {
    let (raw_content, mut reasoning, mut calls) = match provider {
        AiProvider::OpenAiCompatible if endpoint_mode == EndpointMode::Responses => {
            let text = resp["output_text"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| {
                    resp["output"]
                        .as_array()
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|item| item["content"].as_array())
                                .flatten()
                                .filter_map(|part| part["text"].as_str())
                                .collect::<Vec<_>>()
                                .join("")
                        })
                        .unwrap_or_default()
                });
            (text, String::new(), Vec::new())
        }
        AiProvider::OpenAiCompatible => {
            let msg = &resp["choices"][0]["message"];
            let text = msg["content"].as_str().unwrap_or("").to_string();
            let reason = msg["reasoning_content"]
                .as_str()
                .or_else(|| msg["reasoning"].as_str())
                .unwrap_or("")
                .to_string();
            let mut tcs = Vec::new();
            if let Some(arr) = msg["tool_calls"].as_array() {
                for tc in arr {
                    tcs.push(ToolCall {
                        id: tc["id"].as_str().unwrap_or("").to_string(),
                        name: tc["function"]["name"].as_str().unwrap_or("").to_string(),
                        arguments_json: tc["function"]["arguments"]
                            .as_str()
                            .unwrap_or("{}")
                            .to_string(),
                    });
                }
            }
            (text, reason, tcs)
        }
        AiProvider::Anthropic => {
            let mut texts = Vec::new();
            let mut thinks = Vec::new();
            let mut tcs = Vec::new();
            if let Some(blocks) = resp["content"].as_array() {
                for b in blocks {
                    match b["type"].as_str().unwrap_or("") {
                        "text" => {
                            if let Some(t) = b["text"].as_str() {
                                texts.push(t);
                            }
                        }
                        "thinking" => {
                            if let Some(t) = b["thinking"].as_str() {
                                thinks.push(t);
                            }
                        }
                        "tool_use" => {
                            tcs.push(ToolCall {
                                id: b["id"].as_str().unwrap_or("").to_string(),
                                name: b["name"].as_str().unwrap_or("").to_string(),
                                arguments_json: b["input"].to_string(),
                            });
                        }
                        _ => {}
                    }
                }
            }
            (texts.join(""), thinks.join("\n"), tcs)
        }
        AiProvider::Gemini => {
            let mut texts = Vec::new();
            if let Some(parts) = resp["candidates"][0]["content"]["parts"].as_array() {
                for p in parts {
                    if let Some(t) = p["text"].as_str() {
                        texts.push(t);
                    }
                }
            }
            (texts.join(""), String::new(), Vec::new())
        }
        AiProvider::Ollama => {
            let msg = &resp["message"];
            let text = msg["content"].as_str().unwrap_or("").to_string();
            let mut tcs = Vec::new();
            if let Some(arr) = msg["tool_calls"].as_array() {
                for (idx, tc) in arr.iter().enumerate() {
                    tcs.push(ToolCall {
                        id: format!("ollama_call_{idx}"),
                        name: tc["function"]["name"].as_str().unwrap_or("").to_string(),
                        arguments_json: tc["function"]["arguments"].to_string(),
                    });
                }
            }
            (text, String::new(), tcs)
        }
    };

    let (inline_think, stripped_content) = split_inline_reasoning(&raw_content);
    if reasoning.is_empty() && !inline_think.is_empty() {
        reasoning = inline_think;
    }

    let final_content = if calls.is_empty() {
        let (cleaned, dsml_calls) = parse_dsml_tool_calls(&stripped_content);
        if !dsml_calls.is_empty() {
            calls = dsml_calls;
        }
        cleaned
    } else {
        stripped_content
    };

    (final_content, reasoning, calls)
}

/// 執行非串流對話補全（依 `cfg.provider` 與 `cfg.endpoint_mode` 自動分派協議）。
pub async fn complete_chat(
    client: &Client,
    cfg: &AiCallConfig,
    messages: &[ChatMessage],
    tools: Option<&[Value]>,
) -> Result<(String, String, Vec<ToolCall>), AiError> {
    let (url, headers, payload) = build_protocol_request(cfg, messages, tools);
    let mut req = client.post(&url).json(&payload);
    for (k, v) in headers {
        req = req.header(k, v);
    }
    let resp: Value = req.send().await?.error_for_status()?.json().await?;
    Ok(parse_protocol_response(
        cfg.provider,
        cfg.endpoint_mode,
        &resp,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_normalization_and_reasoning_sanitization() {
        assert_eq!(
            normalize_openai_compatible_base_url("http://127.0.0.1:1234"),
            "http://127.0.0.1:1234/v1"
        );
        assert_eq!(
            normalize_openai_compatible_base_url("https://api.openai.com/v1"),
            "https://api.openai.com/v1"
        );

        let cfg = AiCallConfig {
            provider: AiProvider::OpenAiCompatible,
            base_url: "https://api.openai.com/v1".into(),
            api_key: "sk-test".into(),
            model: "o3-mini".into(),
            endpoint_mode: EndpointMode::Auto,
            reasoning_mode: ReasoningMode::High,
            temperature: Some(0.7),
            max_output_tokens: Some(1024),
        };
        let payload = build_openai_chat_payload(&cfg, &[], None, false);
        assert!(payload.get("temperature").is_none());
        assert_eq!(payload["max_completion_tokens"], 1024);
        assert_eq!(payload["reasoning_effort"], "high");

        let (think, body) = split_inline_reasoning("<think>推理中</think>最終答案");
        assert_eq!(think, "推理中");
        assert_eq!(body, "最終答案");
    }

    #[test]
    fn multi_protocol_request_and_response_routing() {
        let msgs = vec![
            ChatMessage {
                role: "system".into(),
                content: "sys".into(),
                reasoning_content: None,
                tool_call_id: None,
                tool_calls: Vec::new(),
            },
            ChatMessage {
                role: "user".into(),
                content: "hi".into(),
                reasoning_content: None,
                tool_call_id: None,
                tool_calls: Vec::new(),
            },
        ];

        // Anthropic
        let anth = AiCallConfig {
            provider: AiProvider::Anthropic,
            base_url: String::new(),
            api_key: "anth-key".into(),
            model: "claude-3-7-sonnet".into(),
            endpoint_mode: EndpointMode::Auto,
            reasoning_mode: ReasoningMode::Off,
            temperature: None,
            max_output_tokens: Some(512),
        };
        let (url, hdrs, body) = build_protocol_request(&anth, &msgs, None);
        assert!(url.ends_with("/v1/messages"));
        assert!(
            hdrs.iter()
                .any(|(k, v)| k == "x-api-key" && v == "anth-key")
        );
        assert_eq!(body["system"], "sys");
        let (text, _, _) = parse_protocol_response(
            AiProvider::Anthropic,
            EndpointMode::Auto,
            &json!({ "content": [{ "type": "text", "text": "hello anthropic" }] }),
        );
        assert_eq!(text, "hello anthropic");

        // Gemini
        let gem = AiCallConfig {
            provider: AiProvider::Gemini,
            base_url: String::new(),
            api_key: "gem-key".into(),
            model: "gemini-2.5-flash".into(),
            endpoint_mode: EndpointMode::Auto,
            reasoning_mode: ReasoningMode::Off,
            temperature: None,
            max_output_tokens: None,
        };
        let (g_url, _, _) = build_protocol_request(&gem, &msgs, None);
        assert!(g_url.contains("gemini-2.5-flash:generateContent?key=gem-key"));
        let (g_text, _, _) = parse_protocol_response(
            AiProvider::Gemini,
            EndpointMode::Auto,
            &json!({ "candidates": [{ "content": { "parts": [{ "text": "hello gemini" }] } }] }),
        );
        assert_eq!(g_text, "hello gemini");

        // Ollama
        let oll = AiCallConfig {
            provider: AiProvider::Ollama,
            base_url: String::new(),
            api_key: String::new(),
            model: "qwen2.5".into(),
            endpoint_mode: EndpointMode::Auto,
            reasoning_mode: ReasoningMode::Off,
            temperature: None,
            max_output_tokens: None,
        };
        let (o_url, _, _) = build_protocol_request(&oll, &msgs, None);
        assert!(o_url.ends_with("/api/chat"));

        // OpenAI Responses
        let oai_resp = AiCallConfig {
            provider: AiProvider::OpenAiCompatible,
            base_url: "https://api.openai.com/v1".into(),
            api_key: "sk-1".into(),
            model: "gpt-4.1".into(),
            endpoint_mode: EndpointMode::Responses,
            reasoning_mode: ReasoningMode::Off,
            temperature: None,
            max_output_tokens: None,
        };
        let (r_url, _, _) = build_protocol_request(&oai_resp, &msgs, None);
        assert!(r_url.ends_with("/responses"));
        let (r_text, _, _) = parse_protocol_response(
            AiProvider::OpenAiCompatible,
            EndpointMode::Responses,
            &json!({ "output_text": "hello responses" }),
        );
        assert_eq!(r_text, "hello responses");
    }
}
