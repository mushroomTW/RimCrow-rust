//! 跨平台系統整合轉出層（實際實作集中於 `rimcrow-platform`）。

pub use rimcrow_platform::{
    DetectedRimWorldPaths, HostsHelperPayload, PlatformError, ProcessMonitorStatus,
    build_elevation_command_spec, check_running_processes, compute_hosts_hmac,
    create_desktop_shortcut, detect_default_rimworld_paths, load_secret, move_to_trash,
    open_in_system, render_updated_hosts_content, run_system_hosts_helper, store_secret,
    system_hosts_path,
};
