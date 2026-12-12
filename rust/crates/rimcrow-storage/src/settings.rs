//! 強型別 `settings.toml` 設定結構與原子寫入。

use crate::StorageError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// 應用程式頂層設定（敏感憑證僅存識別鍵，實際密文置於系統 Keyring）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AppSettings {
    pub general: GeneralSettings,
    pub network: NetworkSettings,
    pub ai: AiSettings,
    pub theme: ThemeSettings,
    pub keybindings: KeybindingOverrides,
    pub window: WindowState,
    pub sort: SortSettings,
    pub external_data: ExternalDataSettings,
    pub texture: TextureSettings,
}

/// 貼圖最佳化設定；鍵名與預設值對齊原版 `TextureOptimizationManager._merge_options`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextureSettings {
    /// `scaled_only_overwrite`、`all_overwrite` 或 `all_skip_existing`。
    pub process_mode: String,
    /// 縮放百分比（20/25/40/50/60/75/80）；100 表示不縮放（原版 `scale_factor` 0.5）。
    pub scale_percent: u8,
    /// 縮放後最短邊下限（原版 `max_size`）。
    pub min_output_size: u32,
    pub generate_mipmaps: bool,
    pub skip_small_textures: bool,
    pub min_dimension: u32,
    pub max_source_dimension: u32,
}

impl Default for TextureSettings {
    fn default() -> Self {
        Self {
            process_mode: "scaled_only_overwrite".into(),
            scale_percent: 50,
            min_output_size: 128,
            generate_mipmaps: true,
            skip_small_textures: true,
            min_dimension: 128,
            max_source_dimension: 2048,
        }
    }
}

/// 外部資料下載設定；網址與鏡像鍵名、預設值對齊原版 settings.py。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExternalDataSettings {
    pub community_rules_url: String,
    pub community_workshop_db_url: String,
    pub community_instead_db_url: String,
    pub multiplayer_compatibility_url: String,
    /// MP Compat 原始碼 ZIP（用來擷取可修正的模組包名）。
    pub mp_compat_package_ids_url: String,
    /// 是否顯示 Multiplayer 聯機相容性（原版 `enable_multiplayer_compatibility_check`）。
    pub enable_multiplayer_compatibility_check: bool,
    /// `direct`、`auto` 或鏡像節點 ID。
    pub github_mirror_id: String,
    /// 使用者自訂 GitHub 鏡像節點。
    pub github_mirrors: Vec<GithubMirrorSetting>,
    /// 是否在自動選擇時使用動態鏡像目錄（原版 `github_dynamic_mirrors_enabled`）。
    pub github_dynamic_mirrors_enabled: bool,
}

impl Default for ExternalDataSettings {
    fn default() -> Self {
        Self {
            community_rules_url:
                "https://github.com/RimSort/Community-Rules-Database/blob/main/communityRules.json"
                    .into(),
            community_workshop_db_url:
                "https://github.com/RimSort/Steam-Workshop-Database/blob/main/steamDB.json".into(),
            community_instead_db_url:
                "https://github.com/emipa606/UseThisInstead/blob/main/replacements.json.gz".into(),
            multiplayer_compatibility_url:
                "https://bot.rimworldmultiplayer.com/mod-compatibility?version=1.1&format=metadata"
                    .into(),
            mp_compat_package_ids_url:
                "https://github.com/rwmt/Multiplayer-Compatibility/archive/refs/heads/master.zip"
                    .into(),
            enable_multiplayer_compatibility_check: false,
            github_mirror_id: "direct".into(),
            github_mirrors: Vec::new(),
            github_dynamic_mirrors_enabled: false,
        }
    }
}

/// 自訂 GitHub 鏡像節點；`url_template` 需含一個 `{url}`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubMirrorSetting {
    pub id: String,
    #[serde(default)]
    pub label: String,
    pub url_template: String,
    /// `full_url`、`github_host_path` 或 `github_path`。
    #[serde(default = "default_mirror_url_mode")]
    pub url_mode: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_mirror_url_mode() -> String {
    "full_url".into()
}

fn default_true() -> bool {
    true
}

/// 自動排序設定；鍵名與預設值對齊原版 settings.py。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SortSettings {
    /// `classic_sort_logic` 或 `edge_enhanced_sort_logic`。
    pub auto_sort_strategy: String,
    pub regular_mods_follow_dependencies: bool,
    pub language_packs_follow_targets: bool,
    pub wide_language_pack_detection: bool,
}

impl Default for SortSettings {
    fn default() -> Self {
        Self {
            auto_sort_strategy: "edge_enhanced_sort_logic".to_string(),
            regular_mods_follow_dependencies: false,
            language_packs_follow_targets: false,
            wide_language_pack_detection: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralSettings {
    pub language: String,
    pub active_profile_id: Option<String>,
    pub steam_root: String,
    pub steamcmd_dir: String,
    pub library_mods_dir: String,
    pub debug_mode: bool,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            language: "zh-CN".to_string(),
            active_profile_id: None,
            steam_root: String::new(),
            steamcmd_dir: String::new(),
            library_mods_dir: String::new(),
            debug_mode: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkSettings {
    pub proxy_mode: String,
    pub proxy_url: String,
    pub use_proxy_on_ai: bool,
    pub github_mirror_mode: String,
    pub github_mirror_url: String,
    pub hosts_enabled: bool,
}

impl Default for NetworkSettings {
    fn default() -> Self {
        Self {
            proxy_mode: "system".to_string(),
            proxy_url: String::new(),
            use_proxy_on_ai: false,
            github_mirror_mode: "auto".to_string(),
            github_mirror_url: String::new(),
            hosts_enabled: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettings {
    pub provider: String,
    pub base_url: String,
    pub model: String,
    pub endpoint_mode: String,
    pub temperature: Option<f64>,
    pub max_output_tokens: Option<u32>,
    pub api_key_ref: String,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            provider: "openai_compatible".to_string(),
            base_url: "https://api.openai.com/v1".to_string(),
            model: String::new(),
            endpoint_mode: "auto".to_string(),
            temperature: None,
            max_output_tokens: None,
            api_key_ref: "rimcrow.ai.default".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeSettings {
    pub theme_id: String,
    pub mode: String,
    pub font_family: String,
}

impl Default for ThemeSettings {
    fn default() -> Self {
        Self {
            theme_id: "default".to_string(),
            mode: "dark".to_string(),
            font_family: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct KeybindingOverrides {
    pub bindings: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowState {
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            x: None,
            y: None,
            width: 1280.0,
            height: 800.0,
            maximized: false,
        }
    }
}

/// 讀取 `settings.toml`；若檔案不存在則回傳預設值。
pub fn load_settings(path: &Path) -> Result<AppSettings, StorageError> {
    if !path.exists() {
        return Ok(AppSettings::default());
    }
    let content = fs::read_to_string(path)?;
    Ok(toml::from_str(&content)?)
}

/// 以暫存檔寫入後原子替換，避免寫入中斷損毀設定檔。
pub fn save_settings_atomic(path: &Path, settings: &AppSettings) -> Result<(), StorageError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let serialized = toml::to_string_pretty(settings)?;
    let tmp_path = path.with_extension("toml.tmp");
    fs::write(&tmp_path, serialized)?;
    fs::rename(&tmp_path, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn settings_toml_roundtrip() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let mut s = AppSettings::default();
        s.general.language = "zh-TW".into();
        s.window.maximized = true;
        s.keybindings
            .bindings
            .insert("app.sort".into(), "ctrl-s".into());

        save_settings_atomic(&path, &s).unwrap();
        let loaded = load_settings(&path).unwrap();
        assert_eq!(loaded, s);
    }
}
