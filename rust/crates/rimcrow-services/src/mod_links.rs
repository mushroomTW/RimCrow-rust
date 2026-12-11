//! 模組庫連結部署：把模組庫（self）與（可選）工坊模組以 `_Link_` 目錄連結部署到遊戲 Mods 目錄。
//!
//! 對應原版 `ModDAO.get_profile_conflict_analysis` 的部署計畫與 `FileManager.sync_managed_links`。

use rimcrow_core::package_tokens::normalize_package_id;
use rimcrow_core::path_utils::LINK_PREFIX;
use rimcrow_core::{ModAsset, ModAssetState};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

/// 部署計畫需要的各來源根目錄。
#[derive(Debug, Clone, Default)]
pub struct DeployRoots {
    pub dlc_root: String,
    pub local_root: String,
    pub self_root: String,
    pub workshop_root: String,
    pub use_self_mods: bool,
    /// 工坊是否納入可見性判定（Steam 啟動或啟用工坊時）。
    pub detect_workshop: bool,
    /// 工坊是否部署連結（啟用工坊且不經 Steam 啟動時）。
    pub deploy_workshop: bool,
}

/// 目錄前綴比較 key：絕對路徑、統一分隔符、Windows 不分大小寫，末尾帶分隔符。
fn compare_key(path: &str) -> String {
    let raw = path.trim();
    if raw.is_empty() {
        return String::new();
    }
    let abs = std::path::absolute(raw).unwrap_or_else(|_| PathBuf::from(raw));
    let mut s = abs.to_string_lossy().to_string();
    if cfg!(windows) {
        s = s.replace('/', "\\").to_lowercase();
    }
    let sep = std::path::MAIN_SEPARATOR;
    while s.len() > 1 && s.ends_with(sep) {
        s.pop();
    }
    s.push(sep);
    s
}

struct Scope {
    dlc: String,
    local: String,
    self_root: String,
    workshop: String,
}

impl Scope {
    fn domain(&self, key: &str) -> (u8, &'static str) {
        let hit = |root: &str| !root.is_empty() && key.starts_with(root);
        if hit(&self.dlc) {
            (0, "dlc")
        } else if hit(&self.local) {
            (1, "local")
        } else if hit(&self.self_root) {
            (2, "self")
        } else if hit(&self.workshop) {
            (3, "workshop")
        } else {
            (9, "unknown")
        }
    }
}

/// 依原版仲裁規則產生應部署的模組路徑（模組庫優先，其次工坊）。
pub fn plan_deploy_paths(assets: &[ModAsset], roots: &DeployRoots) -> Vec<String> {
    let scope = Scope {
        dlc: compare_key(&roots.dlc_root),
        local: compare_key(&roots.local_root),
        self_root: if roots.use_self_mods {
            compare_key(&roots.self_root)
        } else {
            String::new()
        },
        workshop: if roots.detect_workshop {
            compare_key(&roots.workshop_root)
        } else {
            String::new()
        },
    };

    let mut grouped: BTreeMap<String, Vec<(&ModAsset, String)>> = BTreeMap::new();
    for asset in assets {
        if asset.disabled || asset.state != ModAssetState::Present || asset.path.trim().is_empty() {
            continue;
        }
        let key = compare_key(&asset.path);
        if scope.domain(&key).1 == "unknown" {
            continue;
        }
        let pid = normalize_package_id(&asset.package_id);
        if pid.is_empty() {
            continue;
        }
        grouped.entry(pid).or_default().push((asset, key));
    }

    let parent_of = |path: &str| {
        Path::new(path)
            .parent()
            .map(|p| p.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    };

    let mut self_bucket = Vec::new();
    let mut workshop_bucket = Vec::new();
    for (_, mut group) in grouped {
        group.sort_by_key(|(a, key)| {
            (
                scope.domain(key).0,
                parent_of(&a.path),
                a.path.to_lowercase(),
            )
        });
        let mut by_parent: HashMap<String, usize> = HashMap::new();
        for (a, _) in &group {
            *by_parent.entry(parent_of(&a.path)).or_default() += 1;
        }
        // 同目錄重複屬於硬衝突，不參與部署
        let Some((winner, key)) = group
            .iter()
            .find(|(a, _)| by_parent.get(&parent_of(&a.path)).copied().unwrap_or(0) <= 1)
        else {
            continue;
        };
        match scope.domain(key).1 {
            "self" => self_bucket.push(winner.path.clone()),
            "workshop" if roots.deploy_workshop => workshop_bucket.push(winner.path.clone()),
            _ => {}
        }
    }

    let mut out: Vec<String> = Vec::new();
    for p in self_bucket.into_iter().chain(workshop_bucket) {
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// 只接受目錄符號連結與 junction；不跟隨目標，也能識別懸空連結。
pub fn is_directory_link(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

pub(crate) fn create_directory_link(source: &Path, destination: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    junction::create(source, destination)?;
    #[cfg(not(windows))]
    std::os::unix::fs::symlink(source, destination)?;
    if !is_link_correct(destination, source) {
        return Err(std::io::Error::other(format!(
            "建立後連結校驗失敗：{} -> {}",
            destination.display(),
            source.display()
        )));
    }
    Ok(())
}

pub(crate) fn remove_directory_link(path: &Path) -> std::io::Result<()> {
    if !is_directory_link(path) {
        return Err(std::io::Error::other(format!(
            "路徑不是可管理的目錄連結，已保留：{}",
            path.display()
        )));
    }
    // Windows 的 junction / 目錄符號連結要用 remove_dir；Unix 符號連結用 remove_file
    if cfg!(windows) {
        fs::remove_dir(path)?;
    } else {
        fs::remove_file(path)?;
    }
    if fs::symlink_metadata(path).is_ok() {
        return Err(std::io::Error::other(format!(
            "連結移除後仍然存在：{}",
            path.display()
        )));
    }
    Ok(())
}

fn same_dir(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

fn is_link_correct(link: &Path, expected: &Path) -> bool {
    is_directory_link(link) && link.is_dir() && same_dir(link, expected)
}

fn paths_overlap(a: &Path, b: &Path) -> bool {
    let (Ok(x), Ok(y)) = (fs::canonicalize(a), fs::canonicalize(b)) else {
        return false;
    };
    x.starts_with(&y) || y.starts_with(&x)
}

/// 連結同步結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkSyncOutcome {
    Deployed,
    Noop,
}

/// 先校驗完整計畫再收斂連結；一般目錄不動，失敗時清理新連結並恢復可用舊連結。
pub fn sync_managed_links(
    local_mods_root: &Path,
    deploy_paths: &[String],
    full_redeploy: bool,
) -> Result<LinkSyncOutcome, String> {
    let root = std::path::absolute(local_mods_root).unwrap_or_else(|_| local_mods_root.into());
    let mut removed: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut created: Vec<PathBuf> = Vec::new();

    let result = (|| -> Result<LinkSyncOutcome, String> {
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let prefix = LINK_PREFIX.to_lowercase();

        let mut targets: BTreeMap<String, (PathBuf, PathBuf)> = BTreeMap::new();
        for raw in deploy_paths {
            if raw.trim().is_empty() {
                return Err("部署清單中存在空路徑。".into());
            }
            let source = std::path::absolute(raw).unwrap_or_else(|_| PathBuf::from(raw));
            if !source.is_dir() {
                return Err(format!(
                    "模組來源目錄不存在或不可存取：{}",
                    source.display()
                ));
            }
            if paths_overlap(&root, &source) {
                return Err(format!(
                    "模組來源與遊戲模組目錄不能相同或互相包含：{} / {}",
                    source.display(),
                    root.display()
                ));
            }
            let base = source
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let name = format!("{LINK_PREFIX}{base}");
            let key = name.to_lowercase();
            if let Some((prev, _)) = targets.get(&key)
                && !same_dir(prev, &source)
            {
                return Err(format!(
                    "模組目錄同名，無法產生唯一連結：{} / {}",
                    prev.display(),
                    source.display()
                ));
            }
            targets.insert(key, (source, root.join(name)));
        }

        let mut existing: BTreeMap<String, (PathBuf, PathBuf)> = BTreeMap::new();
        for entry in fs::read_dir(&root).map_err(|e| e.to_string())?.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.to_lowercase().starts_with(&prefix) {
                continue;
            }
            let path = entry.path();
            if !is_directory_link(&path) {
                return Err(format!(
                    "發現同名一般檔案或目錄，已保留，請先調整名稱：{}",
                    path.display()
                ));
            }
            let target = fs::read_link(&path)
                .map(|t| root.join(t))
                .unwrap_or_default();
            existing.insert(name.to_lowercase(), (path, target));
        }

        let keep: Vec<String> = existing
            .iter()
            .filter(|(key, (path, _))| {
                !full_redeploy
                    && targets
                        .get(*key)
                        .is_some_and(|(src, _)| is_link_correct(path, src))
            })
            .map(|(k, _)| k.clone())
            .collect();
        for (key, (path, target)) in &existing {
            if !keep.contains(key) {
                remove_directory_link(path).map_err(|e| e.to_string())?;
                removed.push((path.clone(), target.clone()));
            }
        }
        for (key, (source, destination)) in &targets {
            if keep.contains(key) {
                continue;
            }
            if fs::symlink_metadata(destination).is_ok() {
                return Err(format!(
                    "連結位置已被其他檔案占用：{}",
                    destination.display()
                ));
            }
            created.push(destination.clone());
            create_directory_link(source, destination).map_err(|e| e.to_string())?;
        }

        for (source, destination) in targets.values() {
            if !is_link_correct(destination, source) {
                return Err(format!(
                    "連結指向校驗失敗：{} -> {}",
                    destination.display(),
                    source.display()
                ));
            }
        }
        Ok(if removed.is_empty() && created.is_empty() {
            LinkSyncOutcome::Noop
        } else {
            LinkSyncOutcome::Deployed
        })
    })();

    result.map_err(|err| {
        let mut rollback_errors = Vec::new();
        for path in created.iter().rev() {
            if fs::symlink_metadata(path).is_ok()
                && let Err(e) = remove_directory_link(path)
            {
                rollback_errors.push(format!("清理新連結失敗：{}：{e}", path.display()));
            }
        }
        for (path, target) in &removed {
            // 損壞或懸空的舊目標不恢復，避免外部啟動仍受影響
            if target.is_dir()
                && let Err(e) = create_directory_link(target, path)
            {
                rollback_errors.push(format!("恢復舊連結失敗：{}：{e}", path.display()));
            }
        }
        let mut message = format!("模組連結同步失敗：{err}");
        if !rollback_errors.is_empty() {
            message.push_str("\n部分連結未能恢復，請勿啟動遊戲：\n");
            message.push_str(&rollback_errors.join("\n"));
        }
        message
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn asset(pid: &str, path: &Path) -> ModAsset {
        ModAsset {
            path_hash: pid.into(),
            package_id: pid.into(),
            package_id_raw: None,
            workshop_id: None,
            name: pid.into(),
            authors: vec![],
            version: None,
            description: None,
            descriptions_by_version: Default::default(),
            path: path.to_string_lossy().to_string(),
            url: None,
            source: "local".into(),
            store: "local".into(),
            state: ModAssetState::Present,
            icon_path: None,
            preview_path: None,
            gallery_paths: vec![],
            supported_versions: vec![],
            supported_languages: vec![],
            file_stats: serde_json::json!({}),
            mod_type: String::new(),
            dependencies_mods: vec![],
            load_after_mods: vec![],
            load_before_mods: vec![],
            incompatible_mods: vec![],
            save_breaking: None,
            mod_update_time: 0,
            file_create_time: 0,
            file_modify_time: 0,
            last_active_time: 0,
            last_moved_time: 0,
            last_seen_at: 0,
            last_scanned_at: 0,
            file_size: 0,
            shadow_paths: vec![],
            disabled: false,
        }
    }

    #[test]
    fn plan_prefers_local_over_self_and_skips_workshop_without_deploy() {
        let dir = tempdir().unwrap();
        let local = dir.path().join("Mods");
        let lib = dir.path().join("Library");
        let ws = dir.path().join("Workshop");
        let roots = DeployRoots {
            local_root: local.to_string_lossy().into(),
            self_root: lib.to_string_lossy().into(),
            workshop_root: ws.to_string_lossy().into(),
            use_self_mods: true,
            detect_workshop: true,
            deploy_workshop: false,
            ..Default::default()
        };
        let assets = vec![
            asset("a.shadowed", &local.join("A")),
            asset("a.shadowed", &lib.join("A")),
            asset("b.lib", &lib.join("B")),
            asset("c.ws", &ws.join("123")),
        ];
        let plan = plan_deploy_paths(&assets, &roots);
        assert_eq!(plan, vec![lib.join("B").to_string_lossy().to_string()]);

        let plan_ws = plan_deploy_paths(
            &assets,
            &DeployRoots {
                deploy_workshop: true,
                ..roots
            },
        );
        assert_eq!(plan_ws.len(), 2);
    }

    #[test]
    fn sync_creates_replaces_and_removes_links() {
        let dir = tempdir().unwrap();
        let mods = dir.path().join("Mods");
        let lib = dir.path().join("Library");
        for name in ["B", "C"] {
            fs::create_dir_all(lib.join(name)).unwrap();
            fs::write(lib.join(name).join("x.txt"), name).unwrap();
        }
        fs::create_dir_all(mods.join("Plain")).unwrap();
        let b = lib.join("B").to_string_lossy().to_string();
        let c = lib.join("C").to_string_lossy().to_string();

        assert_eq!(
            sync_managed_links(&mods, std::slice::from_ref(&b), false).unwrap(),
            LinkSyncOutcome::Deployed
        );
        assert_eq!(
            fs::read_to_string(mods.join("_Link_B").join("x.txt")).unwrap(),
            "B"
        );
        assert_eq!(
            sync_managed_links(&mods, std::slice::from_ref(&b), false).unwrap(),
            LinkSyncOutcome::Noop
        );

        sync_managed_links(&mods, std::slice::from_ref(&c), false).unwrap();
        assert!(fs::symlink_metadata(mods.join("_Link_B")).is_err());
        assert!(mods.join("_Link_C").is_dir());
        // 一般目錄與來源檔案不受影響
        assert!(mods.join("Plain").is_dir());
        assert!(lib.join("B").join("x.txt").is_file());

        sync_managed_links(&mods, &[], false).unwrap();
        assert!(fs::symlink_metadata(mods.join("_Link_C")).is_err());
        assert!(lib.join("C").join("x.txt").is_file());
    }
}
