# RimCrow（Rust 重寫版）

[简体中文](./README.md) | [English](./README_EN.md)

這是 [RimCrow](https://github.com/Inky-Feather/RimCrow) 的純 Rust + GPUI 重寫分支（`rust-rewrite`）。RimCrow 是給 **RimWorld** 用的桌面模組管理器；本分支把原版的 Python 後端與 Vue + pywebview 前端改寫成原生 Rust 桌面程式，不再依賴 Python、Node.js 或 WebView2。

> **開發中**：本分支尚未發佈正式版，功能與原版並未完全對等（見 [與原版的差異](#與原版的差異)）。日常使用請繼續使用原版的 [發佈版](https://github.com/Inky-Feather/RimCrow/releases)。

## 目前狀態

| 平台 | 狀態 |
| --- | --- |
| Windows | 主要開發與實機驗證平台。 |
| macOS | CI 編譯與測試通過，未做實機驗證。 |
| Linux | CI 編譯與測試通過，未做實機驗證；編譯需要額外的系統相依套件（見下文）。 |

與原版行為一致性的驗證方式：核心邏輯逐個單元移植，並與原版 v0.24.19 在相同輸入下逐項比對結果。已比對的部分包括模組內容分析、自動排序（實機 35 個模組的排序結果與原版一致）、分享碼、匯入檢查與工坊查表等。

## 已可在介面使用的功能

- **模組清單**：掃描本體、DLC、工坊與本機模組；啟用 / 停用、調整順序、暫時啟用、問題提示；儲存為 `ModsConfig.xml`。
- **模組類型分析**：與原版相同，依 `LoadFolders.xml`、版本資料夾和檔案內容判斷模組類型（組件、語言包、貼圖、音效、XML）與支援的語言。
- **自動排序**：經典 / 邊緣增強兩種策略，支援社群規則、使用者規則、依賴貼邊、語言包貼邊與寬泛語言包判定；排序設定會保存。
- **備份與分享**：載入順序備份輪替與還原、`RC-` 分享碼產生與匯入；匯入時產生匯入檢查報告（缺失、可訂閱、替代版本、其他版本）。
- **外部資料**：一鍵下載社群規則庫、社群工坊資料庫、替代 Mod 資料庫與 Multiplayer 相容表；下載後先驗證再取代，失敗時保留舊檔。支援 GitHub 鏡像（直連 / 自動 GH-Proxy / 自訂節點）。
- **多環境（Profile）**：自動偵測 RimWorld 與使用者資料路徑，新增、切換、刪除環境，啟動遊戲。
- **工具**：模組全文搜尋、貼圖與殘留設定掃描、推薦清單匯出（TXT / Markdown / DOCX / PDF）。
- **日誌與 AI**：讀取 `Player.log` 並將錯誤分群；AI 日誌診斷（OpenAI 相容協定等），API Key 存放在系統憑證庫。
- **工坊查詢**：依工坊 ID 查詢項目詳情，解析 GitHub / GitLab / GitGud 倉庫與藍奏雲連結。
- **舊版資料匯入**：從原版資料目錄單向、唯讀匯入環境與模組資料，不會修改原版檔案。

## 與原版的差異

以下功能尚未移植，或只完成了底層而沒有接到介面：

- SteamCMD 下載、Steam 用戶端訂閱管理、工坊合集解析（SteamCMD 呼叫已有底層實作，未接介面）。
- Git 模組來源訂閱與安裝、zip 直連安裝。
- 貼圖最佳化的 DDS 產生與壓縮（目前介面只做掃描）。
- AI 批次產生模組別名、翻譯模式與外部翻譯檔匯入匯出。
- 原版內建的工坊瀏覽器：改為原生查詢介面加系統預設瀏覽器。
- GitHub 動態鏡像節點目錄與健康探測：「自動」模式只使用內建的 GH-Proxy，自訂鏡像需要手動選擇。
- Multiplayer Compatibility 適配包名表（需要下載並解析原始碼包）。
- 下載網址可以在 `settings.toml` 中修改，但介面上沒有輸入欄。

## 從原始碼建置

### 前置需求

- Rust stable（2024 edition），附帶 `rustfmt` 與 `clippy`。
- Linux 需要安裝 GPUI 的系統相依套件，例如 Ubuntu：

  ```bash
  sudo apt-get install -y libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev libfontconfig1-dev pkg-config libsecret-1-dev
  ```

### 編譯與執行

Rust 工作區位於 `rust/` 目錄：

```bash
cd rust
cargo run --release -p rimcrow-ui
```

編譯產物為 `rust/target/release/rimcrow-ui`（Windows 為 `rimcrow-ui.exe`）。

### 檢查與測試

```bash
cd rust
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

CI（`.github/workflows/rust-ci.yml`）會在 Windows、macOS、Linux 上執行同樣的檢查。

## 資料位置

程式使用作業系統的標準目錄，不與原版共用資料：

| 內容 | Windows | macOS | Linux |
| --- | --- | --- | --- |
| 設定 `settings.toml` | `%APPDATA%\rimcrow\RimCrow\config` | `~/Library/Application Support/io.rimcrow.RimCrow` | `~/.config/rimcrow` |
| 資料庫、規則與外部資料 | `%LOCALAPPDATA%\rimcrow\RimCrow\data` | `~/Library/Application Support/io.rimcrow.RimCrow` | `~/.local/share/rimcrow` |
| 工坊快取庫 | `%LOCALAPPDATA%\rimcrow\RimCrow\cache` | `~/Library/Caches/io.rimcrow.RimCrow` | `~/.cache/rimcrow` |

- 主資料庫為 `rimcrow_v2.db`，社群規則在 `rules/communityRules.json`，使用者規則在 `rules/user_rules.json`。
- 從原版遷移：在設定頁的舊版匯入中填入原版的安裝目錄、`data` 目錄或 `mod_manager.db` 檔案路徑。

## 隱私與安全

- 本機的模組掃描、清單管理、排序與備份不需要連網。
- 使用 AI、Steam、GitHub、藍奏雲或下載外部資料時，請求會送到對應的第三方服務。
- AI API Key 存放在系統憑證庫（Windows 認證管理員、macOS 鑰匙圈、Linux Secret Service），不寫入 `settings.toml`。
- 分享日誌、設定或匯出檔前，請自行檢查是否包含本機路徑或其他個人資訊。

## 專案結構

```text
rust/
├─ crates/
│  ├─ rimcrow-core             核心領域模型與無狀態工具
│  ├─ rimcrow-platform         跨平台路徑偵測、憑證庫、資源回收筒、捷徑與程序監控
│  ├─ rimcrow-storage          SQLite 資料層、settings.toml 與外部資料匯入
│  ├─ rimcrow-legacy-import    原版資料單向唯讀匯入
│  ├─ rimcrow-engine           模組掃描、XML 解析、載入順序、分享碼、規則與自動排序
│  ├─ rimcrow-services         搜尋、遊戲與日誌、貼圖、匯出、網路、Steam
│  ├─ rimcrow-ai               AI 多協定閘道、JSON 修復與診斷助手
│  └─ rimcrow-ui               GPUI 桌面程式
├─ *-rs/                       與原版逐項比對驗證用的移植單元
├─ DECISIONS.md                架構決策紀錄
└─ RULES.md                    移植行為規則
```

原版的 Python 後端（`backend/`）與前端（`frontend/`）仍保留在倉庫中，作為移植與比對的參考。

## License

MIT
