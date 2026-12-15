//! Windows 原生透明分层窗口（UpdateLayeredWindow）、动态点击穿透、多屏枚举与置顶看门狗。

use std::ptr;
use std::sync::atomic::{AtomicIsize, Ordering};

use anyhow::{anyhow, Result};
use dafeiyu_core::displays::Rect;
use windows::core::BOOL;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmFlush, DwmSetWindowAttribute, DWMWCP_ROUND, DWMWA_BORDER_COLOR, DWMWA_CLOAK,
    DWMWA_COLOR_NONE, DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EnumDisplayMonitors, GetDC,
    GetMonitorInfoW, ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, HMONITOR,
    MONITORINFO,
};
use windows::Win32::System::Console::{
    AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CallWindowProcW, DefWindowProcW, GetCursorPos, GetForegroundWindow,
    GetWindowLongPtrW, IsChild, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    UpdateLayeredWindow, GWLP_WNDPROC, GWL_EXSTYLE, GWL_STYLE, HWND_TOPMOST, MONITORINFOF_PRIMARY,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOW,
    SW_SHOWNOACTIVATE, ULW_ALPHA, WM_DPICHANGED, WM_NCCALCSIZE, WNDPROC, WS_BORDER, WS_CAPTION,
    WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_DLGFRAME, WS_EX_APPWINDOW, WS_EX_CLIENTEDGE,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};

use crate::{MonitorInfo, PointerSample};

static PET_ORIG_WNDPROC: AtomicIsize = AtomicIsize::new(0);

/// 拦截桌宠窗口的 WM_DPICHANGED 与 WM_NCCALCSIZE：
/// 防止跨不同 DPI 显示器（例如 150% ↔ 100%）时 tao 按比例缩窄窗体导致桌宠下半身被裁剪。
unsafe extern "system" fn pet_subclass_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_DPICHANGED => LRESULT(0),
        WM_NCCALCSIZE if wparam.0 != 0 => LRESULT(0),
        _ => {
            let orig = PET_ORIG_WNDPROC.load(Ordering::Acquire);
            if orig != 0 {
                let proc_fn: WNDPROC = std::mem::transmute(orig);
                CallWindowProcW(proc_fn, hwnd, msg, wparam, lparam)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
    }
}

/// 配置桌宠 HWND 为纯 WS_POPUP、无任务栏图标（剥离 WS_EX_APPWINDOW）、每像素透明、不可抢焦点的置顶分层窗口。
pub fn configure_pet_window(hwnd_raw: isize) {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let strip_style = (WS_CAPTION.0
            | WS_THICKFRAME.0
            | WS_BORDER.0
            | WS_DLGFRAME.0
            | WS_SYSMENU.0
            | WS_MINIMIZEBOX.0
            | WS_MAXIMIZEBOX.0) as isize;
        let next_style = (style & !strip_style) | ((WS_POPUP.0 | WS_CLIPSIBLINGS.0) as isize);
        let _ = SetWindowLongPtrW(hwnd, GWL_STYLE, next_style);

        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let strip_ex = (WS_EX_APPWINDOW.0 | WS_EX_WINDOWEDGE.0 | WS_EX_CLIENTEDGE.0) as isize;
        let next_ex = (ex_style & !strip_ex)
            | (WS_EX_LAYERED.0 as isize)
            | (WS_EX_TOOLWINDOW.0 as isize)
            | (WS_EX_TOPMOST.0 as isize)
            | (WS_EX_NOACTIVATE.0 as isize);
        let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next_ex);

        if PET_ORIG_WNDPROC.load(Ordering::Acquire) == 0 {
            let prev = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, pet_subclass_wndproc as *const () as isize);
            if prev != 0 {
                PET_ORIG_WNDPROC.store(prev, Ordering::Release);
            }
        }

        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

/// 不抢焦点显示桌宠窗口，确保不会在任务栏产生图标或切换当前前台应用。
pub fn show_pet_window(hwnd_raw: isize) {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let strip_ex = WS_EX_APPWINDOW.0 as isize;
        let next_ex = (ex_style & !strip_ex) | (WS_EX_TOOLWINDOW.0 as isize);
        if next_ex != ex_style {
            let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next_ex);
        }
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        reassert_topmost(hwnd_raw);
    }
}

/// 设置 DWM 隐身斗篷（DWMWA_CLOAK）：窗口保持 WS_VISIBLE 供 WebView2 完成 GPU 合成，但屏幕零像素输出，杜绝显示闪烁。
pub fn set_window_cloaked(hwnd_raw: isize, cloaked: bool) {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        let cloak = BOOL(if cloaked { 1 } else { 0 });
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            &cloak as *const _ as *const _,
            std::mem::size_of_val(&cloak) as u32,
        );
    }
}

/// 同步快捷问答窗的 Win11 暗色边框属性。
pub fn update_assistant_dark_mode(hwnd_raw: isize, dark_mode: bool) {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        let dark_val = BOOL(if dark_mode { 1 } else { 0 });
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_val as *const _ as *const _,
            std::mem::size_of_val(&dark_val) as u32,
        );
    }
}

unsafe fn set_assistant_cloaked_input_flags(hwnd: HWND, cloaked_input: bool) {
    let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
    let transient = (WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0) as isize;
    let next_ex = if cloaked_input {
        ex_style | transient
    } else {
        ex_style & !transient
    };
    if next_ex != ex_style {
        let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next_ex);
    }
}

/// 隐藏指定原生窗口（保留底层 WebView 热态供零延迟秒开）。
pub fn hide_window(hwnd_raw: isize) {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

/// 隐身斗篷关闭/隐藏快捷问答窗：先开启 DWMWA_CLOAK 瞬间从桌面消失，再隐藏 HWND，避免系统关闭过渡动画残影。
pub fn hide_assistant_window(hwnd_raw: isize) {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        let cloak = BOOL(1);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            &cloak as *const _ as *const _,
            std::mem::size_of_val(&cloak) as u32,
        );
        set_assistant_cloaked_input_flags(hwnd, false);
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

/// 在隐身斗篷下将快捷问答窗移至目标屏幕物理位置并激活 WebView2 合成，期间不抢焦点、不截获鼠标、屏幕上完全不可见。
pub fn prepare_assistant_window_cloaked(
    hwnd_raw: isize,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    dark_mode: bool,
) {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        let cloak = BOOL(1);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            &cloak as *const _ as *const _,
            std::mem::size_of_val(&cloak) as u32,
        );
        set_assistant_cloaked_input_flags(hwnd, true);
        let dark_val = BOOL(if dark_mode { 1 } else { 0 });
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_val as *const _ as *const _,
            std::mem::size_of_val(&dark_val) as u32,
        );
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE,
        );
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
}

/// 等 WebView2 首帧/重绘帧已提交至 DWM 后，在单次 VSync 内同步揭开隐身斗篷并置顶获焦，实现零白屏零闪烁秒开。
pub fn reveal_assistant_window(hwnd_raw: isize, dark_mode: bool) {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        let dark_val = BOOL(if dark_mode { 1 } else { 0 });
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_val as *const _ as *const _,
            std::mem::size_of_val(&dark_val) as u32,
        );
        set_assistant_cloaked_input_flags(hwnd, false);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = DwmFlush();
        let uncloak = BOOL(0);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            &uncloak as *const _ as *const _,
            std::mem::size_of_val(&uncloak) as u32,
        );
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE,
        );
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
    }
}

/// 已处于可见状态的快捷问答窗：直接调整位置/尺寸并置顶获焦，不触发隐藏重绘循环。
pub fn show_assistant_window_at(
    hwnd_raw: isize,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    dark_mode: bool,
) {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        set_assistant_cloaked_input_flags(hwnd, false);
        let dark_val = BOOL(if dark_mode { 1 } else { 0 });
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_val as *const _ as *const _,
            std::mem::size_of_val(&dark_val) as u32,
        );
        let uncloak = BOOL(0);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            &uncloak as *const _ as *const _,
            std::mem::size_of_val(&uncloak) as u32,
        );
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE,
        );
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
    }
}

/// 动态开关 Windows 点击穿透（WS_EX_TRANSPARENT）。
pub fn set_click_through(hwnd_raw: isize, ignore_mouse: bool) {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let flag = WS_EX_TRANSPARENT.0 as isize;
        let next = if ignore_mouse { style | flag } else { style & !flag };
        if next != style {
            let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
        }
    }
}

/// 置顶看门狗：避免任务栏或全屏应用把桌宠压到下层。
pub fn reassert_topmost(hwnd_raw: isize) {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/// 在 windows_subsystem = "windows" 下仅对显式 CLI 模式按需附着父终端（双击启动绝不弹黑框）。
pub fn attach_parent_console_if_needed() {
    unsafe {
        let existing = GetStdHandle(STD_OUTPUT_HANDLE).ok();
        let has_valid_stdout = existing.is_some_and(|h| !h.is_invalid() && !h.0.is_null());
        if !has_valid_stdout {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

/// 配置快捷问答无边框窗口：纯 WS_POPUP + 跳过任务栏 + Win11 原生硬件圆角与暗色模式，并可选直接显示（绕过 tao 异步覆写 GWL_STYLE）。
pub fn configure_assistant_window(hwnd_raw: isize, dark_mode: bool, show: bool) {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let strip_style =
            (WS_CAPTION.0 | WS_THICKFRAME.0 | WS_BORDER.0 | WS_DLGFRAME.0 | WS_SYSMENU.0) as isize;
        let next_style =
            (style & !strip_style) | ((WS_POPUP.0 | WS_CLIPCHILDREN.0 | WS_CLIPSIBLINGS.0) as isize);
        let _ = SetWindowLongPtrW(hwnd, GWL_STYLE, next_style);

        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let strip_ex = (WS_EX_WINDOWEDGE.0 | WS_EX_CLIENTEDGE.0 | WS_EX_APPWINDOW.0) as isize;
        let next_ex = (ex_style & !strip_ex) | (WS_EX_TOOLWINDOW.0 as isize);
        let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next_ex);

        let disable_transitions = BOOL(1);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            &disable_transitions as *const _ as *const _,
            std::mem::size_of_val(&disable_transitions) as u32,
        );
        let cloak = BOOL(if show { 0 } else { 1 });
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            &cloak as *const _ as *const _,
            std::mem::size_of_val(&cloak) as u32,
        );
        let dark_val = BOOL(if dark_mode { 1 } else { 0 });
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_val as *const _ as *const _,
            std::mem::size_of_val(&dark_val) as u32,
        );
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const _,
            std::mem::size_of_val(&corner) as u32,
        );
        let border_none = DWMWA_COLOR_NONE;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &border_none as *const _ as *const _,
            std::mem::size_of_val(&border_none) as u32,
        );

        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        if show {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

/// 判断焦点是否仍在目标窗口或其子窗口（例如 WebView2 子 HWND）内，避免点击页内控件触发误失焦。
pub fn is_window_or_child_focused(hwnd_raw: isize) -> bool {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return false;
        }
        fg == hwnd || IsChild(hwnd, fg).as_bool()
    }
}

/// 穿透期间实时读取系统鼠标坐标与左右键按下状态。
pub fn cursor_sample() -> Option<PointerSample> {
    unsafe {
        let mut pt = POINT::default();
        GetCursorPos(&mut pt).ok()?;
        let left_down = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0;
        let right_down = (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0;
        Some(PointerSample {
            x: pt.x,
            y: pt.y,
            left_down,
            right_down,
        })
    }
}

/// 枚举全部显示器的工作区与完整面板矩形（物理像素坐标）。
pub fn monitors() -> Vec<MonitorInfo> {
    unsafe extern "system" fn callback(
        hmon: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let list = &mut *(data.0 as *mut Vec<MonitorInfo>);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut info).as_bool() {
            let w = info.rcWork;
            let p = info.rcMonitor;
            list.push(MonitorInfo {
                work_area: Rect {
                    x: w.left as f64,
                    y: w.top as f64,
                    width: (w.right - w.left) as f64,
                    height: (w.bottom - w.top) as f64,
                },
                panel: Rect {
                    x: p.left as f64,
                    y: p.top as f64,
                    width: (p.right - p.left) as f64,
                    height: (p.bottom - p.top) as f64,
                },
                is_primary: (info.dwFlags & MONITORINFOF_PRIMARY) != 0,
            });
        }
        BOOL(1)
    }

    let mut list = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(callback),
            LPARAM(&mut list as *mut Vec<MonitorInfo> as isize),
        );
    }
    list
}

/// 复用 32-bit DIB Section 的每像素透明提交器，彻底规避 DWM 视频合成黑屏。
pub struct LayeredSurface {
    mem_dc: HDC,
    bitmap: HBITMAP,
    old_obj: HGDIOBJ,
    bits: *mut u8,
    width: u32,
    height: u32,
}

impl Default for LayeredSurface {
    fn default() -> Self {
        Self::new()
    }
}

impl LayeredSurface {
    pub fn new() -> Self {
        Self {
            mem_dc: HDC::default(),
            bitmap: HBITMAP::default(),
            old_obj: HGDIOBJ::default(),
            bits: ptr::null_mut(),
            width: 0,
            height: 0,
        }
    }

    fn ensure_surface(&mut self, width: u32, height: u32) -> Result<()> {
        if self.width == width && self.height == height && !self.bits.is_null() {
            return Ok(());
        }
        self.release();

        unsafe {
            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width as i32,
                    biHeight: -(height as i32), // top-down DIB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut std::ffi::c_void = ptr::null_mut();
            let bitmap = CreateDIBSection(Some(screen_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
            ReleaseDC(None, screen_dc);
            if bits.is_null() {
                let _ = DeleteObject(HGDIOBJ(bitmap.0));
                let _ = DeleteDC(mem_dc);
                return Err(anyhow!("CreateDIBSection 返回空像素指针"));
            }
            let old_obj = SelectObject(mem_dc, HGDIOBJ(bitmap.0));
            self.mem_dc = mem_dc;
            self.bitmap = bitmap;
            self.old_obj = old_obj;
            self.bits = bits as *mut u8;
            self.width = width;
            self.height = height;
        }
        Ok(())
    }

    pub fn present_bgra(
        &mut self,
        hwnd_raw: isize,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        premultiplied_bgra: &[u8],
    ) -> Result<()> {
        let expected = (width as usize) * (height as usize) * 4;
        if premultiplied_bgra.len() != expected {
            return Err(anyhow!(
                "BGRA 缓冲长度不匹配：期望 {expected}，实得 {}",
                premultiplied_bgra.len()
            ));
        }
        self.ensure_surface(width, height)?;
        unsafe {
            ptr::copy_nonoverlapping(premultiplied_bgra.as_ptr(), self.bits, expected);
            let hwnd = HWND(hwnd_raw as *mut _);
            let pt_dst = POINT { x, y };
            let pt_src = POINT { x: 0, y: 0 };
            let size = SIZE {
                cx: width as i32,
                cy: height as i32,
            };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&pt_dst),
                Some(&size),
                Some(self.mem_dc),
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )?;
        }
        Ok(())
    }

    fn release(&mut self) {
        unsafe {
            if !self.mem_dc.is_invalid() {
                if !self.old_obj.is_invalid() {
                    SelectObject(self.mem_dc, self.old_obj);
                }
                if !self.bitmap.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
                }
                let _ = DeleteDC(self.mem_dc);
            }
        }
        self.mem_dc = HDC::default();
        self.bitmap = HBITMAP::default();
        self.old_obj = HGDIOBJ::default();
        self.bits = ptr::null_mut();
        self.width = 0;
        self.height = 0;
    }
}

impl Drop for LayeredSurface {
    fn drop(&mut self) {
        self.release();
    }
}
