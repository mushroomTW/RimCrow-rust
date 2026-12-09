"""產生 versioning 的真實與邊界輸入（rust-anything record --inputs）。"""
import json

V = ["1.5.4069 rev95", "1.6", "1", "", "   ", "abc", "v1.4", "1.", ".5", "10.20.30", "1.5beta",
     "١.٥", "１.５", "²1.5", "1².5", " 1.5 ", "1.06", "01.5",
     "99999999999999999999.1", "1.99999999999999999999", "0.0", "0", "Core 1.3.3389", "१.६"]
LISTS = [None, [], ["1.5"], ["1.4", "1.5", "1.6"], ["1.3"], ["", "  "], ["abc"], ["1.6", "1.6.1"],
         ["1.5", "abc", "1.4"], ["2.0"], ["１.５"], ["1"], ["0.9", "1.0"], ["v1.5 rev1"],
         ["99999999999999999999.1"], ["1.10", "1.9"]]
lines = []
for v in V:
    lines.append({"fn": "extract_major_game_version", "args": [v]})
    for w in ["1.5", "1.5.4069", "1.6", "", "abc", "١.٥"]:
        lines.append({"fn": "matches_major_game_version", "args": [v, w]})
for cur in ["1.5", "1.6.4500", "", "abc", "1", "2.0", "1.10", "１.５"]:
    for l in LISTS:
        lines.append({"fn": "version_preference_key", "args": [cur, l]})
        lines.append({"fn": "score_version_support", "args": [cur, l]})
with open("inputs.jsonl", "w", encoding="utf-8") as f:
    for line in lines:
        f.write(json.dumps(line, ensure_ascii=False) + "\n")
print(len(lines))
