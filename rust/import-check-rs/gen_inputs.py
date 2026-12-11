"""產生 backend/load_order/import_check.py 的真實與邊界輸入（rust-anything record --inputs）。"""
import itertools
import json

WID_A = "1111111111"
WID_B = "2222222222"
WID_NEW = "3333333333"
WID_X = "4444444444"


def parsed(package_ids=(), names=(), wids=(), urls=(), **extra):
    keep = lambda v: list(v) if isinstance(v, tuple) else v
    attrs = {
        "format": "rimsort",
        "list_name": "清單",
        "package_ids": keep(package_ids),
        "mod_names": keep(names),
        "workshop_ids": keep(wids),
        "source_urls": keep(urls),
    }
    attrs.update(extra)
    return {"$object": "ParsedLoadOrderData", "attrs": attrs}


MOD_A = {"package_id": "Author.A", "workshop_id": WID_A, "name": "Mod A", "path": "C:/mods/a", "store": "steam"}
MOD_A_LOCAL = {"package_id": "author.a_local", "workshop_id": "", "alias_name": " 本地 A ", "path": None}
MOD_B = {"package_id": "author.b_steam", "workshop_id": WID_B, "display_name": "Mod B", "store": ""}
MOD_NEW = {"package_id": "author.new", "workshop_id": WID_NEW, "name": "New"}
MOD_WID_ONLY = {"workshop_id": WID_X, "name": "only wid"}
MOD_NONAME = {"package_id": "", "workshop_id": 0}
MOD_INT_WID = {"package_id": "author.int", "workshop_id": 5555555555, "name": 12}

INSTALLED = [
    [], [MOD_A], [MOD_A_LOCAL], [MOD_A, MOD_B, MOD_NEW, MOD_WID_ONLY], [MOD_A_LOCAL, MOD_B, MOD_NONAME, MOD_INT_WID],
    [MOD_NEW], [MOD_B, MOD_WID_ONLY, MOD_A],
]

PARSED = [
    parsed(["Author.A"], ["Mod A"], [WID_A]),
    parsed(["author.a"], [], [WID_B]),
    parsed(["author.a"], ["  "], ["0"]),
    parsed(["author.a"], ["A"], [""], ["https://steamcommunity.com/sharedfiles/filedetails/?id=" + WID_A]),
    parsed(["author.a"], ["A"], [], ["https://example.com/?ID=" + WID_B + "&x=1"]),
    parsed(["author.a"], ["A"], [], ["https://example.com/a?\u0130d=" + WID_NEW]),
    parsed(["author.a"], ["A"], [], ["https://example.com/a?id=123"]),
    parsed(["author.a"], ["A"], [], ["https://github.com/a/b"]),
    parsed(["author.a"], ["A"], [], [WID_X]),
    parsed(["author.a"], ["A"], [], ["?id=" + "1" * 25]),
    parsed(["author.missing"], ["Missing"], [WID_X]),
    parsed(["author.missing", "author.b"], ["M"], ["", WID_B]),
    parsed(["Ludeon.RimWorld.Royalty"], [], ["9999999999"]),
    parsed(["ludeon.rimworld"], [], []),
    parsed(["", None, "author.new"], ["x", "y", "z"], ["a", "b", WID_NEW]),
    parsed(["author.a", "author.b"], ["A", "B"], [WID_A, WID_B, WID_NEW, WID_X, "", "0", "12", "abc"]),
    parsed([], [], [WID_A, WID_NEW, WID_X, "9999999999", " 8888888888 "]),
    parsed(["author.a"], "AB", "12", [1]),
    parsed(["author.a"], [5], [1111111111], [None]),
    parsed(["author.zero"], [], ["00"]),
    parsed(["author.sup"], [], ["\u00b9\u00b2\u00b3"]),
    parsed([], [], ["\u2460\u2461"]),
    parsed(["author.a"], {"0": "x"}, []),
    parsed(None),
    parsed(["author.a"], 5, []),
    parsed(["author.a"], [], {"k": 1}),
    {"package_ids": ["author.a"]},
    parsed(["author.a", "author.b", "author.c"], ["A"], [WID_A]),
]

DETAILS_BY_PACKAGE = [
    None, {},
    {"author.a": {"workshop_id": WID_X, "name": "External A", "game_versions": ["1.5"]}},
    {"author.a": {"direct": {"selected": {"workshop_id": WID_A}}, "replacement": {"selected": {"workshop_id": WID_NEW, "name": "New A", "package_id": "author.new"}}}},
    {"author.a": {"replacement": {"selected": {"workshop_id": WID_B}}}, "author.missing": {"display": {}}},
    {"author.missing": {"name": "only name"}, "author.b": {"package_id": "author.b", "workshop_id": "0"}},
    {"author.a": [1], "author.b": "direct"},
    {"author.a": 5},
    {"author.a": True},
    {"author.a": {"direct": [1]}},
    {"author.a": {"direct": {"selected": "x"}}},
    [1],
]

INSTALL_SOURCES = [
    None,
    {"author.a": {"original_sources": [{"workshop_id": WID_X}]}, "author.missing": {"originalSources": ["x", {"url": "https://example.com/m.zip", "sourceOrigin": "cache"}]}},
    {"author.missing": {"original_sources": [{"kind": "git", "url": "https://github.com/a/m", "branch": "dev", "info": {"stars": 1}}], "replacement_sources": [{"new_workshop_id": WID_NEW, "isReplacement": 0}]}},
    {"author.missing": {"original_sources": [{"source_kind": "GIT"}, {"kind": "git", "url": "u", "installType": " ", "title": " T "}]}},
    {"author.missing": {"replacementSources": [{"url": "https://steamcommunity.com/?id=" + WID_B, "game_versions": "1.5"}]}},
    {"author.missing": {"original_sources": "abc"}},
    {"author.missing": {"original_sources": 7}},
    {"author.missing": "bundle"},
]

DETAILS_BY_WORKSHOP = [
    None,
    {WID_X: {"package_id": "Author.X_steam", "name": "X"}, "9999999999": {"name": " 名稱 "}},
    {WID_NEW: {"package_id": ""}, WID_X: {"name": ""}},
    {WID_X: 3},
]

REPLACEMENTS = [
    None,
    {WID_A: {"new_workshop_id": WID_NEW, "new_name": "New A", "new_package_id": "author.new", "new_versions": ["1.5", "1.6"]}},
    {WID_B: {"new_workshop_id": WID_NEW, "new_versions": []}, WID_X: {"new_workshop_id": WID_A, "new_name": "A2", "new_versions": ["1.4"]}},
    {WID_X: {"new_workshop_id": "9999999999", "new_versions": "1.5"}, "9999999999": {"new_workshop_id": "", "new_versions": None}},
    {WID_A: {"new_workshop_id": WID_X, "new_versions": ["v1.5.4069"]}, WID_B: {"new_versions": ["1.6"]}},
    {WID_A: "rule", WID_X: {"new_workshop_id": WID_NEW, "new_versions": 5}},
]

GAME_VERSIONS = ["1.5", "1.5.4069 rev1", "", "1.6", "v1.4"]

lines = []
for p, mods in itertools.product(PARSED, INSTALLED):
    lines.append({"fn": "build_import_check_report", "args": [p, mods]})
for p, details in itertools.product(PARSED[:16], DETAILS_BY_PACKAGE):
    lines.append({"fn": "build_import_check_report", "args": [p, INSTALLED[3], details]})
for p, sources, mods in itertools.product(PARSED[:16], INSTALL_SOURCES, [INSTALLED[0], INSTALLED[4]]):
    lines.append({"fn": "build_import_check_report", "args": [p, mods, None, sources]})
for p, rules, version, mods in itertools.product(PARSED[:17], REPLACEMENTS, GAME_VERSIONS, [INSTALLED[0], INSTALLED[3], INSTALLED[5]]):
    lines.append({"fn": "build_import_check_report", "args": [p, mods], "kwargs": {"replacements_by_old_workshop_id": rules, "game_version": version}})
for p, wdetails, rules in itertools.product([PARSED[10], PARSED[15], PARSED[16], PARSED[21]], DETAILS_BY_WORKSHOP, REPLACEMENTS):
    for mods in [INSTALLED[0], INSTALLED[6]]:
        lines.append({"fn": "build_import_check_report", "args": [p, mods, None, None, wdetails, rules, "1.5"]})
for p, details, sources, rules in itertools.product(PARSED[:6], DETAILS_BY_PACKAGE[2:5], INSTALL_SOURCES[1:3], REPLACEMENTS[1:3]):
    lines.append({"fn": "build_import_check_report", "args": [p, INSTALLED[2], details, sources, None, rules, "1.5"]})
# 已安裝替代版本／replacement_detail 命中／缺名稱的安裝項。
MOD_C = {"package_id": "author.c", "workshop_id": "7777777777"}
MOD_BARE = {"workshop_id": "6666666666"}
EXTRA_PARSED = [
    parsed(["author.a"], ["A"], [WID_X]),
    parsed(["author.a"], [], []),
    parsed(["author.c", "author.bare"], [], ["", "6666666666"]),
    parsed([], [], ["6666666666", "7777777777"]),
]
EXTRA_DETAILS = [
    None,
    {"author.a": {"replacement": {"selected": {"workshop_id": WID_A, "name": "R"}}}},
    {"author.a": {"replacement": {"selected": {"workshop_id": WID_A}}}, "author.bare": {"workshop_id": "6666666666"}},
]
for p, details, rules, mods in itertools.product(EXTRA_PARSED, EXTRA_DETAILS, REPLACEMENTS[:3], [[MOD_A], [MOD_A, MOD_C, MOD_BARE]]):
    for version in ["v1.4", "1.5"]:
        lines.append({"fn": "build_import_check_report", "args": [p, mods, details, None, None, rules, version]})
for bad in [None, "mods", [1], [None], ["x"], 0, {"k": {"package_id": "a"}}]:
    lines.append({"fn": "build_import_check_report", "args": [PARSED[0], bad]})
with open("inputs.jsonl", "w", encoding="utf-8") as f:
    for line in lines:
        f.write(json.dumps(line, ensure_ascii=False) + "\n")
print(len(lines))
