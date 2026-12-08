//! 多編碼文字解碼工具（對齊 `backend/utils/text_decode.py`）。

use encoding_rs::{Encoding, GB18030, UTF_8, UTF_16BE, UTF_16LE};

fn should_probe_utf16(sample: &[u8]) -> bool {
    if sample.is_empty() {
        return false;
    }
    sample.starts_with(&[0xFF, 0xFE]) || sample.starts_with(&[0xFE, 0xFF]) || sample.contains(&0x00)
}

/// 依位元組特徵推導編碼探測順序。
pub fn iter_text_decoding_candidates(sample: &[u8]) -> Vec<&'static str> {
    let mut candidates = vec!["utf-8-sig"];
    if should_probe_utf16(sample) {
        candidates.extend(["utf-16", "utf-16-le", "utf-16-be"]);
    }
    candidates.extend(["gb18030", "latin-1"]);
    candidates
}

fn try_decode_strict(raw: &[u8], name: &str) -> Option<String> {
    match name {
        "utf-8-sig" => {
            let stripped = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(raw);
            std::str::from_utf8(stripped).ok().map(ToString::to_string)
        }
        "utf-16" => {
            if let Some(rest) = raw.strip_prefix(&[0xFF, 0xFE]) {
                decode_encoding_strict(rest, UTF_16LE)
            } else if let Some(rest) = raw.strip_prefix(&[0xFE, 0xFF]) {
                decode_encoding_strict(rest, UTF_16BE)
            } else {
                None
            }
        }
        "utf-16-le" => {
            let rest = raw.strip_prefix(&[0xFF, 0xFE]).unwrap_or(raw);
            decode_encoding_strict(rest, UTF_16LE)
        }
        "utf-16-be" => {
            let rest = raw.strip_prefix(&[0xFE, 0xFF]).unwrap_or(raw);
            decode_encoding_strict(rest, UTF_16BE)
        }
        "gb18030" => decode_encoding_strict(raw, GB18030),
        "latin-1" => Some(raw.iter().map(|&b| b as char).collect()),
        _ => None,
    }
}

fn decode_encoding_strict(raw: &[u8], enc: &'static Encoding) -> Option<String> {
    let (decoded, _, had_errors) = enc.decode(raw);
    if had_errors {
        None
    } else {
        Some(decoded.into_owned())
    }
}

/// 依序嘗試解碼位元組，回傳 `(文字內容, 命中的編碼名稱)`。
pub fn decode_text_bytes(raw: &[u8]) -> (String, &'static str) {
    for enc in iter_text_decoding_candidates(raw) {
        if let Some(text) = try_decode_strict(raw, enc) {
            return (text, enc);
        }
    }
    let (lossy, _, _) = UTF_8.decode(raw);
    (lossy.into_owned(), "utf-8")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_utf8_bom_and_gb18030() {
        let bom_utf8 = b"\xEF\xBB\xBF\xE4\xB8\xAD\xE6\x96\x87";
        let (text, enc) = decode_text_bytes(bom_utf8);
        assert_eq!(text, "中文");
        assert_eq!(enc, "utf-8-sig");

        let (gb_bytes, _, _) = GB18030.encode("繁體測試");
        let (gb_text, gb_enc) = decode_text_bytes(&gb_bytes);
        assert_eq!(gb_text, "繁體測試");
        assert_eq!(gb_enc, "gb18030");
    }
}
