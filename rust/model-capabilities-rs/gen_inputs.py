"""產生 backend/ai/def_model_capabilities.py 的真實與邊界輸入（rust-anything record --inputs）。"""
import itertools
import json

URLS = [
    "", "http://127.0.0.1:11434/v1", "http://localhost:8000", "https://LOCALHOST/v1", "http://0.0.0.0:1234",
    "http://my-box.local:8080/v1", "http://MY-BOX.LOCAL", "https://api.openai.com/v1", "https://dashscope.aliyuncs.com/compatible-mode/v1",
    "localhost:11434", "127.0.0.1", "//localhost/x", " \t http://localhost", "\x00\x1fhttp://localhost", "http://local\nhost/",
    "http://user:pw@localhost:99", "http://a@b@localhost", "http://localhost@evil.com", "http://evil.com#@localhost",
    "http://[::1]:8080", "http://[127.0.0.1]/", "http://[localhost]/", "http://[v1.x.local]/", "http://[vg.x]/", "http://[fe80::1%25eth0.local]:1",
    "http://[fe80::1%]/", "http://[::1", "http://::1]/", "http://x[::1]/", "http://[::1]x/", "http://[::ffff:1.2.3.4]/",
    "http://[1:2:3:4:5:6:7:8:9]/", "http://[::01.2.3.4]/", "http://[V1.x.local]/",
    "http://ｌｏｃａｌｈｏｓｔ/", "http://a\uff03b.local/", "http://x\u2100.local/", "http://b\uff20x.local/", "http://\u0130.local", "http://LOCAL\u0130/",
    "HTTP://Box.Local", "1http://localhost", "h ttp://localhost", "ftp+x.y-z://host.local", "file:///etc", "mailto:a@localhost",
    "http://.local", "http://x.local.", "http://x.locals", "http://localhost:", "http://:80", "http://@", "http:localhost",
    "http://h\u212a.local", "http://ex\u017fample.local",
]

MODELS = [
    "", "gpt-5", "GPT-5", "gpt-5-mini", "gpt-5.1", "gpt-5.2-codex", "gpt-5.3", "gpt-5.4", "gpt-5.5-pro", "gpt-5.6", "gpt-5x", "gpt-50",
    "gpt-4.1", "gpt-4.1-mini", "gpt-4.10", "o1", "o1-mini", "o3", "o4-mini", "o2", "o1x", "gpt-4o", "gpt-4o-mini", "gpt-4-turbo",
    "gpt-4.turbo-2024", "chatgpt-4o-latest", "gpt-3.5-turbo", "gpt-4", " gpt-5 ", "gpt-5\n", "x gpt-5",
    "deepseek-v4", "deepseek_chat", "DeepSeek-Reasoner", "deepseek-v3", "deepseek-v3.1", "deepseek-v32", "deepseek-r1", "deepseek-coder",
    "qwen-long", "qwen3.6-plus", "qwen3.5_flash", "qwen-plus", "qwen-turbo-latest", "qwen-plusx", "qwen3-coder-plus", "qwen2.5-72b-instruct",
    "qwen2.5-7b-chat", "qwen3.6-max", "qwen3-max-preview", "qwen-max", "qwen3", "qwen3.5", "qwq-32b", "qwen1.5",
    "kimi-k2.6", "kimi-k2-thinking", "kimi_k2turbo", "kimi-k2-0905", "moonshot-kimi-k2", "kimi-k1.5", "moonshot-v1-8k",
    "glm-5", "glm-5.1", "glm-4.5", "glm-4.9", "glm-4", "zhipu-x", "doubao-seed", "MiniMax-M2", "claude-sonnet-4", "claude-3-7-sonnet",
    "claude-opus-4-1", "claude-opus-4", "claude-3-haiku", "gemini-2.5-pro", "mistral-large", "llama3", "mixtral-8x7b", "yi-large", "yi",
    "unknown-model", "Qw\u0130n", "q\u0131wen", "qwen\u0131", "\u0130", "gpt-5\u0130", "k\u0131m\u0131", "\u212aimi", "mini\u017fax", "kımi-k2-turbo",
    "deep\u017feek", "glm\u0130", "\u00a0claude\u3000",
]

lines = []
for url in URLS:
    lines.append({"fn": "is_local_openai_compatible_base", "args": [url]})
for model in MODELS:
    lines.append({"fn": "resolve_model_token_budget", "args": [model]})
for model, url in itertools.product(MODELS[::5], ["", "https://api.openai.com/v1", "http://localhost:1", "http://[::1]/", "http://[127.0.0.1]/"]):
    lines.append({"fn": "resolve_model_token_budget", "args": [model, url]})
VALUES = [
    None, "", "default", "DEFAULT", " auto ", "minimal", "low", "Medium", "HIGH", "xhigh", "max", "MAX ", "ultra", 0, 1, True, False,
    "off", "disable", "disabled", "false", "0", "on", "enable", "enabled", "true", "1", 1.0, 0.0, [], ["low"], {}, {"a": 1},
    "Off", "\u00a0low\u3000", "m\u0130nimal", "\u212a", "hıgh", {"$int": "123456789012345678901234"}, 2.5, -0.0, "OFF\n",
]
for v in VALUES:
    lines.append({"fn": "normalize_reasoning_effort", "args": [v]})
    lines.append({"fn": "normalize_reasoning_mode", "args": [v]})
with open("inputs.jsonl", "w", encoding="utf-8") as f:
    for line in lines:
        f.write(json.dumps(line, ensure_ascii=False) + "\n")
print(len(lines))
