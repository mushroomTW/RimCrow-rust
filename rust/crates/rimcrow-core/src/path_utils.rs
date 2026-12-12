//! 跨平台路徑正規化、RimWorld 安裝佈局與 Steam 路徑定位（對齊 `backend/paths/`）。

use crate::py_path::{
    abspath, expanduser, expandvars, is_sep, normpath_for, nt_normpath, posix_normpath,
};
use crate::py_text::py_strip;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// 目標作業系統類型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetOs {
    Windows,
    Macos,
    Linux,
    Other,
}

impl TargetOs {
    pub fn current() -> Self {
        if cfg!(target_os = "windows") {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::Macos
        } else if cfg!(target_os = "linux") {
            Self::Linux
        } else {
            Self::Other
        }
    }

    pub fn from_system_name(name: Option<&str>) -> Self {
        match name.map(str::trim).unwrap_or("") {
            "Windows" => Self::Windows,
            "Darwin" => Self::Macos,
            "Linux" => Self::Linux,
            "" => Self::current(),
            _ => Self::Other,
        }
    }
}

/// RimWorld 安裝目錄結構描述（對齊 `RimWorldLayout`）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RimWorldLayout {
    pub install_root: String,
    pub app_bundle_path: String,
    pub executable_path: String,
    pub local_mods_root: String,
    pub official_data_root: String,
    pub core_root: String,
    pub resource_data_root: String,
    pub layout_kind: String,
}

/// `windows_mode` 為 `None` 時依執行平台判斷（對應原版 `system_name=None`）。
fn is_windows_mode(windows_mode: Option<bool>) -> bool {
    windows_mode.unwrap_or(cfg!(windows))
}

/// 依指定系統計算路徑比較鍵：先 `normpath`，Windows 再轉小寫（對齊 `path_key`）。
pub fn path_key(path: &str, windows_mode: Option<bool>) -> String {
    let value = py_strip(path);
    if value.is_empty() {
        return String::new();
    }
    let is_win = is_windows_mode(windows_mode);
    let normalized = normpath_for(is_win, value);
    if is_win {
        normalized.to_lowercase()
    } else {
        normalized
    }
}

/// 依插入順序去除重複路徑，回傳 `normpath` 後的值（對齊 `unique_paths`）。
pub fn unique_paths(paths: &[String], windows_mode: Option<bool>) -> Vec<String> {
    let is_win = is_windows_mode(windows_mode);
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for raw in paths {
        let value = py_strip(raw);
        if value.is_empty() {
            continue;
        }
        let normalized = normpath_for(is_win, value);
        if seen.insert(path_key(&normalized, windows_mode)) {
            out.push(normalized);
        }
    }
    out
}

/// 展開 `~` 與環境變數並正規化為儲存用路徑（對齊 `normalize_path_for_storage`）。
///
/// 以磁碟代號開頭者一律用 Windows 規則；Windows 或未指定系統時轉為絕對路徑
/// （相對路徑接上目前工作目錄）。
pub fn normalize_path_for_storage(path: &str, windows_mode: Option<bool>) -> String {
    let raw = py_strip(path).trim_matches('"');
    if raw.is_empty() {
        return String::new();
    }
    let expanded = expandvars(&expanduser(raw));
    let mut chars = expanded.chars();
    if chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.next() == Some(':')
        && chars.next().is_some_and(is_sep)
    {
        return nt_normpath(&expanded);
    }
    if windows_mode != Some(false) {
        return normpath_for(cfg!(windows), &abspath(&expanded));
    }
    posix_normpath(&expanded)
}

/// 儲存用路徑的比較鍵（對齊 `normalize_path_for_compare`）。
pub fn normalize_path_for_compare(path: &str, windows_mode: Option<bool>) -> String {
    let normalized = normalize_path_for_storage(path, windows_mode);
    if normalized.is_empty() {
        return String::new();
    }
    path_key(&normalized, windows_mode)
}

/// 比較兩個路徑是否指向同一位置（對齊 `same_path`）。
pub fn same_path(left: &str, right: &str, windows_mode: Option<bool>) -> bool {
    let l = normalize_path_for_compare(left, windows_mode);
    let r = normalize_path_for_compare(right, windows_mode);
    !l.is_empty() && !r.is_empty() && l == r
}

/// 若 `base` 非空則串接子路徑，否則回傳空字串。
pub fn join_if_base(base: &str, parts: &[&str]) -> String {
    let trimmed = base.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut buf = Path::new(trimmed).to_path_buf();
    for p in parts {
        buf.push(p);
    }
    buf.to_string_lossy().into_owned()
}

fn has_app_extension(p: &Path) -> bool {
    p.extension()
        .is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case("app"))
}

/// 從執行檔或安裝路徑向上尋找 `.app` Bundle。
pub fn find_app_bundle_path(executable_or_install_path: &str) -> String {
    let trimmed = executable_or_install_path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    for candidate in Path::new(trimmed).ancestors() {
        if has_app_extension(candidate) {
            return candidate.to_string_lossy().into_owned();
        }
    }
    String::new()
}

/// 偵測 RimWorld 主執行檔（相容 1.7 `RimWorld.exe` 與舊版名稱）。
pub fn detect_rimworld_executable(install_path: &str, os: TargetOs) -> String {
    let order: &[(TargetOs, &[&str])] = &[
        (
            TargetOs::Windows,
            &["RimWorld.exe", "RimWorldWin64.exe", "RimWorldWin.exe"],
        ),
        (TargetOs::Macos, &["RimWorldMac.app", "RimWorldMac"]),
        (
            TargetOs::Linux,
            &["RimWorldLinux", "RimWorldLinux.x86_64", "start_RimWorld.sh"],
        ),
    ];

    let mut candidates = Vec::new();
    for (target, list) in order {
        if *target == os {
            candidates.extend_from_slice(list);
        }
    }
    for (target, list) in order {
        if *target != os {
            candidates.extend_from_slice(list);
        }
    }

    let base = Path::new(install_path);
    for exe in candidates {
        let target = base.join(exe);
        if (exe.ends_with(".app") && target.exists()) || target.is_file() {
            return target.to_string_lossy().into_owned();
        }
    }
    String::new()
}

/// 依 Steam 根目錄解析 Steam 主程式路徑。
pub fn resolve_steam_executable_path(steam_root: &str, os: TargetOs) -> String {
    let root = steam_root.trim();
    if root.is_empty() {
        return String::new();
    }
    let base = Path::new(root);
    match os {
        TargetOs::Windows => {
            let c = base.join("steam.exe");
            if c.exists() {
                c.to_string_lossy().into_owned()
            } else {
                String::new()
            }
        }
        TargetOs::Macos => {
            let c = base
                .join("Steam.app")
                .join("Contents")
                .join("MacOS")
                .join("steam_osx");
            if c.exists() {
                c.to_string_lossy().into_owned()
            } else {
                String::new()
            }
        }
        _ => {
            for name in ["steam.sh", "steam"] {
                let c = base.join(name);
                if c.exists() {
                    return c.to_string_lossy().into_owned();
                }
            }
            String::new()
        }
    }
}

/// 若使用者選到 `steam.exe` / `Steam.app` / `steam.sh`，向上正規化為 Steam 根目錄。
pub fn normalize_steam_root(path: &str, os: TargetOs) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let p = Path::new(trimmed);
    let file_name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
    match os {
        TargetOs::Macos => {
            if file_name == "steam_osx"
                && p.parent()
                    .and_then(|x| x.file_name())
                    .and_then(|n| n.to_str())
                    == Some("MacOS")
                && let Some(bundle) = p.ancestors().nth(3)
                && bundle.file_name().and_then(|n| n.to_str()) == Some("Steam.app")
            {
                return bundle.parent().unwrap_or(p).to_string_lossy().into_owned();
            }
            if file_name == "Steam.app" {
                return p.parent().unwrap_or(p).to_string_lossy().into_owned();
            }
        }
        TargetOs::Windows => {
            // 同原版 PureWindowsPath：不論執行平台，`\` 與 `/` 都是分隔符
            if let Some(cut) = trimmed.rfind(['\\', '/'])
                && trimmed[cut + 1..].eq_ignore_ascii_case("steam.exe")
            {
                return trimmed[..cut].to_string();
            }
        }
        _ => {
            if file_name == "steam.sh" || file_name == "steam" {
                return p.parent().unwrap_or(p).to_string_lossy().into_owned();
            }
        }
    }
    trimmed.to_string()
}

/// 管理器建立的目錄連結統一前綴（同原版 `FileManager.LINK_PREFIX`）。
pub const LINK_PREFIX: &str = "_Link_";

/// 解析 SteamCMD 執行檔路徑。
pub fn resolve_steamcmd_executable_path(steamcmd_dir: &str, os: TargetOs) -> String {
    let root = steamcmd_dir.trim();
    if root.is_empty() {
        return String::new();
    }
    let exe = if os == TargetOs::Windows {
        "steamcmd.exe"
    } else {
        "steamcmd.sh"
    };
    Path::new(root).join(exe).to_string_lossy().into_owned()
}

fn find_macos_bundle(path: &Path) -> Option<PathBuf> {
    if has_app_extension(path) {
        return Some(path.to_path_buf());
    }
    for ancestor in path.ancestors() {
        if has_app_extension(ancestor) {
            return Some(ancestor.to_path_buf());
        }
    }
    let child = path.join("RimWorldMac.app");
    if child.exists() { Some(child) } else { None }
}

/// 解析 RimWorld 安裝目錄完整佈局（Windows / macOS Bundle / Linux）。
pub fn resolve_rimworld_layout(install_path: &str, os: TargetOs) -> RimWorldLayout {
    let raw = install_path.trim();
    if raw.is_empty() {
        return RimWorldLayout {
            layout_kind: "unknown".to_string(),
            ..Default::default()
        };
    }

    let path = Path::new(raw);
    if !path.exists() {
        if os == TargetOs::Macos {
            let bundle = if has_app_extension(path) {
                path.to_path_buf()
            } else {
                path.join("RimWorldMac.app")
            };
            let install_root = if has_app_extension(&bundle) {
                bundle.parent().unwrap_or(path).to_path_buf()
            } else {
                path.to_path_buf()
            };
            let official_data_root = bundle.join("Data");
            let resource_data_root = bundle.join("Contents").join("Resources").join("Data");
            let executable = if has_app_extension(&bundle) {
                bundle.clone()
            } else {
                bundle.join("Contents").join("MacOS").join("RimWorldMac")
            };
            return RimWorldLayout {
                install_root: install_root.to_string_lossy().into_owned(),
                app_bundle_path: bundle.to_string_lossy().into_owned(),
                executable_path: executable.to_string_lossy().into_owned(),
                local_mods_root: install_root.join("Mods").to_string_lossy().into_owned(),
                official_data_root: official_data_root.to_string_lossy().into_owned(),
                core_root: official_data_root
                    .join("Core")
                    .to_string_lossy()
                    .into_owned(),
                resource_data_root: resource_data_root.to_string_lossy().into_owned(),
                layout_kind: "mac_bundle".to_string(),
            };
        }
        let layout_kind = match os {
            TargetOs::Windows => "windows",
            TargetOs::Linux => "linux",
            _ => "unknown",
        };
        let official_data_root = path.join("Data");
        return RimWorldLayout {
            install_root: raw.to_string(),
            app_bundle_path: String::new(),
            executable_path: String::new(),
            local_mods_root: path.join("Mods").to_string_lossy().into_owned(),
            official_data_root: official_data_root.to_string_lossy().into_owned(),
            core_root: official_data_root
                .join("Core")
                .to_string_lossy()
                .into_owned(),
            resource_data_root: String::new(),
            layout_kind: layout_kind.to_string(),
        };
    }

    if os == TargetOs::Macos
        && let Some(bundle) = find_macos_bundle(path)
    {
        let install_root = bundle.parent().unwrap_or(path);
        let executable = bundle.join("Contents").join("MacOS").join("RimWorldMac");
        let official_data_root = bundle.join("Data");
        let resource_data_root = bundle.join("Contents").join("Resources").join("Data");
        return RimWorldLayout {
            install_root: install_root.to_string_lossy().into_owned(),
            app_bundle_path: bundle.to_string_lossy().into_owned(),
            executable_path: if executable.exists() {
                executable.to_string_lossy().into_owned()
            } else {
                String::new()
            },
            local_mods_root: install_root.join("Mods").to_string_lossy().into_owned(),
            official_data_root: official_data_root.to_string_lossy().into_owned(),
            core_root: official_data_root
                .join("Core")
                .to_string_lossy()
                .into_owned(),
            resource_data_root: resource_data_root.to_string_lossy().into_owned(),
            layout_kind: "mac_bundle".to_string(),
        };
    }

    let layout_kind = match os {
        TargetOs::Windows => "windows",
        TargetOs::Linux => "linux",
        _ => "unknown",
    };
    let executable_path = detect_rimworld_executable(raw, os);
    let official_data_root = path.join("Data");
    RimWorldLayout {
        install_root: raw.to_string(),
        app_bundle_path: String::new(),
        executable_path,
        local_mods_root: path.join("Mods").to_string_lossy().into_owned(),
        official_data_root: official_data_root.to_string_lossy().into_owned(),
        core_root: official_data_root
            .join("Core")
            .to_string_lossy()
            .into_owned(),
        resource_data_root: String::new(),
        layout_kind: layout_kind.to_string(),
    }
}

/// 正規化 RimWorld 安裝根目錄。
pub fn normalize_rimworld_install_root(path_str: &str, os: TargetOs) -> String {
    let layout = resolve_rimworld_layout(path_str, os);
    if layout.install_root.is_empty() {
        path_str.trim().to_string()
    } else {
        layout.install_root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_key_and_unique_windows_linux() {
        assert_eq!(
            path_key("C:/Games/RimWorld/", Some(true)),
            "c:\\games\\rimworld"
        );
        assert_eq!(path_key("/opt/RimWorld/", Some(false)), "/opt/RimWorld");
        let deduped = unique_paths(
            &[
                "C:\\Games\\RimWorld".into(),
                "c:/games/rimworld/".into(),
                "D:\\Mods".into(),
            ],
            Some(true),
        );
        assert_eq!(deduped, vec![r"C:\Games\RimWorld", r"D:\Mods"]);
        assert!(same_path("C:\\RimWorld", "c:/rimworld/", Some(true)));
    }

    #[test]
    fn path_key_resolves_dot_segments_like_original() {
        // 原版先 normpath：`..`、`.` 與重複分隔符都會被消去。
        assert_eq!(path_key("C:/Foo/../Bar/./", Some(true)), r"c:\bar");
        assert_eq!(path_key("/a//b/../c", Some(false)), "/a/c");
        assert_eq!(path_key("//srv/x", Some(false)), "//srv/x");
        assert_eq!(path_key(" \u{1c} ", Some(true)), "");
        assert_eq!(
            unique_paths(&["/x".into(), "/X".into(), "/x/".into()], Some(false)),
            vec!["/x", "/X"]
        );
    }

    #[test]
    fn storage_and_compare_like_original() {
        assert_eq!(
            normalize_path_for_storage(r#""C:/Games/RimWorld/../RimWorld/""#, Some(false)),
            r"C:\Games\RimWorld"
        );
        assert_eq!(
            normalize_path_for_storage("/a/./b/../c", Some(false)),
            "/a/c"
        );
        assert_eq!(normalize_path_for_storage("   ", None), "");
        assert!(same_path("/a/b/../c", "/a/c/", Some(false)));
        assert!(!same_path("/A", "/a", Some(false)));
        assert!(!same_path("", "", Some(false)));
        if cfg!(windows) {
            assert!(same_path(r"C:\Games\RimWorld", "c:/games/rimworld/", None));
        }
    }

    #[test]
    fn layout_and_steam_root_normalization() {
        let mac_layout = resolve_rimworld_layout("/Applications/RimWorldMac.app", TargetOs::Macos);
        assert_eq!(mac_layout.layout_kind, "mac_bundle");
        assert_eq!(mac_layout.install_root, "/Applications");

        assert_eq!(
            normalize_steam_root("C:\\Steam\\steam.exe", TargetOs::Windows),
            "C:\\Steam"
        );
        assert_eq!(
            resolve_steamcmd_executable_path("/opt/steamcmd", TargetOs::Linux),
            if cfg!(target_os = "windows") {
                "/opt/steamcmd\\steamcmd.sh"
            } else {
                "/opt/steamcmd/steamcmd.sh"
            }
        );
    }
}
