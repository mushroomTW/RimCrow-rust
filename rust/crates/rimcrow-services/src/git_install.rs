//! Git 倉庫模組與 zip 直連模組安裝（對應原版 `GithubManager.install_repo_mod` /
//! `install_catalog_zip_mod` 與 `_handle_install`）。
//!
//! 流程：解析下載產物 → 下載 zip → 安全解壓到暫存 → 定位模組根（`About/About.xml`）→
//! 驗證內容 → 以備份換位方式原子替換到模組庫。

use crate::ServiceError;
use crate::network::{GitProvider, GitRepoRef};
use regex::Regex;
use reqwest::Client;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

/// 已解析、可直接下載的產物。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedArtifact {
    /// 部署版本：source 為 `分支@commit`，release 為 tag。
    pub version: String,
    pub download_url: String,
    /// source 模式的分支名（release 模式為空）。
    pub branch: String,
}

/// 安裝完成資訊。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledMod {
    pub package_id: String,
    pub path: PathBuf,
}

fn sha12(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))[..12].to_string()
}

/// 模組庫內的部署目錄名（同原版 `_GH_{repo}_{sha256(url)[:12]}`）。
pub fn managed_folder_name(name: &str, url: &str) -> String {
    let unsafe_chars = Regex::new(r#"[<>:"/\\|?*\x00-\x1f]+"#).unwrap();
    let safe = unsafe_chars.replace_all(name, "_");
    let safe = safe.trim_matches(|c| c == ' ' || c == '.' || c == '_');
    let safe = if safe.is_empty() { "catalog_mod" } else { safe };
    format!("_GH_{safe}_{}", sha12(url))
}

/// 原版 `_build_source_version`：`分支@40位sha`，sha 不合法時回傳空字串。
pub fn build_source_version(branch: &str, sha: &str) -> String {
    let branch = if branch.trim().is_empty() {
        "source"
    } else {
        branch.trim()
    };
    let sha = sha.trim().to_lowercase();
    if sha.len() == 40 && sha.chars().all(|c| c.is_ascii_hexdigit()) {
        format!("{branch}@{sha}")
    } else {
        String::new()
    }
}

async fn get_json(client: &Client, url: &str) -> Result<Value, ServiceError> {
    Ok(client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}

fn gitlab_project_api(repo: &GitRepoRef) -> String {
    let path = format!("{}/{}", repo.owner, repo.repo_name).replace('/', "%2F");
    format!("https://{}/api/v4/projects/{path}", repo.host)
}

fn pick_zip_asset(
    assets: &[Value],
    url_key: &str,
    name_key: &str,
    preferred: &str,
) -> Option<String> {
    let zips: Vec<&Value> = assets
        .iter()
        .filter(|a| {
            a.get(name_key)
                .and_then(Value::as_str)
                .is_some_and(|n| n.to_lowercase().ends_with(".zip"))
        })
        .collect();
    let chosen = if preferred.is_empty() {
        zips.first().copied()
    } else {
        zips.iter()
            .find(|a| a.get(name_key).and_then(Value::as_str) == Some(preferred))
            .copied()
    };
    chosen
        .and_then(|a| a.get(url_key).and_then(Value::as_str))
        .map(str::to_string)
}

/// 解析 Git 倉庫的下載產物。
/// `install_type` 為 `source`（分支原始碼）或 `release`（發行版附件，無附件時用 tag 原始碼包）。
pub async fn resolve_repo_artifact(
    client: &Client,
    repo: &GitRepoRef,
    install_type: &str,
    target_ref: &str,
    asset_name: &str,
) -> Result<ResolvedArtifact, ServiceError> {
    let (owner, name) = (&repo.owner, &repo.repo_name);
    let is_release = install_type == "release";
    match repo.provider {
        GitProvider::GitHub => {
            let api = format!("https://api.github.com/repos/{owner}/{name}");
            if is_release {
                let rel_url = if target_ref.trim().is_empty() {
                    format!("{api}/releases/latest")
                } else {
                    format!("{api}/releases/tags/{}", target_ref.trim())
                };
                let rel = get_json(client, &rel_url).await?;
                let tag = rel["tag_name"].as_str().unwrap_or("").to_string();
                if tag.is_empty() {
                    return Err(ServiceError::Other("倉庫沒有可用的發行版".into()));
                }
                let assets = rel["assets"].as_array().cloned().unwrap_or_default();
                let url = pick_zip_asset(&assets, "browser_download_url", "name", asset_name)
                    .unwrap_or_else(|| {
                        format!("https://github.com/{owner}/{name}/archive/refs/tags/{tag}.zip")
                    });
                Ok(ResolvedArtifact {
                    version: tag,
                    download_url: url,
                    branch: String::new(),
                })
            } else {
                let branch = if target_ref.trim().is_empty() {
                    get_json(client, &api).await?["default_branch"]
                        .as_str()
                        .unwrap_or("")
                        .to_string()
                } else {
                    target_ref.trim().to_string()
                };
                if branch.is_empty() {
                    return Err(ServiceError::Other("未找到目標分支".into()));
                }
                let commit = get_json(client, &format!("{api}/commits/{branch}")).await?;
                let sha = commit["sha"].as_str().unwrap_or("").to_string();
                let version = build_source_version(&branch, &sha);
                if version.is_empty() {
                    return Err(ServiceError::Other(format!(
                        "無法取得分支 {branch} 的最新提交"
                    )));
                }
                Ok(ResolvedArtifact {
                    version,
                    download_url: format!("https://github.com/{owner}/{name}/archive/{sha}.zip"),
                    branch,
                })
            }
        }
        GitProvider::GitLab | GitProvider::GitGud => {
            let api = gitlab_project_api(repo);
            if is_release {
                let rels = get_json(client, &format!("{api}/releases")).await?;
                let rel = rels
                    .as_array()
                    .and_then(|list| {
                        if target_ref.trim().is_empty() {
                            list.first()
                        } else {
                            list.iter()
                                .find(|r| r["tag_name"].as_str() == Some(target_ref.trim()))
                        }
                    })
                    .cloned()
                    .ok_or_else(|| ServiceError::Other("倉庫沒有可用的發行版".into()))?;
                let tag = rel["tag_name"].as_str().unwrap_or("").to_string();
                let links = rel["assets"]["links"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                let url = pick_zip_asset(&links, "url", "name", asset_name)
                    .or_else(|| {
                        rel["assets"]["sources"].as_array().and_then(|s| {
                            s.iter()
                                .find(|x| x["format"].as_str() == Some("zip"))
                                .and_then(|x| x["url"].as_str())
                                .map(str::to_string)
                        })
                    })
                    .ok_or_else(|| ServiceError::Other("發行版沒有 zip 產物".into()))?;
                Ok(ResolvedArtifact {
                    version: tag,
                    download_url: url,
                    branch: String::new(),
                })
            } else {
                let branch = if target_ref.trim().is_empty() {
                    get_json(client, &api).await?["default_branch"]
                        .as_str()
                        .unwrap_or("")
                        .to_string()
                } else {
                    target_ref.trim().to_string()
                };
                if branch.is_empty() {
                    return Err(ServiceError::Other("未找到目標分支".into()));
                }
                let commit = get_json(
                    client,
                    &format!("{api}/repository/commits/{}", branch.replace('/', "%2F")),
                )
                .await?;
                let sha = commit["id"].as_str().unwrap_or("").to_string();
                let version = build_source_version(&branch, &sha);
                if version.is_empty() {
                    return Err(ServiceError::Other(format!(
                        "無法取得分支 {branch} 的最新提交"
                    )));
                }
                Ok(ResolvedArtifact {
                    version,
                    download_url: format!(
                        "https://{}/{owner}/{name}/-/archive/{sha}/{name}-{sha}.zip",
                        repo.host
                    ),
                    branch,
                })
            }
        }
    }
}

/// 取壓縮包唯一外層目錄（GitHub 常見結構）。
fn find_archive_root(temp_root: &Path) -> Option<PathBuf> {
    let entries: Vec<PathBuf> = fs::read_dir(temp_root)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .collect();
    if entries.len() == 1 {
        return Some(entries[0].clone());
    }
    let dirs: Vec<&PathBuf> = entries.iter().filter(|p| p.is_dir()).collect();
    (dirs.len() == 1).then(|| dirs[0].clone())
}

fn walk_dirs(root: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = fs::read_dir(root) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() && !crate::mod_links::is_directory_link(&p) {
                out.push(p.clone());
                walk_dirs(&p, out);
            }
        }
    }
}

/// 定位模組根目錄（含 `About/About.xml`）；多個候選時要求指定內部路徑。
fn find_mod_root(temp_root: &Path) -> Result<Option<PathBuf>, ServiceError> {
    let mut dirs = vec![temp_root.to_path_buf()];
    walk_dirs(temp_root, &mut dirs);
    let candidates: Vec<PathBuf> = dirs
        .into_iter()
        .filter(|d| d.join("About").join("About.xml").is_file())
        .collect();
    if candidates.len() > 1 {
        let base = find_archive_root(temp_root).unwrap_or_else(|| temp_root.to_path_buf());
        let rels: Vec<String> = candidates
            .iter()
            .map(|p| {
                p.strip_prefix(&base)
                    .or_else(|_| p.strip_prefix(temp_root))
                    .unwrap_or(p)
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        return Err(ServiceError::Other(format!(
            "壓縮包包含多個模組，請在「內部路徑」指定要部署的目錄：{}",
            rels.join(", ")
        )));
    }
    Ok(candidates.into_iter().next())
}

/// 決定解壓後要安裝的來源目錄（同原版 `_resolve_install_source`，使用 mod_root 解析）。
fn resolve_install_source(temp_root: &Path, subpath: &str) -> Result<PathBuf, ServiceError> {
    let sub = subpath.trim().replace('\\', "/");
    if !sub.is_empty() {
        let rel = Path::new(&sub);
        if rel.is_absolute() || sub.contains("..") || sub.contains(':') {
            return Err(ServiceError::Other(
                "壓縮包內部路徑必須是相對目錄，不能包含上級路徑".into(),
            ));
        }
        let mut roots = vec![temp_root.to_path_buf()];
        if let Some(r) = find_archive_root(temp_root) {
            roots.push(r);
        }
        let mut found: Vec<PathBuf> = roots
            .iter()
            .map(|r| r.join(rel))
            .filter(|p| p.is_dir())
            .filter_map(|p| fs::canonicalize(p).ok())
            .collect();
        found.dedup();
        return match found.len() {
            1 => Ok(found.remove(0)),
            0 => Err(ServiceError::Other(format!(
                "未找到指定的壓縮包內部路徑：{sub}"
            ))),
            _ => Err(ServiceError::Other(
                "壓縮包內部路徑存在歧義，請指定完整的相對目錄".into(),
            )),
        };
    }
    find_mod_root(temp_root)?.ok_or_else(|| {
        ServiceError::Other("未能在壓縮包中找到合法的 Mod 結構（缺少 About.xml）".into())
    })
}

/// 讀取 About.xml 的 packageId（小寫正規化）。
pub fn read_package_id(mod_root: &Path) -> Option<String> {
    let text = fs::read_to_string(mod_root.join("About").join("About.xml")).ok()?;
    let re = Regex::new(r"(?is)<packageId>\s*(.*?)\s*</packageId>").unwrap();
    let id = re.captures(&text)?.get(1)?.as_str().trim().to_lowercase();
    (!id.is_empty()).then_some(id)
}

fn walk_files(root: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = fs::read_dir(root) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk_files(&p, out);
            } else {
                out.push(p);
            }
        }
    }
}

/// 驗證來源內容（同原版 `_validate_mod_source`）：packageId、Git LFS 指標檔、未編譯 C#、缺少子模組。
fn validate_mod_source(
    root: &Path,
    archive_root: &Path,
    expected_package_id: &str,
) -> Result<String, ServiceError> {
    let package_id = read_package_id(root)
        .ok_or_else(|| ServiceError::Other("模組 About.xml 缺少有效 packageId".into()))?;
    let expected = expected_package_id.trim().to_lowercase();
    if !expected.is_empty() && expected != package_id {
        return Err(ServiceError::Other(
            "下載內容的模組標識與原安裝不一致".into(),
        ));
    }
    let mut files = Vec::new();
    walk_files(root, &mut files);
    for f in &files {
        if f.metadata().map(|m| m.len() < 1024).unwrap_or(false)
            && fs::read(f)
                .map(|b| b.starts_with(b"version https://git-lfs.github.com/spec/v1"))
                .unwrap_or(false)
        {
            return Err(ServiceError::Other(
                "源碼包包含未下載的 Git LFS 檔案，請使用完整發行包".into(),
            ));
        }
    }
    let has_ext = |ext: &str| {
        files.iter().any(|f| {
            f.extension()
                .is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case(ext))
        })
    };
    if has_ext("cs") && !has_ext("dll") {
        return Err(ServiceError::Other(
            "源碼包包含未編譯的 C# 程式碼，請選擇已編譯的發行包".into(),
        ));
    }
    let mut all = Vec::new();
    walk_files(archive_root, &mut all);
    let path_re = Regex::new(r"(?m)^\s*path\s*=\s*(.+?)\s*$").unwrap();
    let root_canon = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    for modules in all
        .iter()
        .filter(|f| f.file_name().is_some_and(|n| n == ".gitmodules"))
    {
        let text = fs::read_to_string(modules).unwrap_or_default();
        for cap in path_re.captures_iter(&text) {
            let sub = modules.parent().unwrap_or(archive_root).join(&cap[1]);
            let inside = fs::canonicalize(&sub)
                .map(|p| p.starts_with(&root_canon))
                .unwrap_or_else(|_| sub.starts_with(root));
            let empty = !sub.is_dir()
                || fs::read_dir(&sub)
                    .map(|mut r| r.next().is_none())
                    .unwrap_or(true);
            if inside && empty {
                return Err(ServiceError::Other(
                    "源碼包缺少 Git 子模組內容，請使用完整發行包".into(),
                ));
            }
        }
    }
    Ok(package_id)
}

/// 把已下載的 zip 安裝到模組庫 `library_dir/final_name`；失敗時保留原安裝。
pub fn install_archive(
    archive: &Path,
    library_dir: &Path,
    final_name: &str,
    source_subpath: &str,
    expected_package_id: &str,
) -> Result<InstalledMod, ServiceError> {
    if final_name.is_empty()
        || Path::new(final_name)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            != Some(final_name.to_string())
    {
        return Err(ServiceError::Other("部署目錄名稱不合法".into()));
    }
    fs::create_dir_all(library_dir)?;
    // 暫存放在模組庫同層，確保 rename 不跨磁碟
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp = library_dir.join(format!(".rimcrow_install_{stamp}"));
    let result = (|| {
        crate::archive::extract_zip(archive, &temp)?;
        let source = resolve_install_source(&temp, source_subpath)?;
        let archive_root = find_archive_root(&temp).unwrap_or_else(|| temp.clone());
        let package_id = validate_mod_source(&source, &archive_root, expected_package_id)?;

        let target = library_dir.join(final_name);
        let backup = library_dir.join(format!(".rimcrow_backup_{stamp}"));
        let had_old = target.exists();
        if had_old {
            fs::rename(&target, &backup)?;
        }
        if let Err(e) = fs::rename(&source, &target) {
            if had_old {
                let _ = fs::rename(&backup, &target);
            }
            return Err(e.into());
        }
        if had_old {
            let _ = fs::remove_dir_all(&backup);
        }
        Ok(InstalledMod {
            package_id,
            path: target,
        })
    })();
    let _ = fs::remove_dir_all(&temp);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::tempdir;

    fn make_zip(path: &Path, files: &[(&str, &[u8])]) {
        let mut w = zip::ZipWriter::new(fs::File::create(path).unwrap());
        for (name, data) in files {
            w.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap();
    }

    const ABOUT: &[u8] = b"<ModMetaData><packageId>Author.Mod</packageId></ModMetaData>";

    #[test]
    fn installs_nested_mod_root_and_replaces_old() {
        let dir = tempdir().unwrap();
        let lib = dir.path().join("Library");
        let zip = dir.path().join("a.zip");
        make_zip(
            &zip,
            &[
                ("repo-main/About/About.xml", ABOUT),
                ("repo-main/Defs/a.xml", b"<Defs/>"),
            ],
        );
        fs::create_dir_all(lib.join("_GH_x").join("Old")).unwrap();
        let out = install_archive(&zip, &lib, "_GH_x", "", "author.mod").unwrap();
        assert_eq!(out.package_id, "author.mod");
        assert!(lib.join("_GH_x/Defs/a.xml").is_file());
        assert!(!lib.join("_GH_x/Old").exists());
        // 暫存與備份都已清除
        assert_eq!(fs::read_dir(&lib).unwrap().count(), 1);
    }

    #[test]
    fn rejects_mismatch_lfs_and_uncompiled_sources() {
        let dir = tempdir().unwrap();
        let lib = dir.path().join("Library");
        let zip = dir.path().join("a.zip");
        make_zip(&zip, &[("m/About/About.xml", ABOUT)]);
        assert!(install_archive(&zip, &lib, "_GH_x", "", "other.mod").is_err());

        make_zip(
            &zip,
            &[
                ("m/About/About.xml", ABOUT),
                (
                    "m/Tex/a.png",
                    b"version https://git-lfs.github.com/spec/v1\noid sha256:x",
                ),
            ],
        );
        assert!(install_archive(&zip, &lib, "_GH_x", "", "").is_err());

        make_zip(
            &zip,
            &[
                ("m/About/About.xml", ABOUT),
                ("m/Source/a.cs", b"class A{}"),
            ],
        );
        assert!(install_archive(&zip, &lib, "_GH_x", "", "").is_err());
        assert!(!lib.join("_GH_x").exists());
    }

    #[test]
    fn multiple_mods_require_subpath() {
        let dir = tempdir().unwrap();
        let lib = dir.path().join("Library");
        let zip = dir.path().join("a.zip");
        make_zip(
            &zip,
            &[
                ("r/A/About/About.xml", ABOUT),
                ("r/B/About/About.xml", ABOUT),
            ],
        );
        let err = install_archive(&zip, &lib, "_GH_x", "", "").unwrap_err();
        assert!(err.to_string().contains("A"));
        install_archive(&zip, &lib, "_GH_x", "B", "").unwrap();
        assert!(lib.join("_GH_x/About/About.xml").is_file());
    }

    #[test]
    fn folder_name_and_source_version() {
        let n = managed_folder_name("My:Mod", "https://github.com/a/b");
        assert!(n.starts_with("_GH_My_Mod_") && n.len() == "_GH_My_Mod_".len() + 12);
        assert_eq!(
            build_source_version("main", &"A".repeat(40)),
            format!("main@{}", "a".repeat(40))
        );
        assert_eq!(build_source_version("main", "xyz"), "");
    }
}
