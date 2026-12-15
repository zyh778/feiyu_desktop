//! 跨平台用户数据目录解析（与 desktop/platform.mjs 逐项对齐）。

use std::env;
use std::path::{Path, PathBuf};

/// 返回大肥鱼用户数据根目录：
/// - 优先 DAFEIYU_DATA_DIR
/// - Windows: %APPDATA%\dafeiyu
/// - Linux/macOS: ${XDG_DATA_HOME:-~/.local/share}/dafeiyu
pub fn desktop_data_dir() -> PathBuf {
    if let Ok(explicit) = env::var("DAFEIYU_DATA_DIR") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = env::var("APPDATA") {
            if !appdata.trim().is_empty() {
                return PathBuf::from(appdata).join("dafeiyu");
            }
        }
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("AppData")
            .join("Roaming")
            .join("dafeiyu")
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(xdg) = env::var("XDG_DATA_HOME") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg).join("dafeiyu");
            }
        }
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".local")
            .join("share")
            .join("dafeiyu")
    }
}

pub fn user_pet_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("dsh-pet")
}

pub fn main_config_path(data_dir: &Path) -> PathBuf {
    user_pet_dir(data_dir).join("main-config.jsonc")
}

pub fn memory_path(data_dir: &Path) -> PathBuf {
    user_pet_dir(data_dir).join("memory.json")
}

pub fn ai_settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join("ai-settings.json")
}

pub fn app_settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join("preferences.json")
}

pub fn assistant_history_path(data_dir: &Path) -> PathBuf {
    data_dir.join("assistant-history.json")
}

pub fn instance_path(data_dir: &Path) -> PathBuf {
    data_dir.join("instance.json")
}
