# RimCrow（Rust 重写版）

[繁體中文](./README_ZH-TW.md) | [English](./README_EN.md)

这是 [RimCrow](https://github.com/Inky-Feather/RimCrow) 的纯 Rust + GPUI 重写分支（`rust-rewrite`）。RimCrow 是面向 **RimWorld** 的桌面模组管理器；本分支把原版的 Python 后端与 Vue + pywebview 前端改写成原生 Rust 桌面程序，不再依赖 Python、Node.js 或 WebView2。

> **开发中**：本分支尚未发布正式版，功能与原版并未完全对等（见 [与原版的差异](#与原版的差异)）。日常使用请继续使用原版的 [发布版](https://github.com/Inky-Feather/RimCrow/releases)。

## 当前状态

| 平台 | 状态 |
| --- | --- |
| Windows | 主要开发与实机验证平台。 |
| macOS | CI 编译与测试通过，未做实机验证。 |
| Linux | CI 编译与测试通过，未做实机验证；编译需要额外的系统依赖（见下文）。 |

与原版行为一致性的验证方式：核心逻辑按单元移植，并与原版 v0.24.19 在相同输入下逐项比对结果。已比对的部分包括模组内容分析、自动排序（实机 35 个模组的排序结果与原版一致）、分享码、导入检查与工坊查表等。

## 已可在界面使用的功能

- **模组列表**：扫描本体、DLC、工坊与本地模组；启用 / 停用、调整顺序、临时启用、问题提示；保存为 `ModsConfig.xml`。
- **模组类型分析**：与原版相同，按 `LoadFolders.xml`、版本目录和文件内容判断模组类型（程序集、语言包、贴图、音效、XML）与支持的语言。
- **自动排序**：经典 / 边缘增强两种策略，支持社区规则、用户规则、依赖贴边、语言包贴边与宽泛语言包判定；排序设置会保存。
- **备份与分享**：加载顺序备份轮换与还原、`RC-` 分享码生成与导入；导入时生成导入检查报告（缺失、可订阅、替代版本、其它版本）。
- **外部数据**：一键下载社区规则库、社区工坊数据库、替代 Mod 数据库与 Multiplayer 兼容表；下载后先校验再替换，失败时保留旧文件。支持 GitHub 镜像（直连 / 自动 GH-Proxy / 自定义节点）。
- **多环境（Profile）**：自动检测 RimWorld 与用户数据路径，新增、切换、删除环境，启动游戏。
- **工具**：模组全文搜索、贴图与残留配置扫描、推荐清单导出（TXT / Markdown / DOCX / PDF）。
- **日志与 AI**：读取 `Player.log` 并聚类错误；AI 日志诊断（OpenAI 兼容协议等），API Key 保存在系统凭据库。
- **工坊查询**：按工坊 ID 查询项目详情，解析 GitHub / GitLab / GitGud 仓库与蓝奏云链接。
- **旧版数据导入**：从原版数据目录单向、只读导入环境与模组数据，不会修改原版文件。

## 与原版的差异

以下功能尚未移植，或只完成了底层而没有接到界面：

- SteamCMD 下载、Steam 客户端订阅管理、工坊合集解析（SteamCMD 调用已有底层实现，未接界面）。
- Git 模组来源订阅与安装、zip 直链安装。
- 贴图优化的 DDS 生成与压缩（目前界面只做扫描）。
- AI 批量生成模组别名、翻译模式与外部翻译文件导入导出。
- 原版内置的工坊浏览器：改为原生查询界面加系统默认浏览器。
- GitHub 动态镜像节点目录与健康探测：“自动”模式只使用内置的 GH-Proxy，自定义镜像需要手动选择。
- Multiplayer Compatibility 适配包名表（需要下载并解析源码包）。
- 下载地址可以在 `settings.toml` 中修改，但界面上没有输入栏。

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
cargo run --release -p rimcrow-ui
```

编译产物为 `rust/target/release/rimcrow-ui`（Windows 为 `rimcrow-ui.exe`）。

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
│  ├─ rimcrow-services         搜索、游戏与日志、贴图、导出、网络、Steam
│  ├─ rimcrow-ai               AI 多协议网关、JSON 修复与诊断助手
│  └─ rimcrow-ui               GPUI 桌面程序
├─ *-rs/                       与原版逐项比对验证用的移植单元
├─ DECISIONS.md                架构决策记录
└─ RULES.md                    移植行为规则
```

原版的 Python 后端（`backend/`）与前端（`frontend/`）仍保留在仓库中，作为移植与比对的参考。

## License

MIT
