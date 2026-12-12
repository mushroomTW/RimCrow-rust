# RimCrow（Rust 重写版）

[繁體中文](./README_ZH-TW.md) | [English](./README_EN.md)

这是 [RimCrow](https://github.com/Inky-Feather/RimCrow) 的纯 Rust + GPUI 重写分支（`rust-rewrite`）。RimCrow 是面向 **RimWorld** 的桌面模组管理器；本分支把原版的 Python 后端与 Vue + pywebview 前端改写成原生 Rust 桌面程序，不再依赖 Python、Node.js 或 WebView2。

> **由 AI 完成**：本分支的 Rust 重写由 AI（Claude）使用 [rust-anything](https://github.com/erkamyaman/rust-anything) 逐一移植、比对原版行为后完成并提交。

> **开发中**：本分支尚未发布正式版，少数功能与原版不同（见 [与原版的差异](#与原版的差异)）。日常使用请继续使用原版的 [发布版](https://github.com/Inky-Feather/RimCrow/releases)。

## 当前状态

| 平台 | 状态 |
| --- | --- |
| Windows | 主要开发与实机验证平台。 |
| macOS | CI 编译与测试通过，未做实机验证。 |
| Linux | CI 编译与测试通过，未做实机验证；编译需要额外的系统依赖（见下文）。 |

与原版行为一致性的验证方式：核心逻辑按单元移植，并与原版 v0.24.19 在相同输入下逐项比对结果。已比对的部分包括模组内容分析、自动排序（实机 35 个模组的排序结果与原版一致）、分享码、导入检查与工坊查表等。

## 已可在界面使用的功能

- **模组列表**：扫描本体、DLC、创意工坊与本地模组；启用 / 停用、调整顺序、临时启用、问题提示；保存为 `ModsConfig.xml`。
- **模组库部署**：模组库中的模组以 `_Link_` 目录链接（Windows 为 junction）部署到游戏 `Mods` 目录，优先级与原版相同（DLC > 本地 > 模组库 > 创意工坊）。
- **模组类型分析**：与原版相同，依 `LoadFolders.xml`、版本文件夹和文件内容判断模组类型（组件、语言包、贴图、音效、XML）与支持的语言。
- **自动排序**：经典 / 边缘增强两种策略，支持社区规则、用户规则、依赖贴边、语言包贴边与宽泛语言包判定；排序设置会保存。
- **备份与分享**：加载顺序备份轮换与还原、`RC-` 分享码生成与导入；导入时生成导入检查报告（缺失、可订阅、替代版本、其他版本）。
- **创意工坊与下载**：按工坊 ID 查询条目详情、解析工坊合集；SteamCMD 下载（首次使用自动安装）；Steam 客户端订阅、取消订阅与重新下载；Git 仓库（源码或 Release）订阅、zip 直链安装与一键更新。
- **外部数据**：一键下载社区规则库、社区工坊数据库、替代 Mod 数据库、Multiplayer 兼容表与 MP Compat 适配缓存；下载后先校验再替换，失败时保留旧文件。下载地址可在界面修改。
- **GitHub 镜像**：直连 / 自动 / 自定义节点；可刷新动态镜像目录（ghproxy-next、HiWiki）并探测节点健康，自动模式会使用健康的动态节点，也可单独选用某个动态节点；各来源保留 7 天内的快照，节点下载失败后冷却 10 分钟；自定义节点可一键探测支持的资源类型。
- **Multiplayer 联机兼容**：开启「联机兼容性检查」且已安装 Multiplayer 时，详情面板显示官方兼容表状态与 MP Compat 是否可修正；模组列表可搜索兼容状态或「可修正」，并可按联机兼容排序。
- **多环境（Profile）**：自动检测 RimWorld 与用户数据路径，新增、切换、删除环境，启动游戏。
- **工具**：模组全文搜索、残留配置扫描、推荐清单导出（TXT / Markdown / DOCX / PDF）。
- **贴图优化**：用 todds 生成 DDS / ZSTD 贴图与清除产物；缩放阶梯（20%–80%，按原图尺寸挑选可整除且不低于最短边下限的比例）、三种处理模式、模组与单个文件排除列表、只读分析（待处理数与显存估计）、失败项目以小批次再逐张重试、最近 3 条结果记录。
- **日志与 AI**：读取 `Player.log` 并将错误分组；AI 日志诊断（OpenAI 兼容协议等）；AI 批量生成模组别名与备注、翻译模组名称与简介；别名与备注也可在详情面板手动编辑，模组列表以别名显示。API Key 存放在系统凭据库。
- **界面翻译**：「设置 → 界面翻译管理」可逐条修改或重置界面文字、开启翻译模式记录屏幕上出现过的文字、AI 一键补全未翻译条目，并用文件对话框导出 / 导入翻译工作文件（格式与原版相同）；译文保存为 `data/locales/<语言>.json` 覆盖内置文本。
- **旧版数据导入**：从原版数据目录单向、只读导入环境与模组数据，不会修改原版文件。

## 与原版的差异

- 原版内置的创意工坊浏览器：改为原生查询界面加系统默认浏览器。
- 翻译模式不能在界面上直接点选文字修改：改为开启翻译模式后记录屏幕上出现过的文字，再到翻译管理面板筛选修改。目前界面大部分文字仍直接写在代码里，只有经过语言键的文字能被翻译与记录。
- 贴图分析只提供各模组的数量、大小、待处理、缩放数与显存估计，没有原版的缩放比例明细与孤立输出统计；PNG 只读文件头判断尺寸与 Alpha。
- 以下流程在开发中没有实际跑完整：todds 下载与贴图转换、Steam 客户端订阅 / 取消订阅 / 重新下载（只验证过只读的已订阅列表）、AI 调用（别名、翻译、补全界面翻译）。使用前请先备份。

## 从源码构建

### 前置依赖

- Rust stable（2024 edition），附带 `rustfmt` 与 `clippy`。
- Linux 需要安装 GPUI 的系统依赖，例如 Ubuntu：

  ```bash
  sudo apt-get install -y libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev libfontconfig1-dev pkg-config libsecret-1-dev
  ```

### 编译与运行

Rust 工作区位于 `rust/` 目录：

```bash
cd rust
cargo build --release --workspace
cargo run --release -p rimcrow-ui
```

编译产物为 `rust/target/release/rimcrow-ui`（Windows 为 `rimcrow-ui.exe`）。Steam 订阅功能另外需要同目录下的 `rimcrow-steam-worker` 与 `steam_api64.dll`（Windows），`cargo build --workspace` 会一并生成并复制；只执行 `cargo run -p rimcrow-ui` 不会构建它。

### 检查与测试

```bash
cd rust
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

CI（`.github/workflows/rust-ci.yml`）会在 Windows、macOS、Linux 上执行同样的检查。

## 数据位置

程序使用操作系统的标准目录，不与原版共用数据：

| 内容 | Windows | macOS | Linux |
| --- | --- | --- | --- |
| 设置 `settings.toml` | `%APPDATA%\rimcrow\RimCrow\config` | `~/Library/Application Support/io.rimcrow.RimCrow` | `~/.config/rimcrow` |
| 数据库、规则与外部数据 | `%LOCALAPPDATA%\rimcrow\RimCrow\data` | `~/Library/Application Support/io.rimcrow.RimCrow` | `~/.local/share/rimcrow` |
| 工坊缓存库 | `%LOCALAPPDATA%\rimcrow\RimCrow\cache` | `~/Library/Caches/io.rimcrow.RimCrow` | `~/.cache/rimcrow` |

- 主数据库为 `rimcrow_v2.db`，社区规则在 `rules/communityRules.json`，用户规则在 `rules/user_rules.json`。
- 未在环境中指定时，模组库默认为 `data/mods`，SteamCMD 默认安装到 `data/tools/steamcmd`，todds 在 `data/tools`。
- 界面翻译覆盖在 `data/locales`，Multiplayer 数据为 `multiplayerCompatibility.json` 与 `mpCompatPackageIds.json`，动态镜像目录缓存在 `cache/github_mirror_catalog.json`，贴图排除列表为 `texture_opt_exclusions.json`，贴图结果记录在 `logs/texture-opt/results`。
- 从原版迁移：在设置页的旧版导入中填入原版的安装目录、`data` 目录或 `mod_manager.db` 文件路径。

## 隐私与安全

- 本地的模组扫描、列表管理、排序与备份不需要联网。
- 使用 AI、Steam、GitHub、蓝奏云或下载外部数据时，请求会发送到对应的第三方服务。
- AI API Key 保存在系统凭据库（Windows 凭据管理器、macOS 钥匙串、Linux Secret Service），不写入 `settings.toml`。
- 分享日志、配置或导出文件前，请自行检查是否包含本地路径或其它个人信息。

## 项目结构

```text
rust/
├─ crates/
│  ├─ rimcrow-core             核心领域模型与无状态工具
│  ├─ rimcrow-platform         跨平台路径检测、凭据库、回收站、快捷方式与进程监控
│  ├─ rimcrow-storage          SQLite 数据层、settings.toml 与外部数据导入
│  ├─ rimcrow-legacy-import    原版数据单向只读导入
│  ├─ rimcrow-engine           模组扫描、XML 解析、加载顺序、分享码、规则与自动排序
│  ├─ rimcrow-services         搜索、游戏与日志、贴图、导出、网络与镜像、Steam / SteamCMD、Git 安装、Multiplayer 兼容
│  ├─ rimcrow-steam-worker     Steamworks 辅助程序（订阅 / 取消订阅 / 下载），主程序不直接加载 steam_api
│  ├─ rimcrow-ai               AI 多协议网关、JSON 修复、诊断助手、别名与翻译任务
│  └─ rimcrow-ui               GPUI 桌面程序
├─ *-rs/                       与原版逐项比对验证用的移植单元
├─ DECISIONS.md                架构决策记录
└─ RULES.md                    移植行为规则
```

原版的 Python 后端（`backend/`）与前端（`frontend/`）仍保留在仓库中，作为移植与比对的参考。

## License

MIT
