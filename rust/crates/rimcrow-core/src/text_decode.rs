//! 多編碼文字解碼工具（對齊 `backend/utils/text_decode.py`，依 CPython 3.11 各編解碼器的嚴格模式）。
//!
//! 行為已由 `rust/text-decode-rs` 以原版錄製案例逐一比對（gate 通過）。

use encoding_rs::{Encoding, GB18030, UTF_16BE, UTF_16LE};

fn should_probe_utf16(sample: &[u8]) -> bool {
    sample.starts_with(&[0xFF, 0xFE]) || sample.starts_with(&[0xFE, 0xFF]) || sample.contains(&0)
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

/// 嚴格解碼（不處理 BOM、遇錯即失敗）。
fn strict(raw: &[u8], encoding: &'static Encoding) -> Option<String> {
    encoding
        .decode_without_bom_handling_and_without_replacement(raw)
        .map(|text| text.into_owned())
}

/// 以 Python 編解碼器名稱嚴格解碼；失敗（`UnicodeDecodeError`）回傳 `None`。
fn try_decode_strict(raw: &[u8], name: &str) -> Option<String> {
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

/// 依序嘗試解碼位元組，回傳 `(文字內容, 命中的編碼名稱)`。
///
/// 候選最後的 `latin-1` 可解任何位元組，因此一定會命中其中之一（原版的備援分支不會執行到）。
pub fn decode_text_bytes(raw: &[u8]) -> (String, &'static str) {
    iter_text_decoding_candidates(raw)
        .into_iter()
        .find_map(|name| try_decode_strict(raw, name).map(|text| (text, name)))
        .unwrap_or_default()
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

    #[test]
    fn follows_python_codecs() {
        // 無 BOM 的 UTF-16 依小端解碼。
        assert_eq!(
            decode_text_bytes(b"a\0\xD8\0"),
            ("a\u{D8}".into(), "utf-16")
        );
        assert_eq!(decode_text_bytes(b"\xFF\xFEa\0"), ("a".into(), "utf-16"));
        assert_eq!(decode_text_bytes(b"\xFE\xFF\0a"), ("a".into(), "utf-16"));
        // GB18030-2000：A8BC 為私用區、81 35 F4 37 為 ḿ；單獨 0x80 解碼失敗。
        assert_eq!(
            decode_text_bytes(b"\xA8\xBC\x81\x35\xF4\x37").0,
            "\u{E7C7}\u{1E3F}"
        );
        assert_eq!(decode_text_bytes(b"\x80"), ("\u{80}".into(), "latin-1"));
    }
}
