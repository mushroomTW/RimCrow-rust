"""建立 parsers 的測試檔（fixtures/）並產生 record --inputs 輸入。

沿用 gen_detector_fixtures.py 的測試檔，再加上各格式解析器專用的內容。
"""
import json
import shutil
from pathlib import Path

HERE = Path(__file__).resolve().parent
FIX = HERE / "fixtures"
if FIX.exists():
    shutil.rmtree(FIX)
import gen_detector_fixtures  # noqa: E402,F401  建立 detector 共用的測試檔

FILES = {
    # ModsConfig
    "ModsConfig_full.xml": '<?xml version="1.0" encoding="utf-8"?>\n<ModsConfigData><version>1.5</version><activeMods>'
    '<li>brrainz.harmony</li><li> Ludeon.RimWorld </li><li>UnlimitedHugs.HugsLib_steam</li><li></li><li>a.b_local</li>'
    '<li>brrainz.harmony</li><li><!-- c -->x.y</li><li>p<b/>q</li><li>_steam</li></activeMods>'
    '<knownExpansions><li>ludeon.rimworld.royalty</li></knownExpansions></ModsConfigData>',
    "nested_active.xml": '<root><x><activeMods><li>deep.mod</li></activeMods></x></root>',
    "modsconfig.xml": '<root><x><activeMods><li>Deep.Mod</li></activeMods></x></root>',
    "msc_cdata.xml": '<ModsConfigData><activeMods><li><![CDATA[cd.mod]]></li><li>a&amp;b.mod</li></activeMods></ModsConfigData>',
    # ModList
    "modlist_full.xml": '<ModList><Name> My List </Name><modIds><li>a.one</li><li></li><li>B.Two_steam</li><li>c.three</li>'
    '<li>a.one</li></modIds><modNames><li>One</li><li>Skip</li><li> Two </li></modNames>'
    '<modSteamWorkshopIds><li>111</li><li>222</li><li> 0 </li><li>444</li><li>555</li><li>666</li></modSteamWorkshopIds></ModList>',
    "modlist_noname.xml": '<modlist><x><modIds><li>n.mod</li></modIds></x><Name></Name></modlist>',
    "modlist_nested_name.xml": '<modlist><meta><Name>Nested</Name></meta><modIds><li>n.mod</li></modIds></modlist>',
    "modlist_only_ws.xml": '<root><modSteamWorkshopIds><li>1</li></modSteamWorkshopIds></root>',
    # RML
    "list.rml": '<savedModList><meta><gameVersion>1.5</gameVersion><modIds><li>m.a</li><li>m.b</li><li></li><li>m.d</li></modIds>'
    '<modSteamIds><li>10</li><li>0</li><li>30</li></modSteamIds><modNames><li>MA</li><li>MB</li><li>MC</li><li>MD</li></modNames></meta>'
    '<modList><ids><li>d.a</li><li>d.b_STEAM</li><li></li><li>d.d</li></ids><names><li></li><li>DB</li></names></modList></savedModList>',
    "list_meta_only.rml": '<savedModList><meta><modIds><li>m.a</li><li>m.b</li></modIds><modNames><li>MA</li></modNames>'
    '<modSteamIds><li>7</li></modSteamIds></meta></savedModList>',
    "list_empty_ids.rml": '<savedModList><meta><modIds><li>m.a</li></modIds></meta><modList><ids/></modList></savedModList>',
    # Savegame
    "save_full.rws": '<savegame><meta><gameVersion>1.5</gameVersion><modIds><li>ludeon.rimworld</li><li>x.y</li><li> </li>'
    '<li>X.Y</li></modIds><modSteamIds><li>0</li><li>123</li><li>9</li></modSteamIds><modNames><li>Core</li><li>XY</li></modNames>'
    '</meta><game/></savegame>',
    "save_deep.xml": '<other><wrap><meta><modIds><li>deep.save</li></modIds><modNames><li>Deep</li></modNames></meta></wrap></other>',
    # RimPy XML
    "rimpy_full.xml": '<root><mod packageId="attr.pkg" name="Attr Name" workshopId="123"/>'
    '<mod><packageId>child.pkg</packageId><name>Child</name><workshopId>456</workshopId></mod>'
    '<item>text.pkg</item><entry>7891011</entry><li>12</li><LI>upper.pkg</LI>'
    '<mod id="id.attr" steamId="77"><title>T</title><publishedFileId>88</publishedFileId></mod>'
    '<Mod><PackageId>case.pkg</PackageId><DisplayName>Case</DisplayName><SteamId>99</SteamId></Mod>'
    '<mod><id>child.pkg</id></mod><mod workshopId="5555555"/><mod workshopId="5555555"/><mod workshopId="abc"/>'
    '<mod><name>NoPid</name></mod><mod> <package_id>sp.pkg</package_id> </mod>'
    '<wrap><activeMods><li>active.one</li><li>attr.pkg</li><li>Active.Two_steam</li><li></li><li>nodot</li><li> NoDot2_steam </li></activeMods></wrap></root>',
    "rimpy_ns.xml": '<root xmlns="urn:x"><mod packageId="ns.pkg"/><li>ns.li</li></root>',
    "rimpy_root_mod.xml": '<mod packageId="root.pkg" name="Root"><li>inner.pkg</li></mod>',
    "rimpy_text_child.xml": '<root><mod>outer.pkg<name>N</name></mod><li>a<b/>.c</li><li>１２</li><li>²</li></root>',
    "rimpy_dup.xml": '<root><mod packageId="Dup.Pkg_steam"/><mod packageId="dup.pkg"/></root>',
    "rimpy_empty.xml": '<root/>',
    # RimSort JSON
    "rimsort.json": json.dumps({"name": "Sorted", "mods": ["brrainz.harmony", "1234567", "1234567", "short1", "",
        {"packageId": "obj.pkg", "name": "Obj", "workshopId": "321"},
        {"package_id": "obj2.pkg", "displayName": "Obj2", "url": "https://steamcommunity.com/sharedfiles/filedetails/?id=999"},
        {"id": "obj3.pkg", "sourceUrl": "https://github.com/x/y"},
        {"workshop_id": "7777777"}, {"steamId": "abc"}, {"steamId": 8888888}, {"packageId": 5, "name": None},
        {"packageId": "obj.pkg"}, 42, None, ["nested"], {"url": "id=123456789"},
        {"packageId": "float.pkg", "workshopId": 1.5}, {"packageId": "t.pkg", "workshopId": True}]}),
    "rimsort_active.json": json.dumps({"active_mods": ["a.b"], "mods": []}),
    "rimsort_empty.json": json.dumps({"mods": []}),
    "rimsort_str.json": json.dumps({"modList": "ab.c"}),
    "rimsort_dict.json": json.dumps({"mod_list": {"k.one": 1, "k.two": 2}}),
    "rimsort_num.json": json.dumps({"mods": 5}),
    "rimsort_noname.json": json.dumps({"activeMods": ["x.y"], "name": ""}),
    "rimsort_namenum.json": json.dumps({"activeMods": ["x.y"], "name": 1.0}),
    "rimsort_in.xml": json.dumps({"activeMods": ["in.xml"], "name": "XmlJson"}),
    # RimCrow JSON
    "rimcrow.json": json.dumps({"format": "rimcrow_json", "package_ids": ["a.b", "C.D_steam", "", "a.b", 12],
        "modlist": ["e.f", {"package_id": "g.h", "name": " GH ", "workshop_id": "55"},
                    {"package_id": "i.j", "url": "https://steamcommunity.com/?id=66"},
                    {"package_id": "k.l", "source_url": "https://x"}, {"name": "nopid"}, 7],
        "mod_names": {"a.b": "AB", "c.d": None, "e.f": " EF "},
        "workshop_ids": ["55", "77", "77", "", 0, "0", 1e20]}),
    "rimcrow_list.json": json.dumps(["x.y", {"package_id": "z.w", "workshopId": "1"}, 3, None,
        {"package_id": "s.u", "sourceUrl": "https://steamcommunity.com/?id=4242"}, {"package_id": "g.u", "url": "https://g"}]),
    "rimcrow_names_list.json": json.dumps({"package_ids": ["a.b"], "mod_names": ["A"]}),
    "rimcrow_pids_str.json": json.dumps({"package_ids": "ab"}),
    "rimcrow_pids_num.json": json.dumps({"package_ids": 3}),
    "rimcrow_pids_none.json": json.dumps({"package_ids": None}),
    "rimcrow_pids_dict.json": json.dumps({"package_ids": {"k.a": 1}}),
    "rimcrow_ws_only.json": json.dumps({"workshop_ids": ["1", "2"]}),
    "rimcrow_empty_obj.json": "{}",
    "rimcrow_scalar.json": "42",
    "rimcrow_null.json": "null",
    "rimcrow_bad.json": "{bad json",
    "rimcrow_ws.json": "   \n",
    "rimcrow_nan.json": '{"package_ids": [NaN, Infinity, -0.0, 1e400, 12345678901234567890123]}',
    "rimcrow_nested.json": json.dumps({"package_ids": [["a", 1], {"k": "v"}, True, False, None, 0.1]}),
    "rimcrow_ws_in.json": json.dumps({"workshop_ids": [" 9 ", {"a": 1}, [2]]}),
    "rimcrow_mn_none.json": json.dumps({"modlist": [{"package_id": "q.r", "name": None}], "mod_names": {"q.r": "QR"}}),
    "rimcrow_bom.json": "﻿" + json.dumps(["bom.mod"]),
    "rimcrow_trailing.json": '["a.b"] extra',
    # Plain text
    "plain_full.txt": "Created with RimSort 1.0\nRimWorld game version this list was created for: 1.5\nTotal # of mods: 3\n"
    "Harmony [brrainz.harmony][https://steamcommunity.com/sharedfiles/filedetails/?id=2009463077]\n"
    "Core [ludeon.rimworld][No URL specified]\n"
    "GitMod [git.mod][https://github.com/a/b]\n"
    "Weird name [bad pkg][x]\n"
    "Spaces  [sp.mod][ https://steamcommunity.com/?id=5 ]  \n"
    "a.b.c # trailing comment\n"
    "2009463077\n2009463077\nhttps://steamcommunity.com/?id=818773962\n"
    "ludeon\nludeon.rimworld.royalty\nnot a mod line that is quite long and should be trimmed at fifty chars ok\n"
    "#comment\n// comment\n\n   \n"
    "Uni [模組.名稱][No URL Specified]\n"
    "Mark [á.b][No URL specified]\n"
    "Super [x².y][No URL specified]\n"
    "Num id=١٢٣\n",
    "plain_only_bad.txt": "hello\nworld\n",
    "plain_ws_id.txt": "1234567\n",
    "plain_short.txt": "123456\nid=42\n",
    "plain_hash.txt": "#x\n  mod.a#b\nfoo#bar.baz\n",
    "plain_bracket.txt": "N [p.q][u] [r.s][v]\n[p.q][u]\nN\t[p.q][u]\n",
    "noext_text": "a.b\n",
    # Workshop IDs
    "ws_full.txt": "# header\n2009463077\n2009463077\nhttps://steamcommunity.com/sharedfiles/filedetails/?id=818773962\n"
    "1234567\n",
    "ws_with_bad.list": "2009463077\n1234567\n7654321\n1111111\n2222222\n3333333\n4444444\n5555555\n6666666\n7777777\n"
    "bad line here that is long enough to be trimmed\n// slash comment\n",
    "ws_noid.txt": "steamcommunity.com/?id=abc\nsteamcommunity.com/x?id=\n",
    "ws_super.txt": "²²²²²²²\n",
}
for name, text in FILES.items():
    (FIX / name).write_text(text, encoding="utf-8", newline="")

RAW = {
    "ignore_plain.txt": b"\x81\x81\x81a.b\n",
    "u16_rimsort.json": json.dumps({"mods": ["u16.mod"]}).encode("utf-16"),
    "cp1252_plain.txt": b"caf\xe9.mod\n\x93quoted\x94.mod\n",
    "u16_modsconfig.xml": "<ModsConfigData><activeMods><li>u.sixteen</li></activeMods></ModsConfigData>".encode("utf-16-le"),
}
for name, data in RAW.items():
    (FIX / name).write_bytes(data)

names = sorted(p.name for p in FIX.iterdir())
paths = [str(FIX / n) for n in names]
paths += [str(FIX / "missing.txt"), "", None, 3, (FIX / "rimsort.json").as_posix()]
with open(HERE / "inputs.jsonl", "w", encoding="utf-8") as f:
    for p in paths:
        f.write(json.dumps({"fn": "parse_load_order_file", "args": [p]}, ensure_ascii=False) + "\n")
print(len(paths))
