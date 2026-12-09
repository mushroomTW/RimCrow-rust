"""產生 package_tokens 的真實與邊界輸入（rust-anything record --inputs）。"""
import json

TOKENS = [
    "Brrainz.Harmony", "brrainz.harmony_steam", " Ludeon.RimWorld_LOCAL ", "_steam", "_local",
    "a_steam_steam", "a_local_steam", "a_steam_local", "x_Steam", "UnlimitedHugs.HugsLib_steam",
    "İstanbul.mod", "K.mod_steam", "ẞ.mod", "ǅ.mod", "ß_STEAM", "Σ.mod",
    "\x1c\x1dabc\x1e\x1f", "　my.mod　", " nb.mod ", "​zw.mod", "\u0085next\u0085",
    "", "   ", 0, 1, 12.5, True, False, None, [], ["a"], {}, {"k": "v"}, -0.0, 1e20,
    "a.mod_steam ", "\tmixed.Case_Local\n", "模組.中文_steam", "ＦＵＬＬ.ｗｉｄｔｈ_steam",
]

lines = []
for fn in ("parse_package_token", "strip_package_token_suffix", "is_steam_package_token", "build_steam_package_token"):
    for t in TOKENS:
        lines.append({"fn": fn, "args": [t]})

VARIANT = {"name": "WS Name", "path": "/ws/1", "package_id": "should.be.overwritten", 5: "num"}
RECORDS = [
    None, [], "str", 0,
    {},
    {"package_id": "Brrainz.Harmony"},
    {"package_id": "Brrainz.Harmony_steam", "name": "Harmony"},
    {"package_id": "a.b", "coexist_workshop_variant": {"name": "WS", "path": "/ws"}},
    {"package_id": "a.b", "coexist_workshop_variant": ["not", "dict"]},
    {"package_id": "a.b", "coexist_workshop_variant": {}},
    {"package_id": "a.b", "name": "Local", "coexist_workshop_variant": {"name": "WS", "package_id": "zz", "is_coexistence": "x"}},
    {"package_id": "", "name": "empty"},
    {"package_id": None},
    {"package_id": 12345},
    {"name": "no pid"},
    {"package_id": "a.b", "source_preference": "old", "active_package_token": "old", "canonical_package_id": "old"},
]
PKG = [None, "", "a.b_steam", "A.B_STEAM", "a.b_local", "a.b", "other.mod_steam", "  ", 0, "_steam"]
for r in RECORDS:
    for p in PKG:
        lines.append({"fn": "select_mod_instance", "args": [r, p]})

with open("inputs.jsonl", "w", encoding="utf-8") as f:
    for line in lines:
        f.write(json.dumps(line, ensure_ascii=False) + "\n")
print(len(lines))
