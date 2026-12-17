//! 调用 Windows API 的部分。只在 Windows 上编译。

pub mod process;
pub mod registry;
pub mod scan;
pub mod services;
pub mod signature;
pub mod tasks;

use mowin_core::normalize::PathEnv;

/// 当前用户的路径环境。
pub fn path_env() -> PathEnv {
    let g = |k: &str| std::env::var(k).unwrap_or_default();
    PathEnv {
        user_profile: g("USERPROFILE"),
        app_data: g("APPDATA"),
        local_app_data: g("LOCALAPPDATA"),
        program_data: g("ProgramData"),
        system_root: g("SystemRoot"),
        program_files: g("ProgramFiles"),
        program_files_x86: g("ProgramFiles(x86)"),
        temp: g("TEMP"),
        user_name: g("USERNAME"),
    }
}

/// 环境变量查找（供 [`crate::cmdline`] 使用）。
pub fn env_lookup(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
