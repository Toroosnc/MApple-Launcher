use std::path::PathBuf;

use directories::ProjectDirs;
use sysinfo::System;

pub(crate) fn valid_offline_username(username: &str) -> bool {
    (3..=16).contains(&username.len())
        && username
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

pub(crate) fn detected_ram_mb() -> u64 {
    let mut system = System::new();
    system.refresh_memory();
    system.total_memory() / 1024 / 1024
}

pub(crate) fn maximum_memory_mb(total_ram_mb: u64) -> u16 {
    total_ram_mb.saturating_sub(2048).clamp(512, 16_384) as u16
}

pub(crate) fn recommended_memory_mb_for(total_ram_mb: u64) -> u16 {
    (total_ram_mb / 2).clamp(512, u64::from(maximum_memory_mb(total_ram_mb))) as u16
}

pub(crate) fn application_data_directory() -> Option<PathBuf> {
    ProjectDirs::from("com", "MApple", "MApple Launcher").map(|dirs| dirs.data_dir().to_path_buf())
}

pub(crate) fn minecraft_data_directory() -> Option<PathBuf> {
    application_data_directory().map(|path| path.join("game"))
}
