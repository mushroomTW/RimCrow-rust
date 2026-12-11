"""產生 backend/utils/text_decode.py 的真實與邊界輸入（rust-anything record --inputs）。"""
import json


def b(data: bytes):
    return {"$bytes": list(data)}


XML = '<?xml version="1.0" encoding="utf-8"?>\n<ModMetaData><name>測試模組 Ünïcode</name></ModMetaData>\r\n'
SAMPLES = [
    b"", b"a", b"\x00", b"\x80", b"\xff", b"\xfe", b"\xff\xfe", b"\xfe\xff", b"\xef\xbb", b"\xef\xbb\xbf",
    XML.encode("utf-8"), b"\xef\xbb\xbf" + XML.encode("utf-8"),
    XML.encode("utf-16"), XML.encode("utf-16-le"), XML.encode("utf-16-be"),
    b"\xfe\xff" + XML.encode("utf-16-be"), b"\xff\xfe" + XML.encode("utf-16-le") + b"\x00",
    "繁體中文說明".encode("gbk"), "简体中文说明".encode("gb18030"), "繁體中文".encode("big5"),
    "日本語のテキスト".encode("shift_jis"), "Café naïve – “quotes”".encode("cp1252"),
    "😀 emoji 𠀀".encode("gb18030"), "😀".encode("utf-16-le"), b"\x3d\xd8", b"\x00\xd8\x00\xdc",
    b"\xed\xa0\x80", b"\xc0\xaf", b"\xf4\x90\x80\x80", b"a\x00b", b"a\x00b\x00", b"\x81\x30\x81\x30",
    b"\x84\x31\xa4\x39", b"\x84\x31\xa5\x30", b"\x90\x30\x81\x30", b"\xe3\x32\x9a\x35", b"\xe3\x32\x9a\x36",
    b"\xfe\x39\xfe\x39", b"\xa8\xbc", b"\xa6\xd9", b"\xa6\xec", b"\xa8\xbf", b"\xfe\x51", b"\xfe\x52",
    b"\xfe\x53", b"\xfe\x6c", b"\xfe\x76", b"\xfe\x91", b"\xa2\xe3", b"\xa1\xa4", b"\xa1\xaa", b"\x81",
    b"\x81\x7f", b"\x81\x40", b"\xd6\xd0\x80", b"\x80\xd6\xd0", b"\xd6\x80", bytes(range(256)),
    bytes(range(128, 256)), b"\x00" * 7, "Ελληνικά".encode("utf-16-be"),
    # GB18030-2000 與 2005 版對應不同的四位元組序列，以及其前後鄰居。
    b"\x81\x35\xf4\x36", b"\x81\x35\xf4\x37", b"\x81\x35\xf4\x38", b"\xd6\xd0\x81\x35\xf4\x37\xa8\xbc",
]
# 完整雙位元組表：每個前導位元組一筆，內含所有合法後續位元組。
for lead in range(0x81, 0xFF):
    SAMPLES.append(bytes(x for t in list(range(0x40, 0x7F)) + list(range(0x80, 0xFF)) for x in (lead, t)))
# 四位元組區段取樣。
for b1 in [0x81, 0x82, 0x83, 0x84, 0x85, 0x8F, 0x90, 0x95, 0xE3, 0xE4, 0xFE]:
    for b2 in [0x30, 0x31, 0x35, 0x39]:
        SAMPLES.append(bytes(x for b3 in range(0x81, 0xFF, 7) for b4 in range(0x30, 0x3A) for x in (b1, b2, b3, b4)))

lines = [{"fn": "iter_text_decoding_candidates", "args": []}, {"fn": "iter_text_decoding_candidates", "args": [None]}]
for s in SAMPLES:
    lines.append({"fn": "iter_text_decoding_candidates", "args": [b(s)]})
    lines.append({"fn": "decode_text_bytes", "args": [b(s)]})
for s in SAMPLES[:10]:
    lines.append({"fn": "decode_text_bytes", "args": [b(s), "latin-1"]})
with open("inputs.jsonl", "w", encoding="utf-8") as f:
    for line in lines:
        f.write(json.dumps(line, ensure_ascii=False) + "\n")
print(len(lines))
