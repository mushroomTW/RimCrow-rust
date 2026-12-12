//! 跨平台標準資料目錄與 Portable 模式解析。

use crate::StorageError;
use directories::ProjectDirs;
use std::path::{Path, PathBuf};

/// 應用程式資料與設定路徑集合。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub is_portable: bool,
}

impl AppPaths {
    /// 偵測 Portable 模式或作業系統標準目錄（Windows / macOS / Linux）。
    pub fn resolve(portable_base: Option<&Path>) -> Result<Self, StorageError> {
        if let Some(base) = portable_base
            && (base.join("portable.flag").exists() || base.join("data").is_dir())
        {
            let data_dir = base.join("data");
            return Ok(Self {
                config_dir: data_dir.clone(),
                cache_dir: data_dir.join("cache"),
                data_dir,
                is_portable: true,
            });
        }

        let proj =
            ProjectDirs::from("io", "rimcrow", "RimCrow").ok_or(StorageError::NoStandardDirs)?;
        Ok(Self {
            config_dir: proj.config_dir().to_path_buf(),
            data_dir: proj.data_local_dir().to_path_buf(),
            cache_dir: proj.cache_dir().to_path_buf(),
            is_portable: false,
        })
    }

    pub fn settings_toml_path(&self) -> PathBuf {
        self.config_dir.join("settings.toml")
    }

    pub fn main_db_path(&self) -> PathBuf {
        self.data_dir.join("rimcrow_v2.db")
    }

    /// 社群規則庫，對齊原版 `RULES_DIR / "communityRules.json"`。
    pub fn community_rules_path(&self) -> PathBuf {
        self.data_dir.join("rules").join("communityRules.json")
    }

    /// 使用者規則檔，對齊原版 `RULES_DIR / "user_rules.json"`。
    pub fn user_rules_path(&self) -> PathBuf {
        self.data_dir.join("rules").join("user_rules.json")
    }

    /// 社群工坊資料庫，對齊原版 `DATA_DIR / "steamDB.json"`。
    pub fn community_workshop_db_path(&self) -> PathBuf {
        self.data_dir.join("steamDB.json")
    }

    /// 替代 Mod 資料庫，對齊原版 `DATA_DIR / "replacements.json.gz"`。
    pub fn community_instead_db_path(&self) -> PathBuf {
        self.data_dir.join("replacements.json.gz")
    }

    /// Multiplayer 官方相容表，對齊原版 `DATA_DIR / "multiplayerCompatibility.json"`。
    pub fn multiplayer_compatibility_path(&self) -> PathBuf {
        self.data_dir.join("multiplayerCompatibility.json")
    }

    /// MP Compat 適配包名快取，對齊原版 `DATA_DIR / "mpCompatPackageIds.json"`。
    pub fn mp_compat_package_ids_path(&self) -> PathBuf {
        self.data_dir.join("mpCompatPackageIds.json")
    }

    pub fn workshop_cache_db_path(&self) -> PathBuf {
        self.cache_dir.join("workshop_cache.db")
    }

    /// 預設模組庫目錄，對齊原版 `MODS_DIR`（`HOME_DIR / "mods"`）。
    pub fn default_library_mods_dir(&self) -> PathBuf {
        self.data_dir.join("mods")
    }

    /// 預設 SteamCMD 目錄，對齊原版 `TOOLS_DIR / "steamcmd"`。
    pub fn default_steamcmd_dir(&self) -> PathBuf {
        self.data_dir.join("tools").join("steamcmd")
    }
}
