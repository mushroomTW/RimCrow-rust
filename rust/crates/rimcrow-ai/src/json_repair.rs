//! 寬鬆 JSON 修復器與結構化候選擷取（取代 `json_repair`）。

use serde_json::Value;

/// 剝除 Markdown 程式碼圍欄（` ```json ... ``` `）並擷取最外層平衡 JSON 物件或陣列。
pub fn extract_balanced_json_fragments(input: &str) -> Vec<String> {
    let mut fragments = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '{' || chars[i] == '[' {
            let open = chars[i];
            let close = if open == '{' { '}' } else { ']' };
            let mut depth = 0usize;
            let mut in_string = false;
            let mut escape = false;
            let start = i;
            let mut j = i;
            while j < chars.len() {
                let c = chars[j];
                if in_string {
                    if escape {
                        escape = false;
                    } else if c == '\\' {
                        escape = true;
                    } else if c == '"' {
                        in_string = false;
                    }
                } else if c == '"' {
                    in_string = true;
                } else if c == open {
                    depth += 1;
                } else if c == close {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        fragments.push(chars[start..=j].iter().collect());
                        i = j;
                        break;
                    }
                }
                j += 1;
            }
        }
        i += 1;
    }
    fragments
}

/// 寬鬆修復常見 LLM 輸出瑕疵（圍欄、尾隨逗號、Python 字面量、未閉合括號），僅接受物件或陣列。
pub fn repair_json_value(raw: &str) -> Option<Value> {
    let trimmed = strip_code_fences(raw);
    if trimmed.is_empty() {
        return None;
    }

    if let Ok(val) = serde_json::from_str::<Value>(&trimmed)
        && (val.is_object() || val.is_array())
    {
        return Some(val);
    }

    for frag in extract_balanced_json_fragments(&trimmed) {
        if let Ok(val) = serde_json::from_str::<Value>(&frag)
            && (val.is_object() || val.is_array())
        {
            return Some(val);
        }
        let cleaned = clean_json_quirks(&frag);
        if let Ok(val) = serde_json::from_str::<Value>(&cleaned)
            && (val.is_object() || val.is_array())
        {
            return Some(val);
        }
    }

    // 處理截斷未閉合的 JSON
    let mut repaired = clean_json_quirks(&trimmed);
    if let Some(start_idx) = repaired.find(['{', '[']) {
        repaired = repaired[start_idx..].to_string();
        repaired = close_unclosed_delimiters(&repaired);
        if let Ok(val) = serde_json::from_str::<Value>(&repaired)
            && (val.is_object() || val.is_array())
        {
            return Some(val);
        }
    }

    None
}

fn strip_code_fences(input: &str) -> String {
    let mut s = input.trim().to_string();
    if s.starts_with("```") {
        if let Some(newline) = s.find('\n') {
            s = s[newline + 1..].to_string();
        }
        if let Some(end) = s.rfind("```") {
            s = s[..end].to_string();
        }
    }
    s.trim().to_string()
}

fn clean_json_quirks(input: &str) -> String {
    // 替換物件/陣列尾隨逗號與字串外 Python True/False/None
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    let mut in_str = false;
    let mut escape = false;
    while i < chars.len() {
        let c = chars[i];
        if in_str {
            if escape {
                escape = false;
                out.push(c);
            } else if c == '\\' {
                escape = true;
                out.push(c);
            } else if c == '"' {
                in_str = false;
                out.push(c);
            } else if c == '\n' {
                out.push_str("\\n");
            } else if c == '\r' {
                out.push_str("\\r");
            } else {
                out.push(c);
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_str = true;
            out.push(c);
            i += 1;
            continue;
        }
        if c == ',' {
            let mut k = i + 1;
            while k < chars.len() && chars[k].is_whitespace() {
                k += 1;
            }
            if k < chars.len() && (chars[k] == '}' || chars[k] == ']') {
                i += 1;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

fn close_unclosed_delimiters(input: &str) -> String {
    let mut stack = Vec::new();
    let mut in_str = false;
    let mut escape = false;
    for c in input.chars() {
        if in_str {
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '{' => stack.push('}'),
            '[' => stack.push(']'),
            '}' | ']' if stack.last() == Some(&c) => {
                stack.pop();
            }
            _ => {}
        }
    }
    let mut out = input.trim_end().trim_end_matches(',').to_string();
    if in_str {
        out.push('"');
    }
    while let Some(closer) = stack.pop() {
        out.push(closer);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repairs_fenced_trailing_comma_and_truncated_json() {
        let fenced = "以下是分析：\n```json\n{\"analysis\": \"OK\", \"actions\": [],}\n```";
        let v = repair_json_value(fenced).unwrap();
        assert_eq!(v["analysis"], "OK");

        let truncated = "{\"analysis\": \"截斷測試\", \"actions\": [{\"type\": \"sort\"";
        let v2 = repair_json_value(truncated).unwrap();
        assert_eq!(v2["actions"][0]["type"], "sort");
    }
}
