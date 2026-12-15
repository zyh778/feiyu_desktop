//! 用户级开机自启管理（与 desktop/autostart.mjs 逐项对齐）：
//! Windows 原生 COM IShellLinkW 写启动文件夹 .lnk（零 PowerShell）；Linux 写 XDG autostart .desktop。

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};

pub const AUTOSTART_MARKER: &str = "X-Dafeiyu-Autostart=true";

#[derive(Debug, Clone)]
pub struct AutostartManager {
    pub available: bool,
    pub entry_file: PathBuf,
    pub exec_path: PathBuf,
}

impl AutostartManager {
    pub fn for_current_system(exec_path: PathBuf) -> Self {
        #[cfg(target_os = "windows")]
        {
            let appdata = env::var("APPDATA")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    dirs::home_dir()
                        .unwrap_or_else(|| PathBuf::from("."))
                        .join("AppData")
                        .join("Roaming")
                });
            let entry_file = appdata
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs")
                .join("Startup")
                .join("dafeiyu.lnk");
            Self {
                available: true,
                entry_file,
                exec_path,
            }
        }
        #[cfg(target_os = "linux")]
        {
            let config_home = env::var("XDG_CONFIG_HOME")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    dirs::home_dir()
                        .unwrap_or_else(|| PathBuf::from("."))
                        .join(".config")
                });
            let entry_file = config_home.join("autostart").join("dafeiyu.desktop");
            Self {
                available: true,
                entry_file,
                exec_path,
            }
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            Self {
                available: false,
                entry_file: PathBuf::new(),
                exec_path,
            }
        }
    }

    pub fn is_enabled(&self) -> bool {
        if !self.available || !self.entry_file.exists() {
            return false;
        }
        let Ok(raw) = fs::read(&self.entry_file) else {
            return false;
        };
        #[cfg(target_os = "windows")]
        {
            let needle: Vec<u8> = AUTOSTART_MARKER
                .encode_utf16()
                .flat_map(|u| u.to_le_bytes())
                .collect();
            raw.windows(needle.len()).any(|w| w == needle.as_slice())
        }
        #[cfg(not(target_os = "windows"))]
        {
            let needle = AUTOSTART_MARKER.as_bytes();
            raw.windows(needle.len()).any(|w| w == needle)
        }
    }

    pub fn apply(&self, enabled: bool) -> Result<bool> {
        if !self.available {
            if enabled {
                bail!("当前系统暂不支持自动启动");
            }
            return Ok(false);
        }
        if self.entry_file.exists() && !self.is_enabled() {
            if enabled {
                bail!("同名登录项已存在，请先检查：{}", self.entry_file.display());
            }
            return Ok(false);
        }
        if !enabled {
            if self.is_enabled() {
                fs::remove_file(&self.entry_file)?;
            }
            return Ok(false);
        }
        if let Some(parent) = self.entry_file.parent() {
            fs::create_dir_all(parent)?;
        }

        #[cfg(target_os = "windows")]
        {
            write_windows_shortcut(&self.entry_file, &self.exec_path)?;
            Ok(true)
        }
        #[cfg(target_os = "linux")]
        {
            let entry = render_xdg_desktop_entry(&self.exec_path);
            fs::write(&self.entry_file, entry)?;
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.entry_file, fs::Permissions::from_mode(0o644));
            Ok(true)
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            Ok(false)
        }
    }
}

pub fn render_xdg_desktop_entry(exec_path: &Path) -> String {
    let raw = exec_path.to_string_lossy();
    let mut escaped = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if matches!(ch, '\\' | '`' | '"' | '$') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    format!(
        "[Desktop Entry]\nType=Application\nName=大肥鱼\nComment=登录桌面后自动启动大肥鱼桌宠\nExec=\"{escaped}\" --autostart\nIcon=dafeiyu\nTerminal=false\nStartupNotify=false\nX-GNOME-Autostart-enabled=true\n{AUTOSTART_MARKER}\n"
    )
}

#[cfg(target_os = "windows")]
fn write_windows_shortcut(shortcut_path: &Path, exec_path: &Path) -> Result<()> {
    use windows::core::{Interface, HSTRING, PCWSTR};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    unsafe {
        let init_hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let should_uninit = init_hr.is_ok();
        let res = (|| -> Result<()> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let target = HSTRING::from(exec_path.as_os_str());
            let args = HSTRING::from("--autostart");
            let desc = HSTRING::from(AUTOSTART_MARKER);
            let workdir = HSTRING::from(
                exec_path
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .as_os_str(),
            );
            link.SetPath(PCWSTR(target.as_ptr()))?;
            link.SetArguments(PCWSTR(args.as_ptr()))?;
            link.SetDescription(PCWSTR(desc.as_ptr()))?;
            link.SetWorkingDirectory(PCWSTR(workdir.as_ptr()))?;

            let persist: IPersistFile = link.cast()?;
            let dest = HSTRING::from(shortcut_path.as_os_str());
            persist.Save(PCWSTR(dest.as_ptr()), true)?;
            Ok(())
        })();
        if should_uninit {
            CoUninitialize();
        }
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_autostart_creates_detects_protects_and_removes() {
        let tmp = std::env::temp_dir().join(format!("dafeiyu-autostart-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let exe = env::current_exe().unwrap();
        let mgr = AutostartManager {
            available: true,
            entry_file: tmp.join("dafeiyu.lnk"),
            exec_path: exe,
        };
        assert!(!mgr.is_enabled());
        mgr.apply(true).unwrap();
        assert!(mgr.is_enabled());
        #[cfg(target_os = "windows")]
        {
            let raw = fs::read(&mgr.entry_file).unwrap();
            for marker in ["--autostart", AUTOSTART_MARKER] {
                let needle: Vec<u8> = marker
                    .encode_utf16()
                    .flat_map(|u| u.to_le_bytes())
                    .collect();
                assert!(
                    raw.windows(needle.len()).any(|w| w == needle.as_slice()),
                    "missing UTF-16LE marker {marker}"
                );
            }
        }
        mgr.apply(false).unwrap();
        assert!(!mgr.entry_file.exists());

        // 同名外部文件不得被覆盖或删除
        fs::write(&mgr.entry_file, "external-startup-entry").unwrap();
        assert!(mgr.apply(true).is_err());
        assert_eq!(fs::read_to_string(&mgr.entry_file).unwrap(), "external-startup-entry");
        let _ = fs::remove_dir_all(&tmp);
    }
}
