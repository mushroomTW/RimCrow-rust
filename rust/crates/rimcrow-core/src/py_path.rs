//! CPython 3.11 `ntpath`／`posixpath` 的路徑語意（`normpath`、`expanduser`、`expandvars`、
//! `abspath`），供 `path_utils` 對齊原版 `backend/paths/core.py`。
//!
//! 這些行為曾以 rust-anything 錄製原版 2,345 個案例逐一比對通過；依 ADR-006 改在此以單元測試維護。

use regex::{Captures, Regex};
use std::sync::LazyLock;

pub(crate) fn is_sep(c: char) -> bool {
    c == '\\' || c == '/'
}

/// `ntpath.splitdrive`（回傳切點的位元組索引）。
fn nt_splitdrive(p: &str) -> (&str, &str) {
    let chars: Vec<char> = p.chars().take(2).collect();
    if chars.len() >= 2 {
        let normp = p.replace('/', "\\");
        if normp.starts_with("\\\\") {
            let start = if normp
                .get(..8)
                .is_some_and(|s| s.eq_ignore_ascii_case("\\\\?\\UNC\\"))
            {
                8
            } else {
                2
            };
            let Some(index) = normp[start..].find('\\').map(|i| i + start) else {
                return (p, "");
            };
            let Some(index2) = normp[index + 1..].find('\\').map(|i| i + index + 1) else {
                return (p, "");
            };
            return p.split_at(index2);
        }
        if chars[1] == ':' {
            return p.split_at(chars[0].len_utf8() + 1);
        }
    }
    ("", p)
}

/// `ntpath.normpath`（Python 版實作）；結果為空時回傳 `"."`。
pub(crate) fn nt_normpath(path: &str) -> String {
    let path = path.replace('/', "\\");
    let (drive, rest) = nt_splitdrive(&path);
    let mut prefix = drive.to_string();
    let mut rest = rest;
    if rest.starts_with('\\') {
        prefix.push('\\');
        rest = rest.trim_start_matches('\\');
    }
    let mut comps: Vec<&str> = Vec::new();
    for comp in rest.split('\\') {
        match comp {
            "" | "." => {}
            ".." if comps.last().is_some_and(|c| *c != "..") => {
                comps.pop();
            }
            ".." if comps.is_empty() && prefix.ends_with('\\') => {}
            _ => comps.push(comp),
        }
    }
    let out = prefix + &comps.join("\\");
    if out.is_empty() { ".".into() } else { out }
}

/// `posixpath.normpath`。
pub(crate) fn posix_normpath(path: &str) -> String {
    if path.is_empty() {
        return ".".into();
    }
    let initial = if path.starts_with("//") && !path.starts_with("///") {
        2
    } else {
        usize::from(path.starts_with('/'))
    };
    let mut comps: Vec<&str> = Vec::new();
    for comp in path.split('/') {
        match comp {
            "" | "." => {}
            ".." if initial == 0 && comps.is_empty() || comps.last() == Some(&"..") => {
                comps.push(comp)
            }
            ".." => {
                comps.pop();
            }
            _ => comps.push(comp),
        }
    }
    let out = "/".repeat(initial) + &comps.join("/");
    if out.is_empty() { ".".into() } else { out }
}

pub(crate) fn normpath_for(windows: bool, path: &str) -> String {
    if windows {
        nt_normpath(path)
    } else {
        posix_normpath(path)
    }
}

/// `ntpath.split`。
fn nt_split(p: &str) -> (String, String) {
    let (d, rest) = nt_splitdrive(p);
    let i = rest.rfind(is_sep).map_or(0, |i| i + 1);
    let (head, tail) = rest.split_at(i);
    let stripped = head.trim_end_matches(is_sep);
    let head = if stripped.is_empty() { head } else { stripped };
    (format!("{d}{head}"), tail.to_string())
}

/// 兩段式 `ntpath.join`。
fn nt_join(path: &str, part: &str) -> String {
    let (rd, rp) = nt_splitdrive(path);
    let (mut rd, mut rp) = (rd.to_string(), rp.to_string());
    let (pd, pp) = nt_splitdrive(part);
    if pp.starts_with(is_sep) {
        if !pd.is_empty() || rd.is_empty() {
            rd = pd.to_string();
        }
        rp = pp.to_string();
    } else if !pd.is_empty() && pd != rd && pd.to_lowercase() != rd.to_lowercase() {
        rd = pd.to_string();
        rp = pp.to_string();
    } else {
        if !pd.is_empty() {
            rd = pd.to_string();
        }
        if rp.chars().last().is_some_and(|c| !is_sep(c)) {
            rp.push('\\');
        }
        rp.push_str(pp);
    }
    if rp.chars().next().is_some_and(|c| !is_sep(c)) && !rd.is_empty() && !rd.ends_with(':') {
        return format!("{rd}\\{rp}");
    }
    rd + &rp
}

fn env(name: &str) -> Option<String> {
    if name.is_empty() || name.contains(['=', '\0']) {
        return None;
    }
    std::env::var(name).ok()
}

/// 主機的 `os.path.expanduser`（POSIX 的 `~user` 需查 passwd，維持原字串）。
pub(crate) fn expanduser(path: &str) -> String {
    if !path.starts_with('~') {
        return path.to_string();
    }
    let seps: &[char] = if cfg!(windows) { &['\\', '/'] } else { &['/'] };
    let i = path.find(seps).unwrap_or(path.len());
    if !cfg!(windows) {
        return match env("HOME") {
            Some(home) if i == 1 => {
                let home = home.trim_end_matches('/');
                format!("{}{}", if home.is_empty() { "/" } else { home }, &path[i..])
            }
            _ => path.to_string(),
        };
    }
    let mut userhome = match (env("USERPROFILE"), env("HOMEPATH")) {
        (Some(profile), _) => profile,
        (None, Some(homepath)) => nt_join(&env("HOMEDRIVE").unwrap_or_default(), &homepath),
        (None, None) => return path.to_string(),
    };
    if i != 1 {
        let target_user = &path[1..i];
        let current_user = env("USERNAME");
        if current_user.as_deref() != Some(target_user) {
            let (dir, base) = nt_split(&userhome);
            if current_user.as_deref() != Some(base.as_str()) {
                return path.to_string();
            }
            userhome = nt_join(&dir, target_user);
        }
    }
    userhome + &path[i..]
}

/// 主機的 `os.path.expandvars`（與 CPython 相同的正規式）；未知變數保留原樣。
pub(crate) fn expandvars(path: &str) -> String {
    static NT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"'[^']*'?|%(%|[^%]*%?)|\$(\$|[-A-Za-z0-9_]+|\{[^}]*\}?)")
            .unwrap_or_else(|e| unreachable!("{e}"))
    });
    static POSIX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\$([A-Za-z0-9_]+|\{[^}]*\})").unwrap_or_else(|e| unreachable!("{e}"))
    });
    if !path.contains('$') && !(cfg!(windows) && path.contains('%')) {
        return path.to_string();
    }
    let re = if cfg!(windows) { &*NT } else { &*POSIX };
    re.replace_all(path, |m: &Captures| {
        let whole = m[0].to_string();
        // 對應 `m.lastindex`：最後一個有比對到的群組。
        let Some((index, group)) = (1..m.len())
            .rev()
            .find_map(|i| m.get(i).map(|g| (i, g.as_str())))
        else {
            return whole;
        };
        let name = match (cfg!(windows), index, group) {
            (true, 1, "%") | (true, 2, "$") => return group.to_string(),
            (true, 1, g) => match g.strip_suffix('%') {
                Some(n) => n,
                None => return whole,
            },
            (_, _, g) if g.starts_with('{') => match g[1..].strip_suffix('}') {
                Some(n) => n,
                None => return whole,
            },
            (_, _, g) => g,
        };
        env(name).unwrap_or(whole)
    })
    .into_owned()
}

/// 主機的 `os.path.abspath`：Windows 走 `GetFullPathNameW`，失敗時退回「接上 cwd 再 normpath」。
pub(crate) fn abspath(path: &str) -> String {
    let windows = cfg!(windows);
    let normalized = normpath_for(windows, path);
    if windows
        && !normalized.contains('\0')
        && let Ok(full) = std::path::absolute(&normalized)
    {
        return full.to_string_lossy().into_owned();
    }
    let is_abs = if windows {
        let head: Vec<char> = path
            .chars()
            .take(3)
            .map(|c| if c == '/' { '\\' } else { c })
            .collect();
        head.first() == Some(&'\\') || head.get(1..3) == Some(&[':', '\\'][..])
    } else {
        path.starts_with('/')
    };
    let cwd = std::env::current_dir()
        .map(|d| d.to_string_lossy().into_owned())
        .unwrap_or_default();
    let joined = match (is_abs, windows) {
        (true, _) => path.to_string(),
        (false, true) => nt_join(&cwd, path),
        (false, false) => format!("{}/{path}", cwd.trim_end_matches('/')),
    };
    normpath_for(windows, &joined)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normpath_matches_python() {
        assert_eq!(nt_normpath("C:/a/./b/../c//"), r"C:\a\c");
        assert_eq!(nt_normpath(r"\\srv\share\..\x"), r"\\srv\share\x");
        assert_eq!(nt_normpath(r"\\?\C:\a\..\b"), r"\\?\C:\b");
        assert_eq!(nt_normpath("../a/.."), "..");
        assert_eq!(nt_normpath("C:"), "C:");
        assert_eq!(nt_normpath(""), ".");
        assert_eq!(posix_normpath("//a/../b"), "//b");
        assert_eq!(posix_normpath("///a/./b/"), "/a/b");
        assert_eq!(posix_normpath("../../x/.."), "../..");
    }

    #[test]
    fn expandvars_matches_python() {
        let user = std::env::var("PATH").unwrap_or_default();
        assert_eq!(expandvars("$PATH"), user);
        assert_eq!(expandvars("${PATH}"), user);
        assert_eq!(expandvars("$NOPE_RIMCROW_VAR/x"), "$NOPE_RIMCROW_VAR/x");
        assert_eq!(expandvars("${unclosed"), "${unclosed");
        if cfg!(windows) {
            assert_eq!(expandvars("%PATH%"), user);
            assert_eq!(expandvars("%%"), "%");
            assert_eq!(expandvars("$$"), "$");
            assert_eq!(expandvars("50%"), "50%");
            assert_eq!(expandvars("'$PATH'"), "'$PATH'");
        }
    }

    #[test]
    fn expanduser_and_abspath() {
        assert_eq!(expanduser("no-tilde"), "no-tilde");
        let home = if cfg!(windows) {
            std::env::var("USERPROFILE")
        } else {
            std::env::var("HOME")
        };
        if let Ok(home) = home {
            assert_eq!(expanduser("~"), home);
        }
        let cwd = std::env::current_dir()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let sep = if cfg!(windows) { '\\' } else { '/' };
        assert_eq!(abspath("x"), format!("{cwd}{sep}x"));
        if cfg!(windows) {
            assert_eq!(abspath("C:/a/../b"), r"C:\b");
        } else {
            assert_eq!(abspath("/a/../b"), "/b");
        }
    }
}
