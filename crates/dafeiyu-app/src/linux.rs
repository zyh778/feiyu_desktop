use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;

use anyhow::{ensure, Context, Result};
use dafeiyu_core::displays::Rect;
use dafeiyu_core::physics::{DragSample, TRAIL_KEEP_MS};
use dafeiyu_platform::MonitorInfo;
use gtk::prelude::*;
use gtk::{cairo, gdk, glib};
use tao::platform::unix::WindowExtUnix;
use tao::window::Window;

/// 便携版首次启动时补齐用户菜单，不遮盖系统安装项或用户自建入口。
pub fn register_application(executable: &Path, assets: &Path) -> Result<()> {
    let relative = "applications/dafeiyu.desktop";
    if glib::system_data_dirs()
        .iter()
        .any(|dir| dir.join(relative).is_file())
    {
        return Ok(());
    }
    let entry = glib::user_data_dir().join(relative);
    let marker = "X-Dafeiyu-Portable=true";
    let previous = fs::read_to_string(&entry).unwrap_or_default();
    if entry.is_symlink() || (entry.exists() && !previous.lines().any(|line| line == marker)) {
        return Ok(());
    }

    // Exec 先按命令参数引用，再由 KeyFile 转义桌面文件中的反斜杠。
    let path = executable.to_str().context("程序路径不是 UTF-8")?;
    ensure!(!path.contains(['\n', '\r']), "程序路径包含换行符");
    let quoted = path
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('`', "\\`")
        .replace('$', "\\$")
        .replace('%', "%%");
    let file = glib::KeyFile::new();
    let group = "Desktop Entry";
    file.set_string(group, "Type", "Application");
    file.set_string(group, "Name", "大肥鱼");
    file.set_string(group, "Exec", &format!("\"{quoted}\" --settings"));
    file.set_string(group, "Icon", &assets.join("logo.png").to_string_lossy());
    file.set_string(group, "Categories", "Game;Amusement;");
    file.set_boolean(group, "Terminal", false);
    file.set_boolean(group, "X-Dafeiyu-Portable", true);
    if file.to_data().as_str() != previous {
        fs::create_dir_all(entry.parent().unwrap())?;
        file.save_to_file(entry)?;
    }
    Ok(())
}

/// GDK 提供逻辑坐标，物理引擎和 XQueryPointer 均使用根窗口物理像素。
fn physical_rect(rect: gdk::Rectangle, scale: f64) -> Rect {
    Rect {
        x: rect.x() as f64 * scale,
        y: rect.y() as f64 * scale,
        width: rect.width() as f64 * scale,
        height: rect.height() as f64 * scale,
    }
}

/// 工作区排除面板和任务栏，完整屏幕矩形仅用于判定邻屏。
pub fn monitors() -> Vec<MonitorInfo> {
    let Some(display) = gdk::Display::default() else {
        return Vec::new();
    };
    (0..display.n_monitors())
        .filter_map(|index| display.monitor(index))
        .map(|monitor| {
            let scale = monitor.scale_factor() as f64;
            MonitorInfo {
                work_area: physical_rect(monitor.workarea(), scale),
                panel: physical_rect(monitor.geometry(), scale),
                is_primary: monitor.is_primary(),
            }
        })
        .collect()
}

/// 快捷问答每次唤起时重新选择鼠标所在屏幕。
pub fn cursor_monitor() -> Option<(Rect, f64)> {
    let display = gdk::Display::default()?;
    let (_, cursor_x, cursor_y) = display.default_seat()?.pointer()?.position();
    let monitor = display.monitor_at_point(cursor_x, cursor_y)?;
    let scale = monitor.scale_factor() as f64;
    Some((physical_rect(monitor.workarea(), scale), scale))
}

/// 按 X11 事件时间保留最近的拖动轨迹，避免渲染耗时被误判为松手前的停顿。
pub fn capture_drag(window: &Window) -> Rc<RefCell<Vec<DragSample>>> {
    let trail = Rc::new(RefCell::new(Vec::<DragSample>::new()));
    let samples = trail.clone();
    window.gtk_window().connect_event(move |widget, event| {
        use gdk::EventType::{ButtonPress, ButtonRelease, MotionNotify};
        match event.event_type() {
            ButtonPress if event.button() == Some(1) => {
                // 低帧率下 GDK 默认会合并连续移动，只在拖动时保留原始采样。
                if let Some(window) = event.window() {
                    window.set_event_compression(false);
                }
                samples.borrow_mut().clear();
            }
            MotionNotify
                if event
                    .state()
                    .is_some_and(|state| state.contains(gdk::ModifierType::BUTTON1_MASK)) => {}
            ButtonRelease if event.button() == Some(1) => {
                if let Some(window) = event.window() {
                    window.set_event_compression(true);
                }
            }
            _ => return glib::Propagation::Proceed,
        }
        if let Some((root_x, root_y)) = event.root_coords() {
            let scale = widget.scale_factor() as f64;
            let time = event.time() as f64;
            let mut samples = samples.borrow_mut();
            samples.retain(|sample| sample.t < time && time - sample.t <= TRAIL_KEEP_MS);
            samples.push(DragSample {
                t: time,
                x: root_x * scale,
                y: root_y * scale,
            });
        }
        glib::Propagation::Proceed
    });
    trail
}

/// 保留最新一帧供 GTK 暴露和重绘事件使用，透明像素也覆盖上一帧。
pub fn attach_canvas(window: &Window) -> Rc<RefCell<Option<cairo::ImageSurface>>> {
    let latest = Rc::new(RefCell::new(None::<cairo::ImageSurface>));
    let frame = latest.clone();
    window.gtk_window().connect_draw(move |_, context| {
        if let Some(surface) = frame.borrow().as_ref() {
            context.set_operator(cairo::Operator::Source);
            if context.set_source_surface(surface, 0.0, 0.0).is_ok() {
                let _ = context.paint();
            }
        }
        glib::Propagation::Stop
    });
    latest
}
