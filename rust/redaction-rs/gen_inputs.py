"""產生 backend/utils/redaction.py 的真實與邊界輸入（rust-anything record --inputs）。"""
import json

KEYS = [
    "api_key", "API_KEY", " api_key ", "Authorization", "password", "secret", "steam_web_api_key",
    "openai_api_key", "github_token", "proxy_password", "client_secret", "access_token_expiry",
    "my_refresh_token_v2", "token", "apikey", "passwords", "secret_name", "model", "", "  ",
    " password　", "\x1capi_key\x1f", "ＡＰＩ_KEY", "İ_token", "x_ACCESS_TOKEN_y", "名稱_token",
    None, 0, 1, True, False, 1.5, [], ["api_key"], {}, {"k": "v"},
]
VALUES = [
    "sk-1234567890abcdef", "12345678", "123456789", "短", "密碼一二三四五六七八九", "😀😀😀😀😀😀😀😀😀",
    "", " ", None, 0, 1, -1, True, False, 3.14, 1e20, 1e-7, 12345678901234567890, [], ["abc", 1],
    {}, {"a": "b"}, "line\nbreak\ttab'quote\"", "\x00\x7f​",
]
DOCS = [
    {"api_key": "sk-1234567890abcdef", "model": "gpt-5", "nested": {"proxy_password": "secret"}},
    {"headers": {"Authorization": "Bearer abcdefghijklmnop"}, "params": [{"access_token": "t" * 30}]},
    {"steam_web_api_key": "ABCDEF0123456789ABCDEF0123456789", "query": {"appid": 294100, "page": 1}},
    {"a": {"b": {"c": {"d": {"e": {"f": {"g": {"h": {"i": {"password": "deep"}}}}}}}}}},
    [{"token": 1}, {"github_token": None}, {"client_secret": ""}, {"x_secret": 0}, {"y_secret": False}],
    {"list": [[["x"]]], "empty": {}, "n": None, "f": 2.5, "b": True},
    {"名稱": "值", "passwords": ["a", "b"], "PASSWORD": ["a", "b"], "secret": {"k": "v" * 10}},
    "plain", 42, None, True, [], {}, [1, [2, [3, [4, [5, [6, [7, [8, [9]]]]]]]]],
]

lines = []
for k in KEYS:
    lines.append({"fn": "is_sensitive_key", "args": [k]})
for v in VALUES:
    lines.append({"fn": "mask_secret", "args": [v]})
    for n in [16, 0, 1, 8, 64, 100, -1, -4, -63, -64, -100]:
        lines.append({"fn": "fingerprint_secret", "args": [v], "kwargs": {"length": n}})
    lines.append({"fn": "fingerprint_secret", "args": [v]})
for d in DOCS + VALUES:
    lines.append({"fn": "redact_sensitive_data", "args": [d]})
    for depth in [0, 1, 2, 3, -1, 20]:
        lines.append({"fn": "redact_sensitive_data", "args": [d], "kwargs": {"max_depth": depth}})
for k in KEYS:
    if isinstance(k, str):
        lines.append({"fn": "redact_sensitive_data", "args": [{k: "abcdefghijk", "other": {k: 7}}]})
with open("inputs.jsonl", "w", encoding="utf-8") as f:
    for line in lines:
        f.write(json.dumps(line, ensure_ascii=False) + "\n")
print(len(lines))
