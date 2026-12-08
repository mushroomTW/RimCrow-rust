//! RimCrow 分享碼編解碼（相容 `RC-`、`RMM1-` 與 `share://`）。

use crate::EngineError;
use crate::load_order::parsers::{LoadOrderFormat, ParsedLoadOrderData};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use rimcrow_core::package_tokens::normalize_package_id;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::{Read, Write};

pub const SHARE_CODE_PREFIX: &str = "RC-";
pub const LEGACY_SHARE_CODE_PREFIX: &str = "RMM1-";

fn normalize_workshop_id(raw: &str) -> String {
    let t = raw.trim();
    if t.chars().all(|c| c.is_ascii_digit()) && !t.is_empty() && t != "0" {
        t.to_string()
    } else {
        String::new()
    }
}

fn encode_mod_entry(package_id: &str, workshop_id: &str, name: &str) -> Option<Value> {
    let pid = normalize_package_id(package_id);
    if pid.is_empty() {
        return None;
    }
    let wid = normalize_workshop_id(workshop_id);
    let clean_name = name.trim();
    if wid.is_empty() && clean_name.is_empty() {
        Some(Value::String(pid))
    } else if clean_name.is_empty() {
        Some(json!([pid, wid]))
    } else {
        Some(json!([pid, wid, clean_name]))
    }
}

fn decode_mod_entry(item: &Value) -> Result<(String, String, String), EngineError> {
    match item {
        Value::String(s) => Ok((normalize_package_id(s), String::new(), String::new())),
        Value::Array(arr) if !arr.is_empty() => {
            let pid = arr[0]
                .as_str()
                .map(normalize_package_id)
                .unwrap_or_default();
            let wid = arr
                .get(1)
                .and_then(Value::as_str)
                .map(normalize_workshop_id)
                .unwrap_or_default();
            let name = arr
                .get(2)
                .and_then(Value::as_str)
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            Ok((pid, wid, name))
        }
        _ => Err(EngineError::InvalidFormat(
            "分享碼中的模組條目格式無效".to_string(),
        )),
    }
}

fn checksum_hex(raw: &[u8]) -> String {
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(raw);
    format!("{:08X}", hasher.finalize())
}

/// 產生 RimCrow `RC-` 分享碼。
pub fn build_share_code(
    package_ids: &[String],
    mod_names: &[String],
    workshop_ids: &[String],
    list_name: &str,
    game_version: &str,
) -> Result<String, EngineError> {
    let mut entries = Vec::new();
    for (idx, pid) in package_ids.iter().enumerate() {
        let name = mod_names.get(idx).map(String::as_str).unwrap_or("");
        let wid = workshop_ids.get(idx).map(String::as_str).unwrap_or("");
        if let Some(val) = encode_mod_entry(pid, wid, name) {
            entries.push(val);
        }
    }
    if entries.is_empty() {
        return Err(EngineError::InvalidFormat(
            "目前沒有可產生分享碼的模組條目".to_string(),
        ));
    }

    let payload = json!([1, list_name.trim(), game_version.trim(), entries]);
    let json_bytes = serde_json::to_vec(&payload)?;
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(&json_bytes)?;
    let compressed = encoder.finish()?;
    let checksum = checksum_hex(&compressed);
    let b64 = URL_SAFE_NO_PAD.encode(&compressed);
    Ok(format!("{SHARE_CODE_PREFIX}{checksum}-{b64}"))
}

fn split_share_code(share_code: &str) -> Result<(&'static str, String, String), EngineError> {
    let mut normalized: String = share_code.split_whitespace().collect();
    if normalized.to_ascii_lowercase().starts_with("share://") {
        normalized = normalized[8..].replacen('/', "-", 1);
    }
    if let Some(rest) = normalized.strip_prefix(SHARE_CODE_PREFIX) {
        let (crc, payload) = rest.split_once('-').unwrap_or((rest, ""));
        return Ok((SHARE_CODE_PREFIX, crc.to_string(), payload.to_string()));
    }
    if let Some(rest) = normalized.strip_prefix(LEGACY_SHARE_CODE_PREFIX) {
        let (crc, payload) = rest.split_once('-').unwrap_or((rest, ""));
        return Ok((
            LEGACY_SHARE_CODE_PREFIX,
            crc.to_string(),
            payload.to_string(),
        ));
    }
    Err(EngineError::InvalidFormat(
        "分享碼前綴無效，支援 RC- 或 RMM1-".to_string(),
    ))
}

/// 解析 RimCrow 分享碼（含 CRC32 校驗與 Zlib 解壓）。
pub fn parse_share_code(share_code: &str) -> Result<ParsedLoadOrderData, EngineError> {
    let (_, checksum, payload_b64) = split_share_code(share_code)?;
    if checksum.is_empty() || payload_b64.is_empty() {
        return Err(EngineError::InvalidFormat("分享碼結構無效".to_string()));
    }
    let compressed = URL_SAFE_NO_PAD
        .decode(payload_b64.trim_end_matches('='))
        .map_err(|e| EngineError::InvalidFormat(format!("Base64 解碼失敗: {e}")))?;

    if checksum_hex(&compressed) != checksum.to_ascii_uppercase() {
        return Err(EngineError::InvalidFormat(
            "分享碼校驗失敗，可能已損毀或不完整".to_string(),
        ));
    }

    let mut decoder = ZlibDecoder::new(&compressed[..]);
    let mut decompressed = String::new();
    decoder
        .read_to_string(&mut decompressed)
        .map_err(|e| EngineError::InvalidFormat(format!("Zlib 解壓失敗: {e}")))?;

    let payload: Value = serde_json::from_str(&decompressed)?;
    let arr = payload
        .as_array()
        .filter(|a| a.len() >= 4)
        .ok_or_else(|| EngineError::InvalidFormat("分享碼載荷格式無效".to_string()))?;

    if arr[0].as_i64() != Some(1) {
        return Err(EngineError::InvalidFormat(format!(
            "不支援的分享碼版本: {}",
            arr[0]
        )));
    }

    let list_name = arr[1]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Shared Load Order")
        .to_string();

    let mod_items = arr[3]
        .as_array()
        .ok_or_else(|| EngineError::InvalidFormat("分享碼模組清單無效".to_string()))?;

    let mut package_ids = Vec::new();
    let mut package_tokens = Vec::new();
    let mut mod_names = Vec::new();
    let mut workshop_ids = Vec::new();
    let mut seen = HashSet::new();

    for item in mod_items {
        let (pid, wid, name) = decode_mod_entry(item)?;
        if pid.is_empty() || !seen.insert(pid.clone()) {
            continue;
        }
        package_tokens.push(pid.clone());
        package_ids.push(pid);
        mod_names.push(name);
        workshop_ids.push(wid);
    }

    if package_ids.is_empty() {
        return Err(EngineError::InvalidFormat(
            "分享碼中沒有可用的模組條目".to_string(),
        ));
    }

    Ok(ParsedLoadOrderData {
        format: LoadOrderFormat::ShareCode,
        list_name,
        game_version: arr[2].as_str().unwrap_or("").trim().to_string(),
        package_ids,
        package_tokens,
        mod_names,
        workshop_ids,
        source_urls: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_code_roundtrip_and_checksum() {
        let code = build_share_code(
            &["brrainz.harmony".into(), "ludeon.rimworld".into()],
            &["Harmony".into(), "Core".into()],
            &["2009463077".into(), "".into()],
            "測試清單",
            "1.5",
        )
        .unwrap();
        assert!(code.starts_with("RC-"));

        let parsed = parse_share_code(&code).unwrap();
        assert_eq!(parsed.list_name, "測試清單");
        assert_eq!(
            parsed.package_ids,
            vec!["brrainz.harmony", "ludeon.rimworld"]
        );
        assert_eq!(parsed.workshop_ids, vec!["2009463077", ""]);

        // 破壞校驗碼應失敗
        let mut tampered = code.clone();
        tampered.replace_range(3..5, "00");
        if tampered != code {
            assert!(parse_share_code(&tampered).is_err());
        }
    }

    /// 期望值取自原版 Python（CPython zlib 1.3.1）的錄製結果 `rust/share-code-rs/cases.jsonl`，
    /// 確保 Rust 產生的分享碼與原版逐位元組相同、兩邊可互相貼上。
    #[test]
    fn share_code_matches_python_original() {
        let code = build_share_code(
            &[
                "brrainz.harmony".into(),
                "ludeon.rimworld".into(),
                "ludeon.rimworld.royalty".into(),
            ],
            &[],
            &[],
            "",
            "",
        )
        .unwrap();
        assert_eq!(
            code,
            "RC-340079A0-eNqLNtRRUgKhaKWkoqLEzLwqvYzEotz8vEqgaE5pSmp-nl5RZm55flFOCqaIXlF-ZWJOSaVSbCwAcGkZgg"
        );

        let code = build_share_code(
            &[
                "Brrainz.Harmony_steam".into(),
                "UnlimitedHugs.HugsLib".into(),
            ],
            &["Harmony".into(), "HugsLib".into()],
            &["2009463077".into(), "818773962".into()],
            "我的清單",
            "1.5",
        )
        .unwrap();
        assert_eq!(
            code,
            "RC-78A4C4D5-eNqLNtRRetYx8fmslmc7Wp9OW6eko2SoZ6qkEx2tlFRUlJiZV6WXkViUm59XCZQxMjCwNDEzNjA3B3I8oMKxOtFKpXk5mbmZJakpGaXpxXogIiczCajGwtDC3NzY0swIpB4o6gMUjY2NBQDXDyet"
        );
    }
}
