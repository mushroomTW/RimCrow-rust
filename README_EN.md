# RimCrow (Rust rewrite)

[简体中文](./README.md) | [繁體中文](./README_ZH-TW.md)

This is the pure Rust + GPUI rewrite branch (`rust-rewrite`) of [RimCrow](https://github.com/Inky-Feather/RimCrow). RimCrow is a desktop mod manager for **RimWorld**. This branch rewrites the original Python backend and Vue + pywebview frontend as a native Rust desktop program, with no dependency on Python, Node.js or WebView2.

> **Work in progress**: this branch has no official release yet, and a few features differ from the original (see [Differences from the original](#differences-from-the-original)). For everyday use, keep using the original's [releases](https://github.com/Inky-Feather/RimCrow/releases).

## Current status

| Platform | Status |
| --- | --- |
| Windows | Main development and hands-on verification platform. |
| macOS | Builds and tests pass in CI; not verified on real hardware. |
| Linux | Builds and tests pass in CI; not verified on real hardware. Building needs extra system packages (see below). |

How parity with the original is verified: core logic is ported unit by unit and compared item by item against the original v0.24.19 on the same inputs. Compared areas include mod content analysis, auto-sort (the sort result for a real 35-mod list matches the original), share codes, import checks and Workshop lookups.

## Features available in the UI

- **Mod list**: scan the base game, DLC, Workshop and local mods; enable / disable, reorder, temporarily enable, issue hints; save as `ModsConfig.xml`.
- **Mod library deployment**: mods in the library are deployed into the game `Mods` folder as `_Link_` directory links (junctions on Windows), with the same priority as the original (DLC > local > library > Workshop).
- **Mod type analysis**: like the original, mod type (assembly, language pack, texture, sound, XML) and supported languages are determined from `LoadFolders.xml`, version folders and file contents.
- **Auto-sort**: Classic and Edge-enhanced strategies, with community rules, user rules, dependency adjacency, language-pack adjacency and wide language-pack detection; sort settings are saved.
- **Backups and sharing**: load-order backup rotation and restore, `RC-` share code generation and import; importing produces an import check report (missing, subscribable, replacement version, other version).
- **Workshop and downloads**: look up item details by Workshop ID, parse Workshop collections; SteamCMD downloads (installed automatically on first use); Steam client subscribe, unsubscribe and re-download; Git repository (source or Release) subscriptions, direct zip install and one-click update.
- **External data**: one-click download of the community rules database, community Workshop database, replacement-mod database, Multiplayer compatibility table and MP Compat patch cache; downloads are validated before replacing the old file, which is kept if anything fails. Download URLs can be changed in the UI.
- **GitHub mirrors**: direct / auto / custom nodes; refresh the dynamic mirror catalog (ghproxy-next, HiWiki) and probe node health, with auto mode using healthy dynamic nodes; custom nodes can be probed for the resource types they support.
- **Multiplayer compatibility**: with "Multiplayer compatibility check" turned on and Multiplayer installed, the details panel shows the official compatibility status and whether MP Compat can patch the mod.
- **Multiple environments (Profiles)**: auto-detect RimWorld and user data paths; add, switch and delete environments; launch the game.
- **Tools**: full-text mod search, texture and leftover-config scans, DDS / ZSTD texture generation with todds and cleanup of generated files, recommendation list export (TXT / Markdown / DOCX / PDF).
- **Logs and AI**: read `Player.log` and group errors; AI log diagnosis (OpenAI-compatible protocols and others); AI batch generation of mod aliases and notes; AI translation of mod names and descriptions. The API key is stored in the system credential store.
- **UI translation**: export / import UI translation workfiles (same format as the original); translations are saved as `data/locales/<language>.json` and override the built-in text.
- **Legacy data import**: one-way, read-only import of environments and mod data from the original's data directory; the original's files are never modified.

## Differences from the original

- The original's built-in Workshop browser: replaced by a native lookup UI plus the system default browser.
- The original's translation mode (click text in the UI to edit it, AI one-click completion of UI translations) is not ported; this branch only offers workfile export and import, and the file always lives at `data/locales/rimcrow-locale-<language>.work.json`.
- The dynamic mirror catalog does not keep 7-day per-source snapshots and has no node cooldown after a failed download; if both sources fail to fetch, the previous node list is kept.
- These flows were not run end to end during development: todds download and texture conversion, and Steam client subscribe / unsubscribe / re-download (only the read-only subscribed list was verified). Back up before using them.

## Building from source

### Prerequisites

- Rust stable (2024 edition) with `rustfmt` and `clippy`.
- Linux needs GPUI's system packages, for example on Ubuntu:

  ```bash
  sudo apt-get install -y libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev libfontconfig1-dev pkg-config libsecret-1-dev
  ```

### Build and run

The Rust workspace is in the `rust/` directory:

```bash
cd rust
cargo build --release --workspace
cargo run --release -p rimcrow-ui
```

The binary is `rust/target/release/rimcrow-ui` (`rimcrow-ui.exe` on Windows). Steam subscriptions also need `rimcrow-steam-worker` and `steam_api64.dll` (Windows) in the same folder; `cargo build --workspace` builds and copies them, while `cargo run -p rimcrow-ui` alone does not build the worker.

### Checks and tests

```bash
cd rust
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

CI (`.github/workflows/rust-ci.yml`) runs the same checks on Windows, macOS and Linux.

## Data locations

The program uses the operating system's standard directories and does not share data with the original:

| Content | Windows | macOS | Linux |
| --- | --- | --- | --- |
| Settings `settings.toml` | `%APPDATA%\rimcrow\RimCrow\config` | `~/Library/Application Support/io.rimcrow.RimCrow` | `~/.config/rimcrow` |
| Database, rules and external data | `%LOCALAPPDATA%\rimcrow\RimCrow\data` | `~/Library/Application Support/io.rimcrow.RimCrow` | `~/.local/share/rimcrow` |
| Workshop cache database | `%LOCALAPPDATA%\rimcrow\RimCrow\cache` | `~/Library/Caches/io.rimcrow.RimCrow` | `~/.cache/rimcrow` |

- The main database is `rimcrow_v2.db`; community rules are in `rules/communityRules.json` and user rules in `rules/user_rules.json`.
- Unless set in the environment, the mod library defaults to `data/mods`, SteamCMD installs to `data/tools/steamcmd`, and todds lives in `data/tools`.
- UI translation overrides are in `data/locales`; Multiplayer data is `multiplayerCompatibility.json` and `mpCompatPackageIds.json`; the dynamic mirror catalog is cached in `cache/github_mirror_catalog.json`.
- Migrating from the original: in the legacy import on the settings page, enter the original's install directory, its `data` directory or the path to `mod_manager.db`.

## Privacy and security

- Local mod scanning, list management, sorting and backups need no network access.
- Using AI, Steam, GitHub, Lanzou or external data downloads sends requests to those third-party services.
- The AI API key is stored in the system credential store (Windows Credential Manager, macOS Keychain, Linux Secret Service), not in `settings.toml`.
- Before sharing logs, settings or exported files, check them yourself for local paths or other personal information.

## Project structure

```text
rust/
├─ crates/
│  ├─ rimcrow-core             Core domain models and stateless utilities
│  ├─ rimcrow-platform         Cross-platform path detection, credential store, recycle bin, shortcuts and process monitoring
│  ├─ rimcrow-storage          SQLite data layer, settings.toml and external data import
│  ├─ rimcrow-legacy-import    One-way, read-only import of the original's data
│  ├─ rimcrow-engine           Mod scanning, XML parsing, load order, share codes, rules and auto-sort
│  ├─ rimcrow-services         Search, game and logs, textures, export, network and mirrors, Steam / SteamCMD, Git install, Multiplayer compatibility
│  ├─ rimcrow-steam-worker     Steamworks helper (subscribe / unsubscribe / download); the main program never loads steam_api
│  ├─ rimcrow-ai               Multi-protocol AI gateway, JSON repair, diagnosis assistant, alias and translation tasks
│  └─ rimcrow-ui               GPUI desktop program
├─ *-rs/                       Ported units used for item-by-item comparison with the original
├─ DECISIONS.md                Architecture decision records
└─ RULES.md                    Porting behavior rules
```

The original's Python backend (`backend/`) and frontend (`frontend/`) remain in the repository as the reference for porting and comparison.

## License

MIT
