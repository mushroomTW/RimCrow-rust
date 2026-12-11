//! 單次結構化 AI 任務：模組別名／備註批次產生與通用分段翻譯。
//! 提示詞與輸出協議逐字沿用原版 `def_entries.py` / `def_output_contracts.py`。

use crate::AiError;
use crate::contracts::ChatMessage;
use crate::gateway::{AiCallConfig, complete_chat};
use crate::json_repair::repair_json_value;
use reqwest::Client;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

const ALIAS_SYSTEM: &str = "你是一位深耕 RimWorld 社区多年的资深玩家，也是一位极具亲和力的模组讲解员。你的任务是把复杂的模组信息翻译成连完全不懂电脑的新手玩家都能瞬间听懂的话。\n\n任务：接收一组原始 Mod 数据，生成通俗易懂的别名和备注。\n\n1. 别名 (alias_name) 准则：\n- 必须原样保留名称中的元数据（如果有），如 [作者名]、(版本如：Continued) 等，严禁改动这些括号内容。\n- 核心名称要像玩家在群里聊天一样自然，直接称呼功能或物品，表述模糊的可以用“XX补丁”、“XX扩展”、“XX增强”等直观词汇。\n\n2. 备注 (notes) 准则：\n- 禁止使用专业术语：严禁出现“注入”、“XML”、“Def”、“程序集”、“算法”等词汇。\n- 功能导向：直接告诉玩家装了这个之后会多出什么，或者它帮你解决了哪个痛点。\n- 语言风格：通俗易懂，极致白话，像老大哥带新手，不要像说明书。\n\n补充要求：\n- 每条结果都必须对应输入中的 package_id，不要改写或猜测不存在的包名。\n- 所有生成内容必须使用 {target_lang}。\n- 如果某个模组信息不足，可以把 alias_name 或 notes 留空，但不要编造。";
const ALIAS_USER: &str =
    "请根据指令将以下模组数据转化为面向新手的通俗别名与备注：\n{mod_alias_input_json}";
const ALIAS_CONTRACT: &str = "最终输出协议：\n- 你的最终输出必须是单个 JSON 数组，不要输出 Markdown 代码块，不要补充额外解释。\n- 数组中每一项固定为: {\"package_id\":\"输入中的原始包名\",\"alias_name\":\"通俗别名\",\"notes\":\"面向新手的说明\"}。\n- `package_id` 必须与输入完全一致，不允许改写、翻译或凭空新增。\n- `alias_name` 与 `notes` 可以留空字符串，但字段本身不能缺失。\n- 不要输出数组之外的任何内容。";

const TRANSLATION_SYSTEM: &str = "你是游戏内容翻译器，负责把输入 segments 翻译为目标语言。\n\n翻译要求：\n1. 只翻译每个 segment 的 text，不要改写 key、role 或增删 segment。\n2. 保留原文格式，包括换行、URL、图片标记、Steam/Unity 富文本标签、版本号、包名、文件名和 ID。\n3. 标题、名称和说明可以结合上下文自然翻译，但不要加入原文没有的新宣传语或功能判断。\n4. 如果提供术语表，优先按术语表统一译名；术语表没有覆盖的内容按上下文翻译。\n5. 如果某段内容已经是目标语言，也要按用户请求正常处理，可做轻微润色，但不要改变事实。\n6. 必须返回所有 required keys，尤其是 title、name 这类短文本，不能因为短或像专有名词就跳过。";
const TRANSLATION_USER: &str = "目标语言：{target_lang}\n原文格式：{source_format}\n上下文：{translation_context}\n\n术语表：\n{glossary_block}\n\n必须返回的 keys：{required_segment_keys}\n\n输入 JSON：\n{translation_input_json}";
const TRANSLATION_CONTRACT: &str = "最终输出协议：\n- 你的最终输出必须是单个 JSON 对象，不要输出 Markdown 代码块，不要补充额外解释。\n- JSON 结构固定为: {\"segments\":[{\"key\":\"输入 key\",\"text\":\"译文\"}]}。\n- `segments` 必须与输入 segments 一一对应，不能新增、删除、合并或拆分。\n- `key` 必须与输入完全一致，不允许翻译或改写。\n- `text` 是译文内容，不能为空；标题和名称也必须返回译文。\n- `text` 应保留原文换行、标签、URL、版本号、包名、文件名和 ID。\n- 不要输出该 JSON 对象之外的任何内容。";

/// 對齊原版自動分塊：每塊輸入估算預算（token）。
const CHUNK_ITEM_BUDGET_TOKENS: usize = 6000;

/// 別名任務的單筆輸入。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AliasInput {
    pub package_id: String,
    pub name: String,
    pub description: String,
}

/// 別名任務的單筆結果（package_id 已小寫正規化）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AliasOutput {
    pub package_id: String,
    pub alias_name: String,
    pub notes: String,
}

fn message(role: &str, content: String) -> ChatMessage {
    ChatMessage {
        role: role.to_string(),
        content,
        reasoning_content: None,
        tool_calls: Vec::new(),
        tool_call_id: None,
    }
}

/// 粗估 token（約 3 字元 / token），只用於分塊。
fn estimate_tokens(text: &str) -> usize {
    text.chars().count().div_ceil(3).max(1)
}

/// 依 token 預算把項目切成多塊；單筆超過預算時自成一塊。
fn chunk_by_budget<T>(items: &[T], to_text: impl Fn(&T) -> String) -> Vec<&[T]> {
    let mut chunks = Vec::new();
    let (mut start, mut used) = (0usize, 0usize);
    for (i, item) in items.iter().enumerate() {
        let cost = estimate_tokens(&to_text(item));
        if i > start && used + cost > CHUNK_ITEM_BUDGET_TOKENS {
            chunks.push(&items[start..i]);
            start = i;
            used = 0;
        }
        used += cost;
    }
    if start < items.len() {
        chunks.push(&items[start..]);
    }
    chunks
}

async fn run_structured(
    client: &Client,
    cfg: &AiCallConfig,
    system: String,
    user: String,
) -> Result<Value, AiError> {
    let messages = [message("system", system), message("user", user)];
    let (reply, _, _) = complete_chat(client, cfg, &messages, None).await?;
    repair_json_value(&reply).ok_or_else(|| AiError::Gateway("AI 結構化輸出解析失敗".to_string()))
}

/// 對齊原版 `_normalize_mod_alias_generation_output`。
pub fn normalize_alias_output(parsed: &Value, expected: &HashSet<String>) -> Vec<AliasOutput> {
    let Some(list) = parsed.as_array() else {
        return Vec::new();
    };
    let field = |item: &Value, k: &str| {
        item.get(k)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in list.iter().filter(|v| v.is_object()) {
        let package_id = field(item, "package_id").to_lowercase();
        if package_id.is_empty() || !expected.contains(&package_id) {
            continue;
        }
        let (alias_name, notes) = (field(item, "alias_name"), field(item, "notes"));
        if (alias_name.is_empty() && notes.is_empty()) || !seen.insert(package_id.clone()) {
            continue;
        }
        out.push(AliasOutput {
            package_id,
            alias_name,
            notes,
        });
    }
    out
}

/// 為一批模組產生通俗別名與備註；`progress(done, total)` 於每塊完成後回呼。
pub async fn generate_mod_aliases(
    client: &Client,
    cfg: &AiCallConfig,
    target_lang: &str,
    items: &[AliasInput],
    mut progress: impl FnMut(usize, usize),
) -> Result<Vec<AliasOutput>, AiError> {
    let to_json = |i: &AliasInput| json!({"package_id": i.package_id, "name": i.name, "description": i.description});
    let chunks = chunk_by_budget(items, |i| to_json(i).to_string());
    let system = format!(
        "{}\n\n{ALIAS_CONTRACT}",
        ALIAS_SYSTEM.replace("{target_lang}", target_lang)
    );
    let mut out = Vec::new();
    for (idx, chunk) in chunks.iter().enumerate() {
        let payload = Value::Array(chunk.iter().map(to_json).collect());
        let user = ALIAS_USER.replace("{mod_alias_input_json}", &payload.to_string());
        let parsed = run_structured(client, cfg, system.clone(), user).await?;
        let expected = chunk
            .iter()
            .map(|i| i.package_id.trim().to_lowercase())
            .collect();
        out.extend(normalize_alias_output(&parsed, &expected));
        progress(idx + 1, chunks.len());
    }
    Ok(out)
}

/// 對齊原版 `_parse_segments`：回傳（依輸入順序的譯文, 缺少或空白的 key）。
pub fn parse_translated_segments(
    parsed: &Value,
    segments: &[(String, String)],
) -> (Vec<(String, String)>, Vec<String>) {
    let source: HashSet<&str> = segments.iter().map(|(k, _)| k.as_str()).collect();
    let mut texts: HashMap<String, String> = HashMap::new();
    if let Some(list) = parsed.get("segments").and_then(Value::as_array) {
        for item in list {
            let key = item.get("key").and_then(Value::as_str).unwrap_or("").trim();
            if key.is_empty() || !source.contains(key) || texts.contains_key(key) {
                continue;
            }
            let text = item.get("text").and_then(Value::as_str).unwrap_or("");
            texts.insert(key.to_string(), text.to_string());
        }
    }
    let mut done = Vec::new();
    let mut missing = Vec::new();
    for (key, _) in segments {
        match texts.get(key) {
            Some(t) if !t.trim().is_empty() => done.push((key.clone(), t.clone())),
            _ => missing.push(key.clone()),
        }
    }
    (done, missing)
}

/// 翻譯 `(key, text)` 分段；缺 key 時對該塊重試一次（對齊原版）。
pub async fn translate_segments(
    client: &Client,
    cfg: &AiCallConfig,
    target_lang: &str,
    source_format: &str,
    context: &str,
    segments: &[(String, String)],
) -> Result<Vec<(String, String)>, AiError> {
    if segments.is_empty() {
        return Err(AiError::Gateway("沒有可翻譯的文字".to_string()));
    }
    let to_json = |(k, t): &(String, String)| json!({"key": k, "text": t, "role": "body"});
    let system = format!("{TRANSLATION_SYSTEM}\n\n{TRANSLATION_CONTRACT}");
    let mut out = Vec::new();
    for chunk in chunk_by_budget(segments, |s| to_json(s).to_string()) {
        let required = chunk
            .iter()
            .map(|(k, _)| k.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let input = json!({"segments": chunk.iter().map(to_json).collect::<Vec<_>>()});
        let build_user = |ctx: &str| {
            TRANSLATION_USER
                .replace("{target_lang}", target_lang)
                .replace("{source_format}", source_format)
                .replace("{translation_context}", ctx)
                .replace("{glossary_block}", "")
                .replace("{required_segment_keys}", &required)
                .replace("{translation_input_json}", &input.to_string())
        };
        let parsed = run_structured(client, cfg, system.clone(), build_user(context)).await?;
        let (mut done, mut missing) = parse_translated_segments(&parsed, chunk);
        if !missing.is_empty() {
            let note = format!(
                "上次输出缺少这些 key 或译文为空：{}。这次必须返回所有 required keys。",
                missing.join(", ")
            );
            let ctx = format!("{context}\n{note}").trim().to_string();
            let parsed = run_structured(client, cfg, system.clone(), build_user(&ctx)).await?;
            (done, missing) = parse_translated_segments(&parsed, chunk);
        }
        if !missing.is_empty() {
            return Err(AiError::Gateway(format!(
                "翻譯器未回傳完整譯文: {}",
                missing.join(", ")
            )));
        }
        out.extend(done);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alias_output_filters_unknown_empty_and_duplicate() {
        let expected: HashSet<String> = ["a.b".to_string(), "c.d".to_string()].into();
        let parsed = json!([
            {"package_id": "A.B", "alias_name": " 別名 ", "notes": ""},
            {"package_id": "a.b", "alias_name": "重複", "notes": "x"},
            {"package_id": "c.d", "alias_name": "", "notes": ""},
            {"package_id": "x.y", "alias_name": "越界", "notes": ""},
            "垃圾"
        ]);
        let out = normalize_alias_output(&parsed, &expected);
        assert_eq!(
            out,
            vec![AliasOutput {
                package_id: "a.b".into(),
                alias_name: "別名".into(),
                notes: String::new()
            }]
        );
    }

    #[test]
    fn translated_segments_reports_missing_keys() {
        let segs = vec![
            ("title".to_string(), "Hi".to_string()),
            ("body".to_string(), "Text".to_string()),
        ];
        let parsed = json!({"segments": [
            {"key": "body", "text": "內文"},
            {"key": "title", "text": "  "},
            {"key": "extra", "text": "多餘"}
        ]});
        let (done, missing) = parse_translated_segments(&parsed, &segs);
        assert_eq!(done, vec![("body".to_string(), "內文".to_string())]);
        assert_eq!(missing, vec!["title".to_string()]);
    }

    #[test]
    fn chunking_respects_budget() {
        let items: Vec<String> = (0..10).map(|_| "x".repeat(6000)).collect();
        let chunks = chunk_by_budget(&items, |s| s.clone());
        let sizes: Vec<usize> = chunks.iter().map(|c| c.len()).collect();
        assert_eq!(sizes, vec![3, 3, 3, 1]);
    }
}
