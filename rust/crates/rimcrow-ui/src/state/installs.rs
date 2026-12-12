//! 模組安裝相關的路徑與輸入解析（SteamCMD、Git、zip 共用）。

use super::RimCrowState;
use rimcrow_core::{RemoteSource, RemoteTimelineEntry};
use rimcrow_services::git_install::{install_archive, managed_folder_name, resolve_repo_artifact};
use rimcrow_services::network::{
    GitProvider, GithubMirror, ProxyConfig, ProxyMode, build_http_client, download_with_fallbacks,
    github_download_candidates, parse_git_repo_url,
};
use rimcrow_storage::MainDatabase;
use std::path::PathBuf;

impl RimCrowState {
    /// 模組庫目錄：設定值優先，否則用原版預設 `data/mods`。
    pub fn effective_library_dir(&self) -> Option<PathBuf> {
        let configured = self.settings.general.library_mods_dir.trim();
        if !configured.is_empty() {
            return Some(PathBuf::from(configured));
        }
        self.paths.as_ref().map(|p| p.default_library_mods_dir())
    }

    /// SteamCMD 目錄：設定值優先，否則用原版預設 `tools/steamcmd`。
    pub fn effective_steamcmd_dir(&self) -> Option<PathBuf> {
        let configured = self.settings.general.steamcmd_dir.trim();
        if !configured.is_empty() {
            return Some(PathBuf::from(configured));
        }
        self.paths.as_ref().map(|p| p.default_steamcmd_dir())
    }
}

impl RimCrowState {
    /// 重新讀取遠端來源訂閱清單。
    pub fn reload_remote_sources(&mut self) {
        if let Some(db) = &self.db {
            self.remote_sources = db.list_remote_sources().unwrap_or_default();
        }
    }

    /// 建立部署遠端來源所需的背景任務輸入。
    /// GitHub 動態鏡像目錄快取路徑。
    pub fn mirror_catalog_path(&self) -> Option<PathBuf> {
        self.paths
            .as_ref()
            .map(|p| p.cache_dir.join("github_mirror_catalog.json"))
    }

    /// 對齊原版 `enrich_mods`：啟用檢查且已安裝 Multiplayer 時才載入相容表。
    pub fn reload_mp_index(&mut self) {
        use rimcrow_services::multiplayer_compat::{MULTIPLAYER_PACKAGE_ID, load_index};
        let enabled = self
            .settings
            .external_data
            .enable_multiplayer_compatibility_check
            && self.assets_by_id.contains_key(MULTIPLAYER_PACKAGE_ID);
        self.mp_index = match (&self.paths, enabled) {
            (Some(p), true) => Some(load_index(
                &p.multiplayer_compatibility_path(),
                &p.mp_compat_package_ids_path(),
            )),
            _ => None,
        };
    }

    pub fn reload_mirror_catalog(&mut self) {
        if let Some(path) = self.mirror_catalog_path() {
            self.mirror_catalog = rimcrow_services::mirror_catalog::load_catalog(&path);
        }
    }

    /// 下載時可用的動態節點；未啟用動態鏡像時為空。
    pub fn dynamic_mirrors(&self) -> Vec<rimcrow_services::mirror_catalog::MirrorNode> {
        if self.settings.external_data.github_dynamic_mirrors_enabled {
            self.mirror_catalog.mirrors.clone()
        } else {
            Vec::new()
        }
    }

    pub fn remote_deploy_input(&self, source: RemoteSource) -> Result<RemoteDeployInput, String> {
        let library_dir = self
            .effective_library_dir()
            .ok_or("未設定模組庫目錄，無法部署遠端模組")?;
        let db_path = self
            .paths
            .as_ref()
            .map(|p| p.main_db_path())
            .ok_or("找不到資料目錄")?;
        let ext = &self.settings.external_data;
        Ok(RemoteDeployInput {
            source,
            library_dir,
            db_path,
            proxy: ProxyConfig {
                mode: ProxyMode::from_str_lossy(&self.settings.network.proxy_mode),
                custom_url: self.settings.network.proxy_url.clone(),
            },
            mirror_selection: ext.github_mirror_id.clone(),
            dynamic: self.dynamic_mirrors(),
            mirrors: ext
                .github_mirrors
                .iter()
                .map(|m| GithubMirror {
                    id: m.id.clone(),
                    label: m.label.clone(),
                    url_template: m.url_template.clone(),
                    url_mode: m.url_mode.clone(),
                    enabled: m.enabled,
                })
                .collect(),
        })
    }
}

/// 由輸入網址建立新的遠端來源紀錄：Git 倉庫（source / release）或 zip 直連。
pub fn new_remote_source(
    url: &str,
    install_type: &str,
    subpath: &str,
) -> Result<RemoteSource, String> {
    let url = url.trim();
    let options = serde_json::json!({ "source_subpath": subpath.trim() });
    if install_type == "zip" {
        let rest = url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"))
            .ok_or("無效的 zip 網址")?;
        let path = rest.split(['?', '#']).next().unwrap_or("");
        let host = path.split('/').next().unwrap_or("").to_string();
        let name = path
            .rsplit('/')
            .next()
            .filter(|_| path.contains('/'))
            .map(|n| n.trim_end_matches(".zip").to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "catalog_mod".into());
        return Ok(RemoteSource {
            repo_url: url.to_string(),
            provider: "catalog_zip".into(),
            host,
            owner: String::new(),
            repo_name: name,
            install_type: "zip".into(),
            target_branch: String::new(),
            installed_version: None,
            local_folder: None,
            install_options: options,
            installed_info: serde_json::json!({}),
            online_info_cache: serde_json::json!({}),
            last_sync_time: 0,
        });
    }
    let repo = parse_git_repo_url(url).ok_or("無效的 Git 倉庫連結")?;
    Ok(RemoteSource {
        repo_url: repo.canonical_url.clone(),
        provider: match repo.provider {
            GitProvider::GitHub => "github",
            GitProvider::GitLab => "gitlab",
            GitProvider::GitGud => "gitgud",
        }
        .into(),
        host: repo.host.clone(),
        owner: repo.owner.clone(),
        repo_name: repo.repo_name.clone(),
        install_type: install_type.into(),
        target_branch: String::new(),
        installed_version: None,
        local_folder: None,
        install_options: options,
        installed_info: serde_json::json!({}),
        online_info_cache: serde_json::json!({}),
        last_sync_time: 0,
    })
}

/// 部署遠端來源的背景任務輸入。
pub struct RemoteDeployInput {
    pub source: RemoteSource,
    pub library_dir: PathBuf,
    pub db_path: PathBuf,
    pub proxy: ProxyConfig,
    pub mirror_selection: String,
    pub mirrors: Vec<GithubMirror>,
    pub dynamic: Vec<rimcrow_services::mirror_catalog::MirrorNode>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 在背景執行緒部署（或更新）遠端來源：解析產物 → 下載 → 安裝 → 更新紀錄與時間軸。
/// `force` 為 false 時，版本未變且已安裝則略過。
pub fn deploy_remote_source(
    input: RemoteDeployInput,
    force: bool,
    report: &dyn Fn(String),
) -> Result<String, String> {
    let mut src = input.source;
    let rt = tokio::runtime::Handle::current();
    let client = build_http_client(&input.proxy, 300).map_err(|e| e.to_string())?;
    let opt = |k: &str| {
        src.install_options
            .get(k)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    };
    let (version, url, branch) = if src.install_type == "zip" {
        (now_ms().to_string(), src.repo_url.clone(), String::new())
    } else {
        report(format!("{}：正在查詢遠端版本...", src.repo_name));
        let repo = parse_git_repo_url(&src.repo_url).ok_or("無效的 Git 倉庫連結")?;
        let target = if src.install_type == "source" {
            src.target_branch.clone()
        } else {
            String::new()
        };
        let art = rt
            .block_on(resolve_repo_artifact(
                &client,
                &repo,
                &src.install_type,
                &target,
                &opt("asset_name"),
            ))
            .map_err(|e| e.to_string())?;
        (art.version, art.download_url, art.branch)
    };
    if !branch.is_empty() {
        src.target_branch = branch;
    }
    let final_name = src
        .local_folder
        .clone()
        .filter(|f| !f.is_empty())
        .unwrap_or_else(|| managed_folder_name(&src.repo_name, &src.repo_url));
    if !force
        && src.install_type != "zip"
        && src.installed_version.as_deref() == Some(version.as_str())
        && input.library_dir.join(&final_name).is_dir()
    {
        return Ok(format!("{} 已是最新版本（{version}）", src.repo_name));
    }

    report(format!("{}：正在下載壓縮包...", src.repo_name));
    let candidates = github_download_candidates(
        &url,
        &input.mirror_selection,
        &input.mirrors,
        &input.dynamic,
    );
    let archive = std::env::temp_dir().join(format!("rimcrow-git-{}.zip", now_ms()));
    let dl = rt.block_on(download_with_fallbacks(&client, &candidates, &archive));
    if let Err(e) = dl {
        let _ = std::fs::remove_file(&archive);
        return Err(format!("下載失敗：{e}"));
    }
    report(format!("{}：正在解壓與部署...", src.repo_name));
    let expected = src
        .installed_info
        .get("package_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let installed = install_archive(
        &archive,
        &input.library_dir,
        &final_name,
        &opt("source_subpath"),
        &expected,
    );
    let _ = std::fs::remove_file(&archive);
    let installed = installed.map_err(|e| e.to_string())?;

    src.installed_version = Some(version.clone());
    src.local_folder = Some(final_name);
    src.installed_info = serde_json::json!({ "package_id": installed.package_id });
    src.last_sync_time = now_ms();
    let db = MainDatabase::open(&input.db_path).map_err(|e| e.to_string())?;
    db.upsert_remote_source(&src).map_err(|e| e.to_string())?;
    let _ = db.append_remote_timeline(&RemoteTimelineEntry {
        repo_url: src.repo_url.clone(),
        time: now_ms(),
        action: "deploy".into(),
        message: format!("已部署版本 {version}"),
    });
    Ok(format!(
        "{} 已部署（{}）",
        src.repo_name, installed.package_id
    ))
}

/// 從輸入中取出所有工坊 ID（純數字或含 `id=` 的網址，以空白、逗號或換行分隔），保序去重。
pub fn parse_workshop_ids(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for token in raw.split(|c: char| c.is_whitespace() || c == ',' || c == '，' || c == ';') {
        let t = token.trim();
        let id = if !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()) {
            Some(t.to_string())
        } else {
            t.find("id=").map(|pos| {
                t[pos + 3..]
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
            })
        };
        if let Some(id) = id
            && !id.is_empty()
            && !out.contains(&id)
        {
            out.push(id);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ids_and_urls() {
        assert_eq!(
            parse_workshop_ids(
                "123, https://steamcommunity.com/sharedfiles/filedetails/?id=456&x=1\n123 abc"
            ),
            vec!["123", "456"]
        );
    }
}
