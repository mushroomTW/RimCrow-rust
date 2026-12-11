//! 把 Steamworks 執行期動態庫複製到輸出目錄（與 worker 執行檔同層），讓 worker 可直接啟動。

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn redistributable() -> Option<(&'static str, &'static str)> {
    let os = env::var("CARGO_CFG_TARGET_OS").ok()?;
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    match (os.as_str(), arch.as_str()) {
        ("windows", "x86_64") => Some(("win64", "steam_api64.dll")),
        ("windows", _) => Some(("", "steam_api.dll")),
        ("macos", _) => Some(("osx", "libsteam_api.dylib")),
        ("linux", "aarch64") => Some(("linuxarm64", "libsteam_api.so")),
        ("linux", "x86") => Some(("linux32", "libsteam_api.so")),
        ("linux", _) => Some(("linux64", "libsteam_api.so")),
        _ => None,
    }
}

/// 依序找 `STEAM_SDK_LOCATION`，再找 cargo registry 內 steamworks-sys 附帶的 SDK。
fn sdk_bin_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(sdk) = env::var("STEAM_SDK_LOCATION") {
        dirs.push(PathBuf::from(sdk).join("redistributable_bin"));
    }
    let cargo_home = env::var("CARGO_HOME").map(PathBuf::from).ok().or_else(|| {
        env::var("USERPROFILE")
            .or_else(|_| env::var("HOME"))
            .ok()
            .map(|h| Path::new(&h).join(".cargo"))
    });
    if let Some(home) = cargo_home
        && let Ok(indexes) = fs::read_dir(home.join("registry").join("src"))
    {
        for index in indexes.flatten() {
            let sys = index.path().join("steamworks-sys-0.13.0");
            if sys.is_dir() {
                dirs.push(sys.join("lib").join("steam").join("redistributable_bin"));
            }
        }
    }
    dirs
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=STEAM_SDK_LOCATION");
    let Some((sub, file)) = redistributable() else {
        return;
    };
    let Some(src) = sdk_bin_dirs()
        .into_iter()
        .map(|d| d.join(sub).join(file))
        .find(|p| p.is_file())
    else {
        println!("cargo:warning=找不到 Steamworks 動態庫 {file}，worker 需手動放置");
        return;
    };
    // OUT_DIR 位於 target/<profile>/build/... 之下；取 `build` 目錄的上一層即執行檔所在目錄
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    if let Some(profile_dir) = out
        .ancestors()
        .find(|p| p.file_name().is_some_and(|n| n == "build"))
        .and_then(Path::parent)
    {
        let _ = fs::copy(&src, profile_dir.join(file));
    }
}
