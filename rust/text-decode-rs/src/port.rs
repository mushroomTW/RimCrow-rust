//! `backend/utils/text_decode.py` 的 Rust 移植（依 CPython 3.11 各編解碼器的嚴格模式）。
//!
//! 只改 `src/port.rs`；改簽名後執行 `rust-anything refresh`，再以 `rust-anything diff` 對照錄製結果。

#![forbid(unsafe_code)]

use encoding_rs::{Encoding, GB18030, UTF_16BE, UTF_16LE};
use serde_json::{Value, json};

fn should_probe_utf16(sample: &[u8]) -> bool {
    sample.starts_with(&[0xFF, 0xFE]) || sample.starts_with(&[0xFE, 0xFF]) || sample.contains(&0)
}

fn candidates(sample: &[u8]) -> Vec<&'static str> {
    let mut out = vec!["utf-8-sig"];
    if should_probe_utf16(sample) {
        out.extend(["utf-16", "utf-16-le", "utf-16-be"]);
    }
    out.extend(["gb18030", "latin-1"]);
    out
}

/// 嚴格解碼（不處理 BOM、遇錯即失敗）。
fn strict(raw: &[u8], encoding: &'static Encoding) -> Option<String> {
    encoding
        .decode_without_bom_handling_and_without_replacement(raw)
        .map(|text| text.into_owned())
}

/// 以 Python 編解碼器名稱嚴格解碼；失敗（`UnicodeDecodeError`）回傳 `None`。
fn decode(raw: &[u8], name: &str) -> Option<String> {
    match name {
        "utf-8-sig" => {
            let body = raw.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(raw);
            std::str::from_utf8(body).ok().map(str::to_string)
        }
        // 無 BOM 時依原生位元組序（x86／ARM 皆為小端）。
        "utf-16" => match raw {
            [0xFE, 0xFF, rest @ ..] => strict(rest, UTF_16BE),
            [0xFF, 0xFE, rest @ ..] => strict(rest, UTF_16LE),
            _ => strict(raw, UTF_16LE),
        },
        // 指定位元組序時 BOM 不會被移除，保留為 U+FEFF。
        "utf-16-le" => strict(raw, UTF_16LE),
        "utf-16-be" => strict(raw, UTF_16BE),
        "gb18030" => gb18030(raw),
        _ => Some(raw.iter().map(|&b| char::from(b)).collect()),
    }
}

/// Python gb18030（GB18030-2000）與 encoding_rs（WHATWG，2005 版）對應不同的序列；
/// 以完整 1／2 位元組表與 BMP 四位元組區比對得出。`None` 表示 Python 解碼失敗。
const GB2000_OVERRIDES: [(&[u8], Option<char>); 22] = [
    (b"\x80", None),
    (b"\xA3\xA0", Some('\u{E5E5}')),
    (b"\xA6\xD9", Some('\u{E78D}')),
    (b"\xA6\xDA", Some('\u{E78E}')),
    (b"\xA6\xDB", Some('\u{E78F}')),
    (b"\xA6\xDC", Some('\u{E790}')),
    (b"\xA6\xDD", Some('\u{E791}')),
    (b"\xA6\xDE", Some('\u{E792}')),
    (b"\xA6\xDF", Some('\u{E793}')),
    (b"\xA6\xEC", Some('\u{E794}')),
    (b"\xA6\xED", Some('\u{E795}')),
    (b"\xA6\xF3", Some('\u{E796}')),
    (b"\xA8\xBC", Some('\u{E7C7}')),
    (b"\xFE\x59", Some('\u{E81E}')),
    (b"\xFE\x61", Some('\u{E826}')),
    (b"\xFE\x66", Some('\u{E82B}')),
    (b"\xFE\x67", Some('\u{E82C}')),
    (b"\xFE\x6D", Some('\u{E832}')),
    (b"\xFE\x7E", Some('\u{E843}')),
    (b"\xFE\x90", Some('\u{E854}')),
    (b"\xFE\xA0", Some('\u{E864}')),
    (b"\x81\x35\xF4\x37", Some('\u{1E3F}')),
];

/// Python `gb18030` 嚴格解碼：GB18030 無狀態，逐一切出 1／2／4 位元組序列各自解碼。
fn gb18030(raw: &[u8]) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let len = match (raw[i], raw.get(i + 1)) {
            (0x81..=0xFE, Some(0x30..=0x39)) => 4,
            (0x81..=0xFE, _) => 2,
            _ => 1,
        };
        let seq = raw.get(i..i + len)?;
        match GB2000_OVERRIDES.iter().find(|(bytes, _)| *bytes == seq) {
            Some((_, mapped)) => out.push((*mapped)?),
            None => out.push_str(&strict(seq, GB18030)?),
        }
        i += len;
    }
    Some(out)
}

/// Port of `iter_text_decoding_candidates` (`backend/utils/text_decode.py:13`).
pub fn iter_text_decoding_candidates(sample: Option<Vec<u8>>) -> Result<Value, String> {
    Ok(json!({"$tuple": candidates(&sample.unwrap_or_default())}))
}

/// Port of `decode_text_bytes` (`backend/utils/text_decode.py:22`)。
///
/// 候選最後的 `latin-1` 可解任何位元組，原版的 `fallback_encoding` 分支不會執行到。
pub fn decode_text_bytes(raw: Vec<u8>, fallback_encoding: String) -> Result<Value, String> {
    let _ = fallback_encoding;
    let (text, name) = candidates(&raw)
        .into_iter()
        .find_map(|name| decode(&raw, name).map(|text| (text, name)))
        .unwrap_or_default();
    Ok(json!({"$tuple": [text, name]}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(raw: &[u8]) -> Value {
        decode_text_bytes(raw.to_vec(), "utf-8".into()).unwrap()
    }

    #[test]
    fn candidates_follow_sample() {
        let plain = json!({"$tuple": ["utf-8-sig", "gb18030", "latin-1"]});
        assert_eq!(iter_text_decoding_candidates(None).unwrap(), plain);
        assert_eq!(
            iter_text_decoding_candidates(Some(b"ab".to_vec())).unwrap(),
            plain
        );
        let probe = iter_text_decoding_candidates(Some(b"a\0".to_vec())).unwrap();
        assert_eq!(probe["$tuple"].as_array().unwrap().len(), 6);
    }

    #[test]
    fn decodes_like_python_codecs() {
        assert_eq!(
            run(b"\xEF\xBB\xBFok"),
            json!({"$tuple": ["ok", "utf-8-sig"]})
        );
        // utf-8-sig 優先：合法 UTF-8 即使含 NUL 也不會改用 UTF-16。
        assert_eq!(run(b"a\0b\0"), json!({"$tuple": ["a\0b\0", "utf-8-sig"]}));
        assert_eq!(run(b"\xFF\xFEa\0"), json!({"$tuple": ["a", "utf-16"]}));
        assert_eq!(run(b"\xFE\xFF\0a"), json!({"$tuple": ["a", "utf-16"]}));
        assert_eq!(
            run(b"\xD6\xD0\xCE\xC4"),
            json!({"$tuple": ["中文", "gb18030"]})
        );
        assert_eq!(run(b"\x80"), json!({"$tuple": ["\u{80}", "latin-1"]}));
        // GB18030-2000：A8BC 為私用區、81 35 F4 37 為 ḿ（與 WHATWG 相反）。
        let swapped = run(b"\xA8\xBC\x81\x35\xF4\x37");
        assert_eq!(swapped, json!({"$tuple": ["\u{E7C7}\u{1E3F}", "gb18030"]}));
        // 非 UTF-8、奇數長度（UTF-16 皆失敗）→ gb18030。
        assert_eq!(run(b"\xD6\xD0\0"), json!({"$tuple": ["中\0", "gb18030"]}));
    }
}
