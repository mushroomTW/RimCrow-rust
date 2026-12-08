//! `backend/platform/` 的 Rust 移植。

#![forbid(unsafe_code)]

/// 對應 `is_windows` (`backend/platform/runtime.py:7`)。
pub fn is_windows() -> Result<bool, String> {
    Ok(cfg!(target_os = "windows"))
}

/// 對應 `is_macos` (`backend/platform/runtime.py:11`)。
pub fn is_macos() -> Result<bool, String> {
    Ok(cfg!(target_os = "macos"))
}

/// 對應 `is_linux` (`backend/platform/runtime.py:15`)。
pub fn is_linux() -> Result<bool, String> {
    Ok(cfg!(target_os = "linux"))
}

/// 對應 `supports_win32_ctypes` (`backend/platform/runtime.py:19`)。
pub fn supports_win32_ctypes() -> Result<bool, String> {
    is_windows()
}

/// 對應 `monitoring_mode` (`backend/platform/runtime.py:23`)。
pub fn monitoring_mode() -> Result<String, String> {
    if is_windows()? {
        Ok("windows".to_string())
    } else {
        Ok("disabled".to_string())
    }
}

/// 對應 `supports_process_monitoring` (`backend/platform/runtime.py:27`)。
pub fn supports_process_monitoring() -> Result<bool, String> {
    Ok(monitoring_mode()? != "disabled")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_flags_consistent() {
        let win = is_windows().unwrap();
        let mac = is_macos().unwrap();
        let lin = is_linux().unwrap();
        assert_eq!(supports_win32_ctypes().unwrap(), win);
        if win {
            assert!(!mac && !lin);
            assert_eq!(monitoring_mode().unwrap(), "windows");
            assert!(supports_process_monitoring().unwrap());
        } else {
            assert_eq!(monitoring_mode().unwrap(), "disabled");
            assert!(!supports_process_monitoring().unwrap());
        }
    }
}
