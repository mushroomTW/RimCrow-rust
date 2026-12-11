//! SteamCMD 安裝、初始化與工坊批次下載（對應原版 `mgr_steam` / `mgr_steamcmd_core`）。

use crate::ServiceError;
use crate::steam::RIMWORLD_APP_ID;
use regex::Regex;
use std::collections::HashSet;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const STEAMCMD_DOWNLOAD_BATCH_SIZE: usize = 25;
pub const STEAMCMD_DOWNLOAD_IDLE_TIMEOUT: Duration = Duration::from_secs(180);
const STEAMCMD_INIT_TIMEOUT: Duration = Duration::from_secs(300);

/// 依作業系統回傳 SteamCMD 安裝包網址與檔名。
pub fn steamcmd_package() -> (&'static str, &'static str) {
    if cfg!(windows) {
        (
            "https://steamcdn-a.akamaihd.net/client/installer/steamcmd.zip",
            "steamcmd.zip",
        )
    } else if cfg!(target_os = "macos") {
        (
            "https://steamcdn-a.akamaihd.net/client/installer/steamcmd_osx.tar.gz",
            "steamcmd_osx.tar.gz",
        )
    } else {
        (
            "https://steamcdn-a.akamaihd.net/client/installer/steamcmd_linux.tar.gz",
            "steamcmd_linux.tar.gz",
        )
    }
}

pub fn steamcmd_exe(dir: &Path) -> PathBuf {
    dir.join(if cfg!(windows) {
        "steamcmd.exe"
    } else {
        "steamcmd.sh"
    })
}

/// SteamCMD 工坊內容目錄（`steamapps/workshop/content/294100`）。
pub fn steamcmd_mods_path(dir: &Path) -> PathBuf {
    dir.join("steamapps")
        .join("workshop")
        .join("content")
        .join(RIMWORLD_APP_ID.to_string())
}

/// SteamCMD 是否已完成初始化（同原版：存在 `public` 目錄）。
pub fn is_initialized(dir: &Path) -> bool {
    steamcmd_exe(dir).is_file() && dir.join("public").exists()
}

/// 下載並解壓 SteamCMD 安裝包。
pub async fn install_steamcmd(client: &reqwest::Client, dir: &Path) -> Result<(), ServiceError> {
    let (url, filename) = steamcmd_package();
    fs::create_dir_all(dir)?;
    let archive = dir.join(filename);
    crate::network::download_file_atomic(client, url, &archive).await?;
    let result = crate::archive::extract_archive(&archive, dir);
    let _ = fs::remove_file(&archive);
    result?;
    if !steamcmd_exe(dir).is_file() {
        return Err(ServiceError::Other("解壓後找不到 SteamCMD 執行檔".into()));
    }
    Ok(())
}

fn hidden_command(exe: &Path, dir: &Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn wait_with_timeout(
    child: &mut Child,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<std::process::ExitStatus, ServiceError> {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ServiceError::Other("SteamCMD 已取消".into()));
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ServiceError::Other("SteamCMD 執行逾時".into()));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// 初始化：清除殘留（只保留執行檔）後執行 `+quit`，讓 SteamCMD 自行下載相依檔。
pub fn initialize_steamcmd(dir: &Path, cancel: &AtomicBool) -> Result<(), ServiceError> {
    let exe = steamcmd_exe(dir);
    if !exe.is_file() {
        return Err(ServiceError::Other("SteamCMD 尚未安裝".into()));
    }
    let exe_name = exe.file_name().map(|n| n.to_ascii_lowercase());
    for entry in fs::read_dir(dir)?.flatten() {
        if Some(entry.file_name().to_ascii_lowercase()) == exe_name {
            continue;
        }
        let p = entry.path();
        let _ = if p.is_dir() {
            fs::remove_dir_all(&p)
        } else {
            fs::remove_file(&p)
        };
    }
    let mut child = hidden_command(&exe, dir).arg("+quit").spawn()?;
    wait_with_timeout(&mut child, STEAMCMD_INIT_TIMEOUT, cancel)?;
    if !dir.join("public").exists() {
        return Err(ServiceError::Other("SteamCMD 初始化未完成".into()));
    }
    Ok(())
}

/// 讓 SteamCMD 工坊內容目錄以連結指向模組庫，下載結果直接落在模組庫（同原版 root redirect）。
/// 既有的一般目錄內容會先搬到模組庫。
pub fn ensure_content_link(dir: &Path, library_dir: &Path) -> Result<(), ServiceError> {
    let content = steamcmd_mods_path(dir);
    fs::create_dir_all(library_dir)?;
    if crate::mod_links::is_directory_link(&content) {
        let same = matches!(
            (fs::canonicalize(&content), fs::canonicalize(library_dir)),
            (Ok(a), Ok(b)) if a == b
        );
        if same {
            return Ok(());
        }
        crate::mod_links::remove_directory_link(&content)?;
    } else if content.is_dir() {
        for entry in fs::read_dir(&content)?.flatten() {
            let target = library_dir.join(entry.file_name());
            if target.exists() {
                return Err(ServiceError::Other(format!(
                    "模組庫已有同名目錄，無法搬移 SteamCMD 內容：{}",
                    target.display()
                )));
            }
            fs::rename(entry.path(), &target)?;
        }
        fs::remove_dir(&content)?;
    }
    if let Some(parent) = content.parent() {
        fs::create_dir_all(parent)?;
    }
    crate::mod_links::create_directory_link(library_dir, &content)?;
    Ok(())
}

/// 下載結果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SteamCmdDownloadReport {
    pub completed: Vec<String>,
    pub failed: Vec<String>,
    pub cancelled: bool,
}

struct LogState {
    offset: u64,
    completed: HashSet<String>,
    failed: HashSet<String>,
}

/// 消費 `workshop_log.txt` 新增內容，回傳是否有批次層級錯誤。
fn consume_log(log_path: &Path, st: &mut LogState) -> (bool, Option<String>) {
    let Ok(mut f) = fs::File::open(log_path) else {
        return (false, None);
    };
    let size = f.metadata().map(|m| m.len()).unwrap_or(0);
    if st.offset > size {
        st.offset = 0;
    }
    let mut buf = Vec::new();
    if f.seek(SeekFrom::Start(st.offset)).is_err() || f.read_to_end(&mut buf).is_err() {
        return (false, None);
    }
    st.offset += buf.len() as u64;
    if buf.is_empty() {
        return (false, None);
    }
    let success = Regex::new(r"Download item (\d+) result : OK").unwrap();
    let failure = Regex::new(r"Download item (\d+) result : Failure").unwrap();
    let start = Regex::new(r"Download item (\d+) requested by app").unwrap();
    let mut progressed = false;
    let mut batch_error = None;
    for raw in String::from_utf8_lossy(&buf).lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let lower = line.to_lowercase();
        if lower.contains("no room for new profile in vprof thread profile list")
            || lower.contains("missing game files")
            || ((lower.contains("error!")
                || lower.contains("timed out")
                || lower.contains("timeout"))
                && !lower.contains("download item"))
        {
            batch_error = Some(line.to_string());
        }
        if start.is_match(line) {
            progressed = true;
        }
        for c in success.captures_iter(line) {
            let id = c[1].to_string();
            st.failed.remove(&id);
            if st.completed.insert(id) {
                progressed = true;
            }
        }
        for c in failure.captures_iter(line) {
            let id = c[1].to_string();
            if !st.completed.contains(&id) {
                st.failed.insert(id);
                progressed = true;
            }
        }
    }
    (progressed, batch_error)
}

fn write_script(ids: &[String]) -> Result<PathBuf, ServiceError> {
    let mut lines = vec!["login anonymous".to_string()];
    for id in ids {
        lines.push(format!("workshop_download_item {RIMWORLD_APP_ID} {id}"));
    }
    lines.push("quit".into());
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!("steamcmd_{}_{nanos}.txt", std::process::id()));
    fs::write(&path, lines.join("\n") + "\n")?;
    Ok(path)
}

fn run_batch(
    dir: &Path,
    batch: &[String],
    st: &mut LogState,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize),
) -> Result<bool, ServiceError> {
    let script = write_script(batch)?;
    let log_path = dir.join("logs").join("workshop_log.txt");
    st.offset = fs::metadata(&log_path).map(|m| m.len()).unwrap_or(0);
    let mut child = hidden_command(&steamcmd_exe(dir), dir)
        .arg("+runscript")
        .arg(&script)
        .spawn();
    let mut batch_failed = false;
    if let Ok(ref mut child) = child {
        let mut last_progress = Instant::now();
        loop {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                let _ = fs::remove_file(&script);
                return Ok(true);
            }
            let (progressed, err) = consume_log(&log_path, st);
            if progressed {
                last_progress = Instant::now();
                on_progress(st.completed.len());
            }
            if err.is_some() {
                batch_failed = true;
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            if last_progress.elapsed() > STEAMCMD_DOWNLOAD_IDLE_TIMEOUT {
                batch_failed = true;
                st.failed
                    .extend(batch.iter().filter(|i| !st.completed.contains(*i)).cloned());
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            match child.try_wait()? {
                Some(status) => {
                    let (progressed, err) = consume_log(&log_path, st);
                    if progressed {
                        on_progress(st.completed.len());
                    }
                    if err.is_some() || !status.success() {
                        batch_failed = true;
                        if !status.success() {
                            st.failed.extend(
                                batch.iter().filter(|i| !st.completed.contains(*i)).cloned(),
                            );
                        }
                    }
                    break;
                }
                None => std::thread::sleep(Duration::from_millis(200)),
            }
        }
    }
    let _ = fs::remove_file(&script);
    child?;
    Ok(batch_failed)
}

fn retry_batches(
    dir: &Path,
    retry_ids: &[String],
    depth: u8,
    st: &mut LogState,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(usize),
) -> Result<(), ServiceError> {
    if retry_ids.len() <= 1 || depth >= 2 || cancel.load(Ordering::Relaxed) {
        return Ok(());
    }
    let size = if depth == 0 { 10 } else { 1 };
    for batch in retry_ids.chunks(size) {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        run_batch(dir, batch, st, cancel, on_progress)?;
        let remaining: Vec<String> = batch
            .iter()
            .filter(|i| !st.completed.contains(*i))
            .cloned()
            .collect();
        if !remaining.is_empty() && remaining.len() < batch.len() {
            for id in batch {
                if st.completed.contains(id) {
                    st.failed.remove(id);
                }
            }
        }
        if !remaining.is_empty() {
            retry_batches(dir, &remaining, depth + 1, st, cancel, on_progress)?;
        }
    }
    Ok(())
}

/// 以匿名帳號分批下載工坊項目；批次失敗時拆小重試（同原版 25 → 10 → 1）。
/// `on_progress` 收到已完成數量。
pub fn download_workshop_items(
    dir: &Path,
    workshop_ids: &[String],
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(usize, usize),
) -> Result<SteamCmdDownloadReport, ServiceError> {
    if !steamcmd_exe(dir).is_file() {
        return Err(ServiceError::Other("SteamCMD 尚未安裝".into()));
    }
    let mut ids: Vec<String> = Vec::new();
    for raw in workshop_ids {
        let id = raw.trim();
        if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) && !ids.iter().any(|x| x == id)
        {
            ids.push(id.to_string());
        }
    }
    if ids.is_empty() {
        return Err(ServiceError::Other("沒有有效的工坊 ID".into()));
    }
    let total = ids.len();
    let mut st = LogState {
        offset: 0,
        completed: HashSet::new(),
        failed: HashSet::new(),
    };
    let mut progress = |done: usize| on_progress(done.min(total), total);
    for batch in ids.chunks(STEAMCMD_DOWNLOAD_BATCH_SIZE) {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if run_batch(dir, batch, &mut st, cancel, &mut progress)? {
            let retry: Vec<String> = batch
                .iter()
                .filter(|i| !st.completed.contains(*i))
                .cloned()
                .collect();
            retry_batches(dir, &retry, 0, &mut st, cancel, &mut progress)?;
        }
    }
    let completed: Vec<String> = ids
        .iter()
        .filter(|i| st.completed.contains(*i))
        .cloned()
        .collect();
    let failed: Vec<String> = ids
        .iter()
        .filter(|i| !st.completed.contains(*i))
        .cloned()
        .collect();
    Ok(SteamCmdDownloadReport {
        completed,
        failed,
        cancelled: cancel.load(Ordering::Relaxed),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn consume_log_tracks_success_failure_and_errors() {
        let dir = tempdir().unwrap();
        let log = dir.path().join("workshop_log.txt");
        fs::write(&log, "[2026-01-01] [AppID 294100] Download item 111 requested by app\n[2026-01-01] [AppID 294100] Download item 111 result : OK\n[2026-01-01] [AppID 294100] Download item 222 result : Failure\n").unwrap();
        let mut st = LogState {
            offset: 0,
            completed: HashSet::new(),
            failed: HashSet::new(),
        };
        let (progressed, err) = consume_log(&log, &mut st);
        assert!(progressed);
        assert!(err.is_none());
        assert!(st.completed.contains("111"));
        assert!(st.failed.contains("222"));

        let mut f = fs::OpenOptions::new().append(true).open(&log).unwrap();
        std::io::Write::write_all(&mut f, b"ERROR! Not logged on\n").unwrap();
        let (_, err) = consume_log(&log, &mut st);
        assert!(err.is_some());
    }

    #[test]
    fn content_link_points_to_library_and_moves_existing() {
        let dir = tempdir().unwrap();
        let cmd = dir.path().join("steamcmd");
        let lib = dir.path().join("Library");
        let content = steamcmd_mods_path(&cmd);
        fs::create_dir_all(content.join("123")).unwrap();
        fs::write(content.join("123").join("a.txt"), "x").unwrap();
        ensure_content_link(&cmd, &lib).unwrap();
        assert!(lib.join("123").join("a.txt").is_file());
        assert!(crate::mod_links::is_directory_link(&content));
        assert!(content.join("123").join("a.txt").is_file());
        // 重複呼叫為 noop
        ensure_content_link(&cmd, &lib).unwrap();
    }
}
