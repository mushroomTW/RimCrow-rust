"""產生 backend/load_order/language_pack_ownership.py 的真實與邊界輸入（rust-anything record --inputs）。"""
import itertools
import json

MAIN = {"package_id": "Author.Main", "name": "Main Mod", "mod_type": "Mod", "file_stats": {"code_dll": 3, "lang_xml": 10}}
OTHER = {"package_id": "author.other_steam", "name": "Other", "mod_type": "Mod"}
LIB = {"package_id": "brrainz.harmony", "name": "Harmony", "mod_type": "Mod"}
DLC = {"package_id": "Ludeon.RimWorld.Royalty", "name": "Royalty", "mod_type": "DLC"}
LP2 = {"package_id": "other.lang", "name": "Other Lang", "mod_type": "LanguagePack"}

STATS = [
    None, {}, {"lang_xml": 5}, {"lang_xml": "3", "code_dll": "0"}, {"lang_xml": " １２ ", "image": 0},
    {"lang_xml": "1_0"}, {"lang_xml": "1__0"}, {"lang_xml": "_1"}, {"lang_xml": 2.7, "audio": 0.4},
    {"lang_xml": -1}, {"lang_xml": True}, {"lang_xml": [1]}, {"lang_xml": "abc"}, {"lang_xml": "3.0"},
    {"lang_xml": 1, "game_xml": 1}, {"lang_xml": 1, "code_dll": None}, {"lang_xml": "+7", "image": "-0"},
    {"lang_xml": {"$int": "99999999999999999999"}}, {"lang_xml": {"$int": "-99999999999999999999"}}, [1], "stats", 0,
]
MOD_TYPES = [
    {}, {"mod_type": "LanguagePack"}, {"mod_type": " Mod "}, {"user_mod_type": "LanguagePack", "mod_type": "Mod"},
    {"user_mod_type": "  ", "mod_type": ""}, {"is_language_pack": True}, {"is_language_pack": 1},
    {"user_mod_type": 5}, {"mod_type": None}, {"mod_type": ["LanguagePack"]},
]

lines = []
for m, wide in itertools.product(MOD_TYPES, [None, True, False]):
    lines.append({"fn": "get_effective_mod_type", "args": [m], "kwargs": {"wide_detection": wide}})
    lines.append({"fn": "is_language_pack_mod", "args": [m, wide]})
for s, wide in itertools.product(STATS, [None, True, False]):
    lines.append({"fn": "get_effective_mod_type", "args": [{"file_stats": s, "mod_type": "Mod"}, wide]})
for bad in [None, [], "", 0, [1], "mod", 3, True]:
    lines.append({"fn": "get_effective_mod_type", "args": [bad]})
    lines.append({"fn": "is_usable_language_pack_ownership", "args": [bad]})
for conf in ["high", " HIGH ", "Medium", "low", "unknown", "", None, 1]:
    lines.append({"fn": "is_usable_language_pack_ownership", "args": [{"summary_confidence": conf}]})


def pack(pid="zh.lang", **extra):
    base = {"package_id": pid, "name": "中文語言包", "mod_type": "LanguagePack"}
    base.update(extra)
    return base


DEPS = [
    [], [{"package_id": "Author.Main"}], [{"package_id": "author.main_steam"}, {"target_id": "author.other"}],
    [{"package_id": "brrainz.harmony"}, {"package_id": "Author.Main"}], [{"package_id": "ludeon.rimworld"}],
    [{"package_id": "ludeon.rimworld.royalty"}], [{"package_id": "brrainz.harmony_steam_steam"}],
    [{"package_id": "other.lang"}], [{"package_id": "missing.mod"}], [{"package_id": "missing.a"}, {"package_id": "missing.b"}],
    [{"package_id": ""}, {"target_id": None}, "notdict", {"package_id": "Author.Main"}, {"package_id": "author.main"}],
    "string-rules", {"k": "v"}, None, 5,
]
PACKS = []
for deps, after in itertools.product(DEPS, DEPS[:6]):
    PACKS.append(pack(dependencies_mods=deps, load_after_mods=after))
PACKS += [
    pack(rules={"dependencies": [{"package_id": "author.other"}], "load_after": [{"package_id": "Author.Main"}]}),
    pack(rules={"dependencies": "x", "load_after": None}, dependencies_mods=[{"package_id": "author.main"}]),
    pack(rules=[1], load_after_mods=[{"package_id": "author.main"}, {"package_id": "author.other"}]),
    pack(rules={"load_after": []}, dependencies_mods=[{"package_id": "author.main"}]),
    pack(mod_type="Mod", dependencies_mods=[{"package_id": "author.main"}]),
    pack(pid="ZH.Lang_local", load_after_mods=[{"package_id": "author.main"}]),
    {"package_id": "wide.lang", "mod_type": "Mod", "file_stats": {"lang_xml": 4}, "dependencies_mods": [{"package_id": "author.main"}]},
]
INDEXES = [
    {}, {"author.main": MAIN}, {"author.main": MAIN, "author.other": OTHER, "brrainz.harmony": LIB, "other.lang": LP2},
    {"author.main": {"name": "x", "is_language_pack": True}}, {"author.main": None}, {"author.main": ""}, [1],
]
USER_RULES = [
    None, {}, {"zh.lang": {"languagePackOwners": {"owners": ["Author.Main"]}}},
    {"zh.lang": {"languagePackOwners": {"owners": ["author.other", "AUTHOR.OTHER_steam"], "replace": True}}},
    {"zh.lang": {"languagePackOwners": {"owners": "author.other", "replace": 1}}},
    {"zh.lang": {"languagePackOwners": {"owners": [], "replace": True}}},
    {"zh.lang": {"languagePackOwners": {"owners": None}}}, {"zh.lang": {"languagePackOwners": ["a"]}},
    {"zh.lang": {"languagePackOwners": {"replace": True}}}, {"zh.lang": None}, {"zh.lang": "x"}, ["zh.lang"], "rules",
    {"zh.lang": {"languagePackOwners": {"owners": ["missing.x", "author.main_steam"]}}},
]
for p in PACKS:
    for idx in INDEXES[:3]:
        lines.append({"fn": "resolve_language_pack_ownership_for_mod", "args": [p, idx]})
for p, idx, rules in itertools.product(PACKS[::9], INDEXES, USER_RULES):
    lines.append({"fn": "resolve_language_pack_ownership_for_mod", "args": [p, idx, rules]})
for p in PACKS[::7]:
    for wide in [True, False]:
        lines.append({"fn": "resolve_language_pack_ownership_for_mod", "args": [p, INDEXES[2], None, wide]})

MOD_LISTS = [
    [], [MAIN, OTHER, LIB, DLC, LP2, pack(dependencies_mods=[{"package_id": "author.main"}])],
    [MAIN, pack(load_after_mods=[{"package_id": "author.main"}, {"package_id": "author.other"}]), OTHER],
    [MAIN, pack(dependencies_mods=[{"package_id": "author.main"}], coexist_workshop_variant=pack(load_after_mods=[{"package_id": "author.other"}])), OTHER],
    [MAIN, dict(MAIN, coexist_workshop_variant={"mod_type": "LanguagePack", "dependencies_mods": [{"package_id": "author.main"}]})],
    [pack(), pack(dependencies_mods=[{"package_id": "author.main"}]), MAIN],
    [{"package_id": ""}, {"name": "no id"}, MAIN, pack(dependencies_mods=[{"package_id": "author.main"}])],
    [MAIN, {"package_id": "wide.lang", "mod_type": "Mod", "file_stats": {"lang_xml": 2}, "load_after_mods": [{"package_id": "author.main"}]}],
    [MAIN, pack(coexist_workshop_variant="x"), pack(pid="b_steam_steam", coexist_workshop_variant=pack(dependencies_mods=[{"package_id": "author.main"}]))],
    [MAIN, 5], [None],
]
for mods, rules, wide in itertools.product(MOD_LISTS, USER_RULES[:5] + USER_RULES[-1:], [None, True, False]):
    lines.append({"fn": "resolve_language_pack_ownership_for_mods", "args": [mods, rules, wide]})
with open("inputs.jsonl", "w", encoding="utf-8") as f:
    for line in lines:
        f.write(json.dumps(line, ensure_ascii=False) + "\n")
print(len(lines))
