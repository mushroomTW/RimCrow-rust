# RimCrow（Rust 重寫版）

[简体中文](./README.md) | [English](./README_EN.md)

這是 [RimCrow](https://github.com/Inky-Feather/RimCrow) 的純 Rust + GPUI 重寫分支（`rust-rewrite`）。RimCrow 是給 **RimWorld** 用的桌面模組管理器；本分支把原版的 Python 後端與 Vue + pywebview 前端改寫成原生 Rust 桌面程式，不再依賴 Python、Node.js 或 WebView2。

> **由 AI 完成**：本分支的 Rust 重寫由 AI（Claude）使用 [rust-anything](https://github.com/erkamyaman/rust-anything) 逐一移植、比對原版行為後完成並提交。

> **開發中**：本分支尚未發佈正式版，少數功能與原版不同（見 [與原版的差異](#與原版的差異)）。日常使用請繼續使用原版的 [發佈版](https://github.com/Inky-Feather/RimCrow/releases)。

## 目前狀態

| 平台 | 狀態 |
| --- | --- |
| Windows | 主要開發與實機驗證平台。 |
| macOS | CI 編譯與測試通過，未做實機驗證。 |
| Linux | CI 編譯與測試通過，未做實機驗證；編譯需要額外的系統相依套件（見下文）。 |

與原版行為一致性的驗證方式：核心邏輯逐個單元移植，並與原版 v0.24.19 在相同輸入下逐項比對結果。已比對的部分包括模組內容分析、自動排序（實機 35 個模組的排序結果與原版一致）、分享碼、匯入檢查與工坊查表等。

## 已可在介面使用的功能

- **模組清單**：掃描本體、DLC、工坊與本機模組；啟用 / 停用、調整順序、暫時啟用、問題提示；儲存為 `ModsConfig.xml`。
- **模組庫部署**：模組庫中的模組以 `_Link_` 目錄連結（Windows 為 junction）部署到遊戲 `Mods` 目錄，優先順序與原版相同（DLC > 本機 > 模組庫 > 工坊）。
- **模組類型分析**：與原版相同，依 `LoadFolders.xml`、版本資料夾和檔案內容判斷模組類型（組件、語言包、貼圖、音效、XML）與支援的語言。
- **自動排序**：經典 / 邊緣增強兩種策略，支援社群規則、使用者規則、依賴貼邊、語言包貼邊與寬泛語言包判定；排序設定會保存。
- **備份與分享**：載入順序備份輪替與還原、`RC-` 分享碼產生與匯入；匯入時產生匯入檢查報告（缺失、可訂閱、替代版本、其他版本）。
- **工坊與下載**：依工坊 ID 查詢項目詳情、解析工坊合集；SteamCMD 下載（首次使用自動安裝）；Steam 用戶端訂閱、取消訂閱與重新下載；Git 倉庫（原始碼或 Release）訂閱、zip 直連安裝與一鍵更新。
- **外部資料**：一鍵下載社群規則庫、社群工坊資料庫、替代 Mod 資料庫、Multiplayer 相容表與 MP Compat 適配快取；下載後先驗證再取代，失敗時保留舊檔。下載網址可在介面修改。
- **GitHub 鏡像**：直連 / 自動 / 自訂節點；可刷新動態鏡像目錄（ghproxy-next、HiWiki）並探測節點健康，自動模式會使用健康的動態節點，也可單獨選用某個動態節點；各來源保留 7 天內的快照，節點下載失敗後冷卻 10 分鐘；自訂節點可一鍵探測支援的資源類型。
- **Multiplayer 聯機相容**：開啟「聯機相容性檢查」且已安裝 Multiplayer 時，詳情面板顯示官方相容表狀態與 MP Compat 是否可修正；模組清單可搜尋相容狀態或「可修正」，並可依聯機相容排序。
- **多環境（Profile）**：自動偵測 RimWorld 與使用者資料路徑，新增、切換、刪除環境，啟動遊戲。
- **工具**：模組全文搜尋、殘留設定掃描、推薦清單匯出（TXT / Markdown / DOCX / PDF）。
- **貼圖最佳化**：以 todds 產生 DDS / ZSTD 貼圖與清除產物；縮放階梯（20%–80%，依原圖尺寸挑選可整除且不低於最短邊下限的比例）、三種處理模式、模組與單一檔案排除清單、唯讀分析（待處理數與顯存估計）、失敗項目以小批次再逐張重試、最近 3 筆結果紀錄。
- **日誌與 AI**：讀取 `Player.log` 並將錯誤分群；AI 日誌診斷（OpenAI 相容協定等）；AI 批次產生模組別名與備註、翻譯模組名稱與簡介；別名與備註也可在詳情面板手動編輯，模組清單以別名顯示。API Key 存放在系統憑證庫。
- **介面翻譯**：「設定 → 介面翻譯管理」可逐條修改或重設介面文字、開啟翻譯模式記錄畫面上出現過的文字、AI 一鍵補齊未翻譯項目，並以檔案對話框匯出 / 匯入翻譯工作檔（格式與原版相同）；譯文存成 `data/locales/<語言>.json` 覆寫內建文字。
- **舊版資料匯入**：從原版資料目錄單向、唯讀匯入環境與模組資料，不會修改原版檔案。

## 與原版的差異

- 原版內建的工坊瀏覽器：改為原生查詢介面加系統預設瀏覽器。
- 翻譯模式不能在介面上直接點選文字修改：改為開啟翻譯模式後記錄畫面上出現過的文字，再到翻譯管理面板篩選修改。目前介面大部分文字仍直接寫在程式裡，只有經過語言鍵的文字能被翻譯與記錄。
- 貼圖分析只提供各模組的數量、大小、待處理、縮放數與顯存估計，沒有原版的縮放比例明細與孤立輸出統計；PNG 只讀檔頭判斷尺寸與 Alpha。
- 以下流程在開發中沒有實際跑完整：todds 下載與貼圖轉檔、Steam 用戶端訂閱 / 取消訂閱 / 重新下載（只驗證過唯讀的已訂閱清單）、AI 呼叫（別名、翻譯、補齊介面翻譯）。使用前請先備份。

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
cargo build --release --workspace
cargo run --release -p rimcrow-ui
```

編譯產物為 `rust/target/release/rimcrow-ui`（Windows 為 `rimcrow-ui.exe`）。Steam 訂閱功能另外需要同目錄下的 `rimcrow-steam-worker` 與 `steam_api64.dll`（Windows），`cargo build --workspace` 會一併產生並複製；只執行 `cargo run -p rimcrow-ui` 不會建置它。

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
- 未在環境中指定時，模組庫預設為 `data/mods`，SteamCMD 預設安裝到 `data/tools/steamcmd`，todds 在 `data/tools`。
- 介面翻譯覆寫在 `data/locales`，Multiplayer 資料為 `multiplayerCompatibility.json` 與 `mpCompatPackageIds.json`，動態鏡像目錄快取在 `cache/github_mirror_catalog.json`，貼圖排除清單為 `texture_opt_exclusions.json`，貼圖結果紀錄在 `logs/texture-opt/results`。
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
│  ├─ rimcrow-services         搜尋、遊戲與日誌、貼圖、匯出、網路與鏡像、Steam / SteamCMD、Git 安裝、Multiplayer 相容
│  ├─ rimcrow-steam-worker     Steamworks 輔助程式（訂閱 / 取消訂閱 / 下載），主程式不直接載入 steam_api
│  ├─ rimcrow-ai               AI 多協定閘道、JSON 修復、診斷助手、別名與翻譯任務
│  └─ rimcrow-ui               GPUI 桌面程式
├─ *-rs/                       與原版逐項比對驗證用的移植單元
├─ DECISIONS.md                架構決策紀錄
└─ RULES.md                    移植行為規則
```

原版的 Python 後端（`backend/`）與前端（`frontend/`）仍保留在倉庫中，作為移植與比對的參考。

## License

MIT
