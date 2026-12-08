"""產生 share_code 單元的錄製輸入（inputs.jsonl）。

以原版 Python 產生有效分享碼與刻意損壞的分享碼，涵蓋正常、舊版前綴、
share:// 形式、校驗失敗、載荷無效、版本不符與 Unicode 等路徑。
用法：在 repo 根目錄執行 `.venv/Scripts/python rust/share-code-rs/gen_inputs.py`。
"""

import base64
import json
import sys
import zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))

from backend.load_order.share_code import build_share_code  # noqa: E402


def raw_code(payload, prefix="RC-", level=9, bad_checksum=False, raw_bytes=None):
    """直接組出分享碼，用來覆蓋 build_share_code 產不出的載荷。"""
    data = raw_bytes if raw_bytes is not None else zlib.compress(
        json.dumps(payload, ensure_ascii=False, separators=(",", ":")).encode("utf-8"), level
    )
    checksum = f"{zlib.crc32(data) & 0xFFFFFFFF:08X}"
    if bad_checksum:
        checksum = "00000000" if checksum != "00000000" else "11111111"
    return f"{prefix}{checksum}-{base64.urlsafe_b64encode(data).decode('ascii').rstrip('=')}"


builds = [
    [["brrainz.harmony", "ludeon.rimworld", "ludeon.rimworld.royalty"]],
    [["Brrainz.Harmony_steam", "UnlimitedHugs.HugsLib"], ["Harmony", "HugsLib"], ["2009463077", "818773962"], "我的清單", "1.5"],
    [["a.b", "c.d", "e.f"], ["名稱一", "", "Émoji 🎮"], ["123", "0", ""], "  空白名  ", " 1.6.4633 "],
    [["x.y_local", "  ", "z.w"], None, ["00", "42"], "", ""],
    [["only.one"], ["只有名稱"], None, "List", ""],
    [[], None, None, "", ""],
    [["   ", ""], None, None, "x", "y"],
    [[f"author{i}.mod{i}" for i in range(200)], [f"Mod {i}" for i in range(200)], [str(1000000000 + i) for i in range(200)], "大量模組", "1.5"],
    [["dup.mod", "DUP.MOD", "dup.mod_steam"], ["a", "b", "c"], ["1", "2", "3"], "dups", ""],
    [["türkçe.İ", "kelvin.K", "zero‍width"], ["İstanbul", "K", "a‍b"], None, "Unicode", ""],
]

codes = [build_share_code(*b) for b in builds[:5]] + [build_share_code(*builds[7]), build_share_code(*builds[8]), build_share_code(*builds[9])]
c0 = codes[0]
prefix, rest = c0[:3], c0[3:]
checksum, payload = rest.split("-", 1)

parses = list(codes)
parses += [
    "  " + c0[:10] + "\n" + c0[10:] + "\t ",               # 夾雜空白換行
    "share://RC/" + rest,                                 # share:// 形式
    "SHARE://RC/" + rest,
    "RC-" + checksum.lower() + "-" + payload,             # 小寫校驗碼
    raw_code([1, "Legacy", "1.4", ["a.b", ["c.d", "9"]]], prefix="RMM1-"),
    raw_code([1, "Legacy", "", ["a.b"]], prefix="RMM1-", level=6),
    raw_code([1, "", "", ["a.b"]], bad_checksum=True),    # 校驗失敗
    "RC-" + checksum,                                     # 缺少載荷
    "RC--" + payload,                                     # 缺少校驗碼
    "RC-",
    "",
    "XYZ-1234-abcd",                                      # 前綴無效
    "rc-" + rest,                                         # 前綴大小寫
    raw_code([2, "v2", "", ["a.b"]]),                     # 版本不符
    raw_code([1, "short", ""]),                           # 長度不足
    raw_code({"v": 1}),                                   # 非陣列
    raw_code([1, "notlist", "", "a.b"]),                  # 模組列表非陣列
    raw_code([1, "empty", "", []]),                       # 無模組
    raw_code([1, "blank", "", ["", "  ", ["_steam"]]]),   # 正規化後皆空
    raw_code([1, "bad item", "", ["a.b", 5]]),            # 條目格式無效
    raw_code([1, "bad item2", "", [[]]]),
    raw_code([1, None, "", ["a.b"]]),                     # 名稱 None
    raw_code([1, 0, "", ["a.b"]]),
    raw_code([1, "  ", "", ["a.b"]]),
    raw_code([1.0, "float ver", "", ["a.b"]]),            # 1.0 == 1
    raw_code([True, "bool ver", "", ["a.b"]]),            # True == 1
    raw_code([1, "num items", "", [["a.b", 123, 456], ["c.d", None, None], ["e.f", "0", "  n  "], ["G.H_STEAM"]]]),
    raw_code([1, "extra", "", ["a.b"], "extra"]),
    raw_code([1, "dup", "", ["a.b", "A.B", ["a.b", "1", "x"], "c.d"]]),
    raw_code([1, "名稱", "", ["模組.一"]]),
    raw_code(None, raw_bytes=b"not zlib data"),           # 解壓失敗
    raw_code(None, raw_bytes=zlib.compress(b"\xff\xfe")),  # 非 UTF-8
    raw_code(None, raw_bytes=zlib.compress(b"{bad json")),  # JSON 錯誤
    "RC-" + checksum + "-" + payload[:-3],                 # 截斷
    "RC-" + checksum + "-" + payload + "!!",               # base64 非法字元
    "RC-" + checksum + "-" + payload + "=",
    "RC-" + checksum + "-a",                               # 長度 1 base64
    "RC-ABC-DEF-GHI",
]

describes = parses + ["share://", "share://RC/", "share://XYZ/abc", "RMM1-", "RMM1-abc", "RMM1-abc-", "RC-abc-def"]

out = Path(__file__).with_name("inputs.jsonl")
with out.open("w", encoding="utf-8") as f:
    for b in builds:
        f.write(json.dumps({"fn": "build_share_code", "args": list(b)}, ensure_ascii=False) + "\n")
    for p in parses:
        f.write(json.dumps({"fn": "parse_share_code", "args": [p]}, ensure_ascii=False) + "\n")
    for d in describes:
        f.write(json.dumps({"fn": "describe_share_code", "args": [d]}, ensure_ascii=False) + "\n")
print(f"wrote {out} ({len(builds) + len(parses) + len(describes)} lines)")
