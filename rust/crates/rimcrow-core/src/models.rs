//! RimCrow 核心領域資料結構（對齊 `rust/GLOSSARY.md` 與 `ADR-004`）。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 正規化後的 RimWorld Mod 唯一識別碼（全小寫）。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PackageId(pub String);

impl PackageId {
    /// 建立正規化小寫 `PackageId`。
    pub fn new(raw: impl AsRef<str>) -> Self {
        Self(raw.as_ref().trim().to_ascii_lowercase())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// 載入順序層解析後的包名 Token 資訊。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageTokenInfo {
    pub raw_token: String,
    pub normalized_token: String,
    pub canonical_package_id: String,
    /// 來源偏好：`"any"` | `"steam"` | `"local"`。
    pub source_preference: String,
}

/// 實體 Mod 資產存在狀態。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ModAssetState {
    #[default]
    Present,
    Missing,
    Deleted,
}

impl ModAssetState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Present => "present",
            Self::Missing => "missing",
            Self::Deleted => "deleted",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "missing" => Self::Missing,
            "deleted" => Self::Deleted,
            _ => Self::Present,
        }
    }
}

/// RimWorld 多環境設定檔。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameProfile {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub game_version: Option<String>,
    pub game_install_path: String,
    pub user_data_path: String,
    pub run_commands: Vec<String>,
    pub prefer_steam_launch: bool,
    pub use_workshop_mods: bool,
    pub use_self_mods: bool,
    pub is_steam: bool,
    pub inactive_mods_order: Vec<String>,
    pub temp_mods_order: Vec<String>,
    pub last_played_time: i64,
    pub created_time: i64,
}

/// Mod 依賴或排序關係項目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ModRelationEntry {
    pub package_id: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub workshop_url: Option<String>,
    #[serde(default)]
    pub download_url: Option<String>,
    #[serde(default)]
    pub version_requirement: Vec<String>,
    #[serde(default)]
    pub alternatives: Vec<String>,
    #[serde(default)]
    pub is_force: bool,
}

/// 從磁碟掃描到的實體 Mod 資產。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModAsset {
    pub path_hash: String,
    pub package_id: String,
    pub package_id_raw: Option<String>,
    pub workshop_id: Option<String>,
    pub name: String,
    pub authors: Vec<String>,
    pub version: Option<String>,
    pub description: Option<String>,
    pub descriptions_by_version: BTreeMap<String, String>,
    pub path: String,
    pub url: Option<String>,
    pub source: String,
    pub store: String,
    pub state: ModAssetState,
    pub icon_path: Option<String>,
    pub preview_path: Option<String>,
    pub gallery_paths: Vec<String>,
    pub supported_versions: Vec<String>,
    pub supported_languages: Vec<String>,
    pub file_stats: serde_json::Value,
    pub mod_type: String,
    pub dependencies_mods: Vec<ModRelationEntry>,
    pub load_after_mods: Vec<ModRelationEntry>,
    pub load_before_mods: Vec<ModRelationEntry>,
    pub incompatible_mods: Vec<ModRelationEntry>,
    pub save_breaking: Option<bool>,
    pub mod_update_time: i64,
    pub file_create_time: i64,
    pub file_modify_time: i64,
    pub last_active_time: i64,
    pub last_moved_time: i64,
    pub last_seen_at: i64,
    pub last_scanned_at: i64,
    pub file_size: i64,
    pub shadow_paths: Vec<String>,
    pub disabled: bool,
}

/// 使用者對 Mod 的自訂中繼資料。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ModUserMeta {
    pub mod_id: String,
    pub alias_name: Option<String>,
    pub notes: Option<String>,
    pub tags: Vec<String>,
    pub sign_color: Option<String>,
    pub user_mod_type: Option<String>,
    pub interlock_id: Option<String>,
    pub ignored_issues: Vec<String>,
}

/// 連動 Mod 鎖定群組。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModInterlock {
    pub id: String,
    pub chain: Vec<String>,
}

/// 使用者自訂分組。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModGroup {
    pub group_id: String,
    pub name: String,
    pub color: String,
    pub sort_index: i32,
    pub is_expanded: bool,
    pub mod_ids: Vec<String>,
}

/// GitHub / GitLab / GitGud 遠端來源追蹤記錄。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteSource {
    pub repo_url: String,
    pub provider: String,
    pub host: String,
    pub owner: String,
    pub repo_name: String,
    pub install_type: String,
    pub target_branch: String,
    pub installed_version: Option<String>,
    pub local_folder: Option<String>,
    pub install_options: serde_json::Value,
    pub installed_info: serde_json::Value,
    pub online_info_cache: serde_json::Value,
    pub last_sync_time: i64,
}

/// 遠端來源操作時間線記錄。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteTimelineEntry {
    pub repo_url: String,
    pub time: i64,
    pub action: String,
    pub message: String,
}

/// 使用者訂閱或收藏的工坊合集。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubscribedCollection {
    pub id: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub preview_url: Option<String>,
    pub total: i32,
    pub time_updated: i64,
    pub created_time: i64,
    pub last_sync_time: i64,
    pub children: Vec<serde_json::Value>,
}
