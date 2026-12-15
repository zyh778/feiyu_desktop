//! 平台原生原语：Windows UpdateLayeredWindow / 点击穿透 / IShellLinkW 自启；Linux X11 ARGB / XQueryPointer / SKIP_TASKBAR。

use dafeiyu_core::displays::Rect;

pub mod autostart;

#[cfg(target_os = "windows")]
pub mod win32;

#[cfg(target_os = "linux")]
pub mod x11;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MonitorInfo {
    pub work_area: Rect,
    pub panel: Rect,
    pub is_primary: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PointerSample {
    pub x: i32,
    pub y: i32,
    pub left_down: bool,
    pub right_down: bool,
}
