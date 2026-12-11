"""產生 backend/database/workshop_selection.py 的真實與邊界輸入（rust-anything record --inputs）。"""
import itertools
import json

WA, WB, WC, WD = "1111111111", "2222222222", "3333333333", "4444444444"

IDS = [
    None, "", 0, "0", "0000000", "123456", "1234567", "12345678901234567890", "123456789012345678901",
    " 2222222222 ", 2222222222, {"$int": "123456789012345678901234"}, "¹²³⁴⁵⁶⁷",
    "１２３４５６７", "12a4567", True, 1.5, [WA], {"id": WA},
]
URLS = IDS + [
    "https://steamcommunity.com/sharedfiles/filedetails/?id=" + WA,
    "https://steamcommunity.com/workshop/filedetails/?foo=1&ID=" + WB,
    "https://x/?İd=" + WC, "https://x/?ıD=" + WC, "https://x/?id=123", "?id=" + "9" * 25,
    "https://x/page?xid=" + WA, "https://github.com/a/b", "https://x/?id=¹²³⁴⁵⁶⁷",
    "&id=１２３４５６７",
]

RAWS = [
    None, {}, {"package_id": "Author.A_steam", "workshop_id": WA, "name": "A", "game_versions": ["1.5"]},
    {"new_workshop_id": WB, "new_name": "B", "new_versions": ["1.4", "1.5"]},
    {"url": "https://steamcommunity.com/sharedfiles/filedetails/?id=" + WC, "title": "  T  "},
    {"url": " https://example.com/m.zip ", "supported_versions": "1.5"},
    {"kind": "git", "url": "https://github.com/a/b", "branch": " dev ", "install_type": " ", "info": {"x": 1}},
    {"source_kind": " GIT ", "url": "", "name": "no url"}, {"sourceKind": "Git", "url": "u", "installType": "zip", "defaultBranch": "main", "info": [1]},
    {"kind": "url"}, {"workshop_id": "0", "url": "u2"}, {"package_id": "", "workshop_id": WD},
    {"name": 5, "workshop_id": WA}, {"title": ["t"], "url": "u3"}, {"game_versions": 7, "workshop_id": WA},
    {"workshop_id": "¹²³⁴⁵⁶⁷"}, {"package_id": None, "title": None, "url": "u4"},
    "raw", [1], 0, 3,
]

lines = []
for v in IDS:
    lines.append({"fn": "normalize_cached_workshop_id", "args": [v]})
for v in URLS:
    lines.append({"fn": "extract_workshop_id_from_url", "args": [v]})
for raw, fallback, origin, rep in itertools.product(RAWS, ["", "Fallback.Pkg_local"], ["import", ""], [False, True]):
    lines.append({"fn": "build_install_source", "args": [raw, fallback, origin, rep]})

SOURCE_LISTS = [
    None, [], RAWS[2:], RAWS[2:7] + RAWS[2:7], [RAWS[2], {"workshop_id": WA, "url": "other", "source_origin": "asset"}],
    [{"package_id": "p", "url": "u", "sourceOrigin": "runtime", "is_replacement": 1}, {"url": "u", "source_origin": ""}],
    [{"kind": "git", "url": "g"}, {"kind": "GIT", "url": "g", "title": "second"}], "abc", ["", None, 0, []], [5], 7, {"k": 1},
]
for sources in SOURCE_LISTS:
    lines.append({"fn": "dedupe_install_sources", "args": [sources]})

SORT_SOURCES = [
    {}, {"kind": "workshop", "workshop_id": WA, "supported_versions": ["1.5"], "source_origin": "import"},
    {"kind": "url", "url": "u", "supported_versions": ["1.4", "1.6", "abc", None, ""], "source_origin": "asset"},
    {"supported_versions": "1.5", "source_origin": "runtime"}, {"supported_versions": ["99999999999999999999.5"]},
    {"supported_versions": [1.5, 2, True]}, {"source_origin": ["import"]}, {"source_origin": {"a": 1}},
    {"supported_versions": 5}, {"workshop_id": 0, "url": None}, {"url": ["u"]}, "src", None,
]
for version, src in itertools.product(["1.5", "1.5.4069", "", "1.6", "v1.4", "１.５"], SORT_SOURCES):
    lines.append({"fn": "install_source_sort_key", "args": [version, src]})

META = [
    {"workshop_id": WA, "package_id": "Author.A", "title": "A title", "author": "me", "time_updated": 100, "game_versions": ["1.5"]},
    {"workshop_id": WB, "package_id": "author.a_steam", "name": "A name", "time_updated": "200", "game_versions": ["1.4"]},
    {"workshop_id": WC, "package_id": "", "time_updated": 150, "game_versions": ["1.6"], "preview_url": "p"},
    {"workshop_id": WA, "package_id": "dup", "title": "dup", "time_updated": 1},
    {"workshop_id": "123", "title": "short"}, {"workshop_id": WD, "time_updated": None, "author": ""},
]
META_ODD = [
    [{"workshop_id": WA, "time_updated": " 1_000 "}, {"workshop_id": WB, "time_updated": 999.9}],
    [{"workshop_id": WA, "time_updated": {"$int": "99999999999999999999"}}, {"workshop_id": WB, "time_updated": -5}],
    [{"workshop_id": WA, "time_updated": "abc"}], [{"workshop_id": WA, "time_updated": "1.5"}],
    [{"workshop_id": WA, "time_updated": [1]}], [{"workshop_id": WA, "time_updated": True}, {"workshop_id": WB, "time_updated": 1}],
    [{"workshop_id": WA, "game_versions": "1.5"}, {"workshop_id": WB, "game_versions": {"1.5": 1}}], [{"workshop_id": WA, "game_versions": 3}],
    [{"workshop_id": WA}, {"workshop_id": WB}], [{"workshop_id": WB}, {"workshop_id": WA}],
    [{"workshop_id": WA, "author": "x"}, {"workshop_id": WB}], ["meta"], [None], [{"workshop_id": "²" * 7}],
    [{"workshop_id": WA, "time_updated": "٣"}, {"workshop_id": WB, "time_updated": "+4"}], "ab", 5,
]
REPLACEMENTS = [
    [{"new_workshop_id": WC, "new_name": "New C", "new_package_id": "author.c", "new_versions": ["1.5"]}],
    [{"new_workshop_id": WD}, {"new_workshop_id": WC, "new_versions": ["1.6"]}, {"new_workshop_id": WD, "new_name": "D2"}],
    [{"new_workshop_id": "1"}, {"new_workshop_id": WA}], [{"new_workshop_id": WB, "new_versions": "1.4"}],
    ["x"], [{"new_workshop_id": WA, "new_versions": 5}], "r", 3,
]
META_MAPS = [
    None, {}, {WC: {"package_id": "Meta.C", "title": "Meta C", "author": "auth", "time_updated": 5, "game_versions": ["1.4"]}},
    {WD: {"name": "Meta D", "time_updated": "7"}, WA: {"package_id": ""}}, {WC: "meta"}, {WC: {"time_updated": "x"}},
    {"": {"title": "empty"}}, [1], "m",
]
VERSIONS = ["1.5", "", "1.6"]
for fn in ["build_workshop_detail_lookup", "select_best_workshop_detail_for_package"]:
    for pkg, metas, reps, maps, ver in itertools.product(
        ["Author.A_steam", ""], [None, META, META[:3]], [None] + REPLACEMENTS[:4], META_MAPS[:4], VERSIONS
    ):
        lines.append({"fn": fn, "args": [pkg, metas, reps, maps, ver]})
for metas, ver in itertools.product(META_ODD, VERSIONS):
    lines.append({"fn": "build_workshop_detail_lookup", "args": ["p", metas, None, None, ver]})
for reps, maps in itertools.product(REPLACEMENTS, META_MAPS):
    lines.append({"fn": "build_workshop_detail_lookup", "args": ["p", META, reps, maps, "1.5"]})
with open("inputs.jsonl", "w", encoding="utf-8") as f:
    for line in lines:
        f.write(json.dumps(line, ensure_ascii=False) + "\n")
print(len(lines))
