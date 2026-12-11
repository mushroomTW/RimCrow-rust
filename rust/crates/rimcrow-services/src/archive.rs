//! 壓縮包安全解壓（zip / tar.gz），拒絕路徑穿越。

use crate::ServiceError;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// 只接受不含 `..`、根目錄或磁碟代號的相對路徑。
fn safe_relative(name: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for comp in name.components() {
        match comp {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// 解壓 zip 到目標目錄。
pub fn extract_zip(archive: &Path, dest: &Path) -> Result<(), ServiceError> {
    let file = fs::File::open(archive)?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|e| ServiceError::Other(format!("zip 解析失敗：{e}")))?;
    fs::create_dir_all(dest)?;
    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| ServiceError::Other(format!("zip 讀取失敗：{e}")))?;
        let Some(rel) = entry.enclosed_name().and_then(|p| safe_relative(&p)) else {
            return Err(ServiceError::Other(format!(
                "zip 內含不安全路徑：{}",
                entry.name()
            )));
        };
        let out = dest.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut f = fs::File::create(&out)?;
        std::io::copy(&mut entry, &mut f)?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&out, fs::Permissions::from_mode(mode))?;
        }
    }
    Ok(())
}

/// 解壓 tar.gz 到目標目錄。
pub fn extract_tar_gz(archive: &Path, dest: &Path) -> Result<(), ServiceError> {
    let file = fs::File::open(archive)?;
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
    fs::create_dir_all(dest)?;
    for entry in tar.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.to_path_buf();
        let Some(rel) = safe_relative(&path) else {
            return Err(ServiceError::Other(format!(
                "tar 內含不安全路徑：{}",
                path.display()
            )));
        };
        let kind = entry.header().entry_type();
        if !(kind.is_file() || kind.is_dir()) {
            continue;
        }
        entry.unpack(dest.join(rel))?;
    }
    Ok(())
}

/// 依副檔名解壓 `.zip` / `.tar.gz` / `.tgz`。
pub fn extract_archive(archive: &Path, dest: &Path) -> Result<(), ServiceError> {
    let lower = archive.to_string_lossy().to_lowercase();
    if lower.ends_with(".zip") {
        extract_zip(archive, dest)
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        extract_tar_gz(archive, dest)
    } else {
        Err(ServiceError::Other(format!(
            "不支援的壓縮包格式：{}",
            archive.display()
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::tempdir;

    #[test]
    fn zip_roundtrip_and_rejects_traversal() {
        let dir = tempdir().unwrap();
        let good = dir.path().join("good.zip");
        {
            let mut w = zip::ZipWriter::new(fs::File::create(&good).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            w.start_file("Mod/About/About.xml", opts).unwrap();
            w.write_all(b"<ModMetaData/>").unwrap();
            w.finish().unwrap();
        }
        let out = dir.path().join("out");
        extract_archive(&good, &out).unwrap();
        assert!(out.join("Mod/About/About.xml").is_file());

        let bad = dir.path().join("bad.zip");
        {
            let mut w = zip::ZipWriter::new(fs::File::create(&bad).unwrap());
            w.start_file("../evil.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(b"x").unwrap();
            w.finish().unwrap();
        }
        assert!(extract_archive(&bad, &dir.path().join("out2")).is_err());
        assert!(!dir.path().join("evil.txt").exists());
    }
}
