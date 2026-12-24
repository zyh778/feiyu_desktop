//! 大肥鱼独立桌面版（Rust 混合架构单进程主入口）：
//! 原生透明桌宠（Win32 UpdateLayeredWindow / Linux X11 32-bit ARGB）+ 原生级联右键菜单
//! + 系统托盘 + 动态全局快捷键 + 本机 axum HTTP/SSE 服务 + 彻底零常驻按需 WebView。

#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

mod behavior;
mod instance;
#[cfg(target_os = "linux")]
mod linux;
mod shortcut_map;

use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, Context, Result};
use dafeiyu_core::config::read_merged_config;
use dafeiyu_core::constants::{CANVAS_H, CANVAS_W, DRAG_THRESHOLD, HIT_BOX};
use dafeiyu_core::displays::{point_in_rect, Rect};
use dafeiyu_core::menu::is_no_mirror_animation;
use dafeiyu_core::paths::{desktop_data_dir, main_config_path};
use dafeiyu_core::physics::{
    estimate_release_velocity, landing_squash, spring_step, squash_scale, throw_step_region,
    ThrowSpace, ThrowState, SQ_DURATION_MS, SQ_SQUASH,
};
#[cfg(not(target_os = "linux"))]
use dafeiyu_core::physics::{DragSample, TRAIL_KEEP_MS};
use dafeiyu_core::sleep::SLEEP_ANIMATION;
use dafeiyu_render::{BubbleOverlay, MemeImage, PetRenderer, RenderState};
use dafeiyu_server::{list_webm_actions, start_server, ServerCommand, ServerInit, ShortcutStatus};
use dafeiyu_video::{PlayRequest, PlaybackEvent, PlayerHandle};
use global_hotkey::{GlobalHotKeyEvent, HotKeyState};
use muda::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
#[cfg(any(target_os = "windows", target_os = "linux"))]
use muda::ContextMenu;
use serde_json::Value;
use tao::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use tao::event::{Event, MouseButton, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::{Icon as WindowIcon, Window, WindowBuilder, WindowId};
use tokio::sync::mpsc;
use tray_icon::Icon as TrayIconImage;
use tray_icon::TrayIconBuilder;
use wry::{WebView, WebViewBuilder};

#[cfg(target_os = "windows")]
use wry::WebViewBuilderExtWindows;

#[cfg(target_os = "windows")]
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};

#[cfg(target_os = "windows")]
use dafeiyu_platform::win32::{
    attach_parent_console_if_needed, configure_assistant_window, configure_pet_window,
    cursor_sample, hide_assistant_window, hide_window, is_window_or_child_focused, monitors,
    prepare_assistant_window_cloaked, reassert_topmost, reveal_assistant_window, set_click_through,
    show_assistant_window_at, show_pet_window, update_assistant_dark_mode, LayeredSurface,
};

#[cfg(target_os = "linux")]
use dafeiyu_platform::x11::X11Helper;
#[cfg(target_os = "linux")]
use gtk::prelude::{Cast, WidgetExt};
#[cfg(target_os = "linux")]
use tao::platform::unix::{WindowBuilderExtUnix, WindowExtUnix};

use crate::behavior::{
    build_pet_context_menu, compute_corner_position, pick_from, pick_next_random_step,
    AssistantResizeDrag, NextRandomAction, PetRuntimeConfig,
};
use crate::instance::{notify_existing_instance, InstanceGuard};
use crate::shortcut_map::HotkeyController;

const ASSISTANT_BRIDGE_SCRIPT: &str = r#"
(() => {
  let pinned = false;
  const shownListeners = [];
  const resetListeners = [];
  const currentTheme = () => document.documentElement.dataset.theme === 'dark' ? 'dark' : 'light';
  const notifyWhenPainted = (cb) => {
    let done = false;
    const t0 = performance.now();
    const finish = (via) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      cb(via, Math.round(performance.now() - t0));
    };
    const timer = setTimeout(() => finish('timeout'), 120);
    requestAnimationFrame(() => requestAnimationFrame(() => finish('raf')));
  };
  window.__dafeiyuNotifyReady = () => {
    notifyWhenPainted((via, ms) => {
      window.ipc.postMessage(JSON.stringify({ type: 'ready', theme: currentTheme(), via, ms }));
    });
  };
  window.__dafeiyuPrepareShow = (seq, mode, needsReset) => {
    if (needsReset) {
      pinned = false;
      for (const fn of resetListeners) { try { fn(); } catch {} }
    }
    if (mode && typeof mode === 'string') {
      const sel = document.getElementById('mode');
      if (sel) sel.value = mode;
    }
    for (const fn of shownListeners) { try { fn(mode); } catch {} }
    notifyWhenPainted((via, ms) => {
      window.ipc.postMessage(JSON.stringify({ type: 'paint-ready', seq, theme: currentTheme(), via, ms }));
    });
  };
  window.__dafeiyuFocusInput = () => {
    const modelPanel = document.getElementById('model-panel');
    const historyPanel = document.getElementById('history-panel');
    const input = document.getElementById('ask-input');
    if (input && (!modelPanel || modelPanel.hidden) && (!historyPanel || historyPanel.hidden)) {
      input.focus();
    }
  };
  window.__dafeiyuOnShown = (mode) => {
    if (mode && typeof mode === 'string') {
      const sel = document.getElementById('mode');
      if (sel) sel.value = mode;
    }
    for (const fn of shownListeners) { try { fn(mode); } catch {} }
  };
  window.__dafeiyuResetSession = () => {
    pinned = false;
    for (const fn of resetListeners) { try { fn(); } catch {} }
  };
  window.__dafeiyuSetPinnedState = (v) => { pinned = v === true; };
  window.assistantBridge = {
    async getPinned() { return pinned; },
    async setPinned(v) {
      pinned = v === true;
      window.ipc.postMessage(JSON.stringify({ type: 'set-pinned', value: pinned }));
      return pinned;
    },
    resize(input) {
      window.ipc.postMessage(JSON.stringify({ type: 'resize', input }));
    },
    close() {
      window.ipc.postMessage(JSON.stringify({ type: 'close' }));
    },
    notifyTheme(theme) {
      window.ipc.postMessage(JSON.stringify({ type: 'theme', theme: theme === 'dark' ? 'dark' : 'light' }));
    },
    onShown(fn) {
      if (typeof fn === 'function') shownListeners.push(fn);
    },
    onReset(fn) {
      if (typeof fn === 'function') resetListeners.push(fn);
    },
  };
  window.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') {
      if (e.defaultPrevented) return;
      const modelPanel = document.getElementById('model-panel');
      const historyPanel = document.getElementById('history-panel');
      if ((modelPanel && !modelPanel.hidden) || (historyPanel && !historyPanel.hidden)) return;
      e.preventDefault();
      window.ipc.postMessage(JSON.stringify({ type: 'close' }));
    }
  });
  // wry 无边框窗口原生标题栏拖动桥接（兼容 Electron 的 -webkit-app-region:drag）
  window.addEventListener('mousedown', (e) => {
    if (e.button !== 0) return;
    const target = e.target;
    if (!target || !target.closest) return;
    if (!target.closest('.titlebar')) return;
    if (target.closest('button, input, select, textarea, a, .model-panel, .history-panel')) return;
    window.ipc.postMessage(JSON.stringify({ type: 'start-drag' }));
  });
})();
"#;

#[cfg(target_os = "windows")]
const ASSISTANT_BG_DARK: (u8, u8, u8, u8) = (19, 27, 39, 255);
#[cfg(target_os = "windows")]
const ASSISTANT_BG_LIGHT: (u8, u8, u8, u8) = (246, 249, 253, 255);
// 禁用 Chromium 原生窗口遮挡检测，使 DWMWA_CLOAK 隐身斗篷下 WebView2 仍可全速完成首帧/重绘提交，揭开即成图零闪烁。
// 设置页与快捷问答页必须共享完全一致的参数，避免同进程 WebView2 环境冲突。
#[cfg(target_os = "windows")]
const WINDOWS_WEBVIEW_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion";

#[cfg(target_os = "windows")]
fn assistant_bg_color(dark: bool) -> (u8, u8, u8, u8) {
    if dark {
        ASSISTANT_BG_DARK
    } else {
        ASSISTANT_BG_LIGHT
    }
}

const BUBBLE_SIDE_PAD: f64 = 110.0;
const BUBBLE_BOTTOM_PAD: f64 = 24.0;
const BUBBLE_AUTO_DISMISS_SEC: u64 = 9;

fn bubble_top_pad(pet_w: f64) -> f64 {
    (pet_w * 0.68).clamp(260.0, 380.0)
}

#[derive(Debug)]
enum AppEvent {
    Video(PlaybackEvent),
    Server(ServerCommand),
    AssistantIpc(String),
    HotKey(GlobalHotKeyEvent),
    PrewarmAssistant,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
struct PendingAssistantShow {
    seq: u64,
    mode: Option<String>,
    requested_at: Instant,
}

#[allow(dead_code)]
struct ManagedWebView {
    window: Window,
    webview: WebView,
    opened_at: Instant,
    visible: bool,
    page_ready: bool,
    needs_reset: bool,
    dark_mode: bool,
    cloaked_prewarm: bool,
    pending_show: Option<PendingAssistantShow>,
}

#[derive(Debug, Clone)]
struct ActiveMove {
    started_at: Instant,
    lead_sec: f64,
    move_duration_sec: f64,
    speed_px_s: f64,
    margin: f64,
}

#[derive(Debug, Clone)]
enum CurrentAnimKind {
    Idle,
    Turn,
    Move(ActiveMove),
    Action,
    Drag,
    Sleep,
}

fn resolve_assets_dir() -> Result<PathBuf> {
    if let Ok(explicit) = env::var("DAFEIYU_ASSETS_DIR") {
        let p = PathBuf::from(explicit);
        if p.join("webm").is_dir() {
            return Ok(p);
        }
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join("assets");
            if candidate.join("webm").is_dir() {
                return Ok(candidate);
            }
        }
    }
    let cwd = env::current_dir()?.join("assets");
    if cwd.join("webm").is_dir() {
        return Ok(cwd);
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    if manifest.join("webm").is_dir() {
        return Ok(manifest);
    }
    Err(anyhow!("未找到 assets/webm 动画目录"))
}

fn load_tray_icon(assets_dir: &Path) -> Result<TrayIconImage> {
    let icon_path = assets_dir.join("tray-icon.png");
    let rgba = image::open(&icon_path)
        .with_context(|| format!("读取托盘图标失败：{}", icon_path.display()))?
        .to_rgba8();
    let (w, h) = rgba.dimensions();
    TrayIconImage::from_rgba(rgba.into_raw(), w, h).map_err(|e| anyhow!("构造托盘图标失败：{e}"))
}

fn load_window_icon(assets_dir: &Path) -> Option<WindowIcon> {
    let icon_path = assets_dir.join("logo.png");
    let rgba = image::open(&icon_path).ok()?.to_rgba8();
    let (w, h) = rgba.dimensions();
    WindowIcon::from_rgba(rgba.into_raw(), w, h).ok()
}

/// Linux 隐藏窗口可能还没有原生 XID，直接把 WebKit 挂到 Tao 的 GTK 容器。
fn build_webview(builder: WebViewBuilder<'_>, window: &Window) -> Result<WebView> {
    #[cfg(target_os = "linux")]
    {
        use wry::WebViewBuilderExtUnix;
        let container = window.default_vbox().context("窗口缺少 GTK 容器")?;
        Ok(builder.build_gtk(container)?)
    }
    #[cfg(not(target_os = "linux"))]
    Ok(builder.build(window)?)
}

fn clamp_pet_to_work_area(x: f64, y: f64, pet_w: f64, pet_h: f64, space: &ThrowSpace, fallback: Rect) -> (f64, f64) {
    let area = space
        .screen_of_box(x, y)
        .and_then(|i| space.areas.get(i).copied())
        .unwrap_or(fallback);
    let max_x = (area.x + area.width - pet_w).max(area.x);
    let max_y = (area.y + area.height - pet_h).max(area.y);
    (x.clamp(area.x, max_x), y.clamp(area.y, max_y))
}

fn target_monitor_for_cursor(
    window: &Window,
    fallback_area: Rect,
) -> (Rect, f64) {
    #[cfg(target_os = "windows")]
    {
        let mons = monitors();
        let cur = cursor_sample();
        let area = cur
            .and_then(|pt| {
                mons.iter()
                    .find(|m| point_in_rect(m.panel, pt.x as f64, pt.y as f64))
                    .map(|m| m.work_area)
            })
            .or_else(|| mons.iter().find(|m| m.is_primary).map(|m| m.work_area))
            .unwrap_or(fallback_area);
        let scale = window
            .available_monitors()
            .find(|m| {
                let p = m.position();
                let s = m.size();
                let r = Rect {
                    x: p.x as f64,
                    y: p.y as f64,
                    width: s.width as f64,
                    height: s.height as f64,
                };
                point_in_rect(r, area.x + area.width * 0.5, area.y + area.height * 0.5)
            })
            .map(|m| m.scale_factor())
            .unwrap_or_else(|| window.scale_factor());
        (area, scale)
    }
    #[cfg(target_os = "linux")]
    {
        linux::cursor_monitor().unwrap_or((fallback_area, window.scale_factor()))
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        (fallback_area, window.scale_factor())
    }
}

fn initial_monitors() -> (Vec<Rect>, Vec<Rect>, Rect) {
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    {
        #[cfg(target_os = "linux")]
        use linux::monitors;
        let mons = monitors();
        let primary = mons
            .iter()
            .find(|m| m.is_primary)
            .or_else(|| mons.first())
            .map(|m| m.work_area)
            .unwrap_or(Rect {
                x: 0.0,
                y: 0.0,
                width: 1920.0,
                height: 1080.0,
            });
        let areas: Vec<Rect> = mons.iter().map(|m| m.work_area).collect();
        let panels: Vec<Rect> = mons.iter().map(|m| m.panel).collect();
        (areas, panels, primary)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let primary = Rect {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
        };
        (vec![primary], vec![primary], primary)
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = env::args().collect();
    #[cfg(target_os = "windows")]
    if args.iter().any(|a| a == "--check" || a == "--poc-smoke") {
        attach_parent_console_if_needed();
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let assets_dir = resolve_assets_dir()?;
    let version = env::var("DAFEIYU_VERSION_OVERRIDE")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());

    if args.iter().any(|a| a == "--check") {
        let actions = list_webm_actions(&assets_dir)?;
        let sample = dafeiyu_video::decode_first_frame(&assets_dir.join("webm/待机呼吸休闲.webm"))?;
        let summary = serde_json::json!({
            "name": "大肥鱼",
            "version": version,
            "runtime": "rust-hybrid",
            "actions": actions.len(),
            "sampleFrame": {
                "width": sample.width,
                "height": sample.height,
                "cornerAlpha": sample.premultiplied_rgba[3]
            },
            "assetsDir": assets_dir,
        });
        println!("{}", serde_json::to_string(&summary)?);
        return Ok(());
    }

    let poc_smoke = args.iter().any(|a| a == "--poc-smoke");
    let open_settings_on_start = args.iter().any(|a| a == "--settings");
    let headless = env::var("DAFEIYU_HEADLESS").ok().as_deref() == Some("1");
    let auto_whisper_env = env::var("DAFEIYU_AUTOWHISPER").ok().as_deref() != Some("0");
    let data_dir = desktop_data_dir();
    let exec_path = env::current_exe().unwrap_or_else(|_| PathBuf::from("dafeiyu"));

    // 非冒烟/非无界面模式下检测单实例，避免重复拉起桌宠
    if !poc_smoke && !headless && notify_existing_instance(&data_dir) {
        tracing::info!("检测到运行中的大肥鱼实例，已唤醒其设置窗口");
        return Ok(());
    }

    // 在创建线程前让 GTK 与 X11 指针采样使用同一套桌面坐标。
    #[cfg(target_os = "linux")]
    if !headless && env::var_os("DISPLAY").is_some() {
        env::set_var("GDK_BACKEND", "x11");
    }
    // 自检、后台接口测试和登录自启不写入应用菜单。
    #[cfg(target_os = "linux")]
    if !headless && !poc_smoke && !args.iter().any(|arg| arg == "--autostart") {
        if let Err(err) = linux::register_application(&exec_path, &assets_dir) {
            tracing::warn!("注册应用菜单失败：{err}");
        }
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<ServerCommand>();
    let server_handle = rt.block_on(start_server(ServerInit {
        assets_dir: assets_dir.clone(),
        data_dir: data_dir.clone(),
        exec_path,
        version: version.clone(),
        auto_whisper: auto_whisper_env,
        initial_shortcut_status: ShortcutStatus::default(),
        cmd_tx,
        headless,
    }))?;
    let server_port = server_handle.port;
    let all_actions = server_handle.actions.clone();
    let _instance_guard = InstanceGuard::write(&data_dir, server_port)?;

    tracing::info!(
        "大肥鱼 Rust 混合架构已启动（v{}）：{} 段动画，本机服务 http://127.0.0.1:{}/desktop",
        version,
        all_actions.len(),
        server_port
    );

    // 无界面隔离模式：只运行本机 HTTP/SSE 后端，收到 /shutdown 或 Ctrl+C 时优雅退出
    if headless {
        rt.block_on(async move {
            loop {
                tokio::select! {
                    cmd = cmd_rx.recv() => {
                        match cmd {
                            Some(ServerCommand::Shutdown) | None => break,
                            Some(ServerCommand::ApplyShortcut { shortcut, reply }) => {
                                let _ = reply.send(Ok(ShortcutStatus {
                                    active_shortcut: shortcut,
                                    registered: false,
                                    error: String::new(),
                                }));
                            }
                            _ => {}
                        }
                    }
                    _ = tokio::signal::ctrl_c() => break,
                }
            }
        });
        return Ok(());
    }

    let event_loop = EventLoopBuilder::<AppEvent>::with_user_event().build();
    let proxy: EventLoopProxy<AppEvent> = event_loop.create_proxy();

    // 全局快捷键事件直达主事件循环，按下即刻唤醒（零 16ms 轮询延迟）
    let hotkey_proxy = proxy.clone();
    GlobalHotKeyEvent::set_event_handler(Some(move |ev| {
        let _ = hotkey_proxy.send_event(AppEvent::HotKey(ev));
    }));

    let server_proxy = proxy.clone();
    rt.spawn(async move {
        while let Some(cmd) = cmd_rx.recv().await {
            let _ = server_proxy.send_event(AppEvent::Server(cmd));
        }
    });

    let app_window_icon = load_window_icon(&assets_dir);

    // 解析初始桌宠配置与显示器工作区
    let mut raw_config: Value = server_handle.config.clone();
    let mut runtime_cfg = PetRuntimeConfig::from_config(&raw_config);
    let (work_areas, panels, primary_area) = initial_monitors();

    let (mut pet_w, mut pet_h) = runtime_cfg.effective_pet_size(primary_area.width);
    let mut top_pad = bubble_top_pad(pet_w);
    let mut canvas_w = (pet_w + BUBBLE_SIDE_PAD * 2.0).round() as u32;
    let mut canvas_h = (pet_h + top_pad + BUBBLE_BOTTOM_PAD).round() as u32;
    let (mut pet_x, mut pet_y) = compute_corner_position(primary_area, pet_w, pet_h, &runtime_cfg);

    let mut pet_wb = WindowBuilder::new()
        .with_title("大肥鱼")
        .with_visible(false)
        .with_decorations(false)
        .with_transparent(!cfg!(target_os = "windows"))
        .with_always_on_top(true)
        .with_resizable(false)
        .with_inner_size(PhysicalSize::new(canvas_w, canvas_h))
        .with_position(PhysicalPosition::new(
            (pet_x - BUBBLE_SIDE_PAD).round() as i32,
            (pet_y - top_pad).round() as i32,
        ));
    #[cfg(target_os = "windows")]
    {
        pet_wb = pet_wb
            .with_skip_taskbar(true)
            .with_undecorated_shadow(false);
    }
    #[cfg(target_os = "linux")]
    {
        pet_wb = pet_wb.with_skip_taskbar(true).with_transparent_draw(false);
    }
    let pet_window = pet_wb.build(&event_loop)?;
    #[cfg(target_os = "linux")]
    let linux_frame = linux::attach_canvas(&pet_window);

    #[cfg(target_os = "windows")]
    let pet_hwnd = {
        let hwnd = pet_window.hwnd();
        configure_pet_window(hwnd);
        show_pet_window(hwnd);
        hwnd
    };
    #[cfg(not(target_os = "windows"))]
    {
        pet_window.set_visible(true);
    }
    #[cfg(target_os = "windows")]
    let mut layered_surface = LayeredSurface::new();

    #[cfg(target_os = "linux")]
    let x11_helper = X11Helper::connect().ok();

    // 完整 106 动作原生级联右键菜单
    let mut pet_sleeping = false;
    let mut pet_menu: Menu = build_pet_context_menu(&raw_config, &all_actions, pet_sleeping);

    // 原生系统托盘（tray-icon）：补齐碎碎念、休息/唤醒、回到初始位置与显隐状态联动
    let tray_menu = Menu::new();
    let tray_settings = MenuItem::with_id("tray:settings", "打开桌宠设置", true, None);
    let tray_assistant = MenuItem::with_id("tray:assistant", "打开快捷问答", true, None);
    let tray_chat = MenuItem::with_id("tray:chat", "和大肥鱼聊天（有记忆）", true, None);
    let tray_whisper = MenuItem::with_id("pet:whisper", "现在碎碎念一句", true, None);
    let tray_sleep = MenuItem::with_id("pet:toggle-sleep", "让桌宠休息", true, None);
    let tray_reset = MenuItem::with_id("pet:reset-pos", "回到初始位置", true, None);
    let tray_show = MenuItem::with_id("tray:show", "显示桌宠", false, None);
    let tray_hide = MenuItem::with_id("tray:hide", "隐藏桌宠", true, None);
    let tray_quit = MenuItem::with_id("tray:quit", "退出大肥鱼", true, None);
    let _ = tray_menu.append_items(&[
        &tray_settings,
        &tray_assistant,
        &tray_chat,
        &PredefinedMenuItem::separator(),
        &tray_whisper,
        &tray_sleep,
        &tray_reset,
        &PredefinedMenuItem::separator(),
        &tray_show,
        &tray_hide,
        &PredefinedMenuItem::separator(),
        &tray_quit,
    ]);
    let _tray = if !poc_smoke {
        load_tray_icon(&assets_dir).ok().and_then(|icon| {
            TrayIconBuilder::new()
                .with_tooltip("大肥鱼")
                .with_icon(icon)
                .with_menu(Box::new(tray_menu))
                .build()
                .ok()
        })
    } else {
        None
    };

    // 动态全局快捷键管理器（PoC 冒烟使用罕见组合键避免干扰真实桌面）
    let mut hotkey_ctrl = HotkeyController::new();
    let initial_shortcut = if poc_smoke {
        "Control+Alt+Shift+F11".to_string()
    } else {
        server_handle.app_settings.assistant_shortcut.clone()
    };
    let initial_shortcut_status = hotkey_ctrl.register_initial(&initial_shortcut);
    let hotkey_registered = initial_shortcut_status.registered;
    server_handle.update_shortcut_status(initial_shortcut_status);

    // 启动后台纯 Rust VP9+Alpha 解码线程
    let video_proxy = proxy.clone();
    let player = PlayerHandle::spawn(move |ev| {
        let _ = video_proxy.send_event(AppEvent::Video(ev));
    });
    let mut play_seq: u64 = 1;
    let initial_idle = runtime_cfg.default_idle().to_string();
    player.play(PlayRequest {
        id: play_seq,
        path: assets_dir.join("webm").join(format!("{initial_idle}.webm")),
        looping: poc_smoke,
    });
    let mut current_anim_kind = CurrentAnimKind::Idle;

    // 内嵌上首软糖体.ttf 已随二进制打包，不再扫描系统字体目录
    let mut renderer = PetRenderer::new(None);
    let mut meme_cache: HashMap<String, MemeImage> = HashMap::new();
    let meme_assets_dir = assets_dir.clone();
    let mut load_meme = move |name: &str| -> Option<MemeImage> {
        if let Some(img) = meme_cache.get(name) {
            return Some(img.clone());
        }
        let path = meme_assets_dir.join("memes").join(format!("{name}.png"));
        if let Ok(img) = MemeImage::from_png_file(&path) {
            meme_cache.insert(name.to_string(), img.clone());
            return Some(img);
        }
        None
    };

    let mut facing_right = false;
    let mut squash_start: Option<(Instant, f64)> = None;
    let mut bubble_text: Option<String> = if poc_smoke {
        Some("Rust 原生透明桌宠运行中！".to_string())
    } else {
        None
    };
    let mut bubble_meme: Option<MemeImage> = if poc_smoke {
        load_meme("可爱")
    } else {
        None
    };
    let mut bubble_shown_at: Option<Instant> = bubble_text.as_ref().map(|_| Instant::now());
    let mut bubble_shrink_start: Option<Instant> = None;
    let mut last_bubble_rect: Option<Rect> = None;
    let mut pet_visible = true;

    // 物理空间、拖拽、甩抛与随机种子
    let build_throw_space = move |w: f64| -> ThrowSpace {
        let side_allow = (HIT_BOX.x0 / CANVAS_W) * w;
        ThrowSpace::new(work_areas.clone(), Some(panels.clone()), w, side_allow)
    };
    let mut throw_space = build_throw_space(pet_w);
    let mut dragging = false;
    let mut drag_moved = false;
    let mut drag_start_cursor = (0.0_f64, 0.0_f64);
    let mut drag_grab_offset = (0.0_f64, 0.0_f64);
    let mut drag_vel = (0.0_f64, 0.0_f64);
    #[cfg(target_os = "linux")]
    let native_trail = linux::capture_drag(&pet_window);
    #[cfg(not(target_os = "linux"))]
    let mut drag_trail: Vec<DragSample> = Vec::new();
    let mut throw_state: Option<(ThrowState, Option<usize>)> = None;
    let mut last_tick = Instant::now();
    let mut last_topmost = Instant::now();
    let mut last_whisper_at = Instant::now();
    let started_at = Instant::now();
    let mut rng_seed: u64 = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0xCAFE_BABE);

    // 设置页按需创建、关闭销毁；快捷问答预热常驻隐藏以实现快捷键零卡顿秒开
    let mut settings_wv: Option<ManagedWebView> = None;
    let mut assistant_wv: Option<ManagedWebView> = None;
    let mut assistant_prewarm_requested = false;
    let mut assistant_pinned = false;
    let mut assistant_size: (u32, u32) = (620, 310);
    let mut assistant_resize: Option<AssistantResizeDrag> = None;
    let mut assistant_show_seq: u64 = 0;

    // 自动化冒烟统计
    let mut smoke_frames_presented: u32 = 0;
    let mut smoke_render_total_ms: f64 = 0.0;
    let mut smoke_webview_requested = false;
    let mut smoke_webview_opened = false;
    let mut smoke_webview_destroyed = false;
    let mut smoke_webview_opened_at: Option<Instant> = None;

    let settings_icon = app_window_icon.clone();
    let open_settings_window =
        move |target: &tao::event_loop::EventLoopWindowTarget<AppEvent>,
              slot: &mut Option<ManagedWebView>| {
            if let Some(existing) = slot.as_ref() {
                existing.window.set_minimized(false);
                existing.window.set_visible(true);
                existing.window.set_focus();
                return;
            }
            let mut wb = WindowBuilder::new()
                .with_title("大肥鱼 · 桌宠设置")
                .with_visible(false)
                .with_inner_size(LogicalSize::new(1080.0, 860.0))
                .with_window_icon(settings_icon.clone());
            #[cfg(target_os = "windows")]
            {
                wb = wb.with_taskbar_icon(settings_icon.clone());
            }
            if let Ok(win) = wb.build(target).inspect_err(|err| tracing::error!("设置窗口创建失败：{err}")) {
                let url = format!("http://127.0.0.1:{server_port}/desktop");
                let mut wvb = WebViewBuilder::new().with_url(&url);
                #[cfg(target_os = "windows")]
                {
                    wvb = wvb.with_additional_browser_args(WINDOWS_WEBVIEW_ARGS);
                }
                if let Ok(wv) = build_webview(wvb, &win).inspect_err(|err| tracing::error!("设置页面创建失败：{err}")) {
                    win.set_visible(true);
                    win.set_focus();
                    *slot = Some(ManagedWebView {
                        window: win,
                        webview: wv,
                        opened_at: Instant::now(),
                        visible: true,
                        page_ready: true,
                        needs_reset: false,
                        dark_mode: false,
                        cloaked_prewarm: false,
                        pending_show: None,
                    });
                }
            }
        };

    let assistant_icon = app_window_icon.clone();
    let create_assistant_webview = move |target: &tao::event_loop::EventLoopWindowTarget<AppEvent>,
                                         size: (u32, u32),
                                         pinned_state: bool,
                                         mode: Option<&str>,
                                         show_now: bool,
                                         show_seq: &mut u64,
                                         ipc_proxy: &EventLoopProxy<AppEvent>|
          -> Option<ManagedWebView> {
        let mut wb = WindowBuilder::new()
            .with_title("大肥鱼 · 快捷问答")
            .with_visible(false)
            .with_decorations(false)
            .with_transparent(!cfg!(target_os = "windows"))
            .with_resizable(false)
            .with_always_on_top(true)
            .with_inner_size(LogicalSize::new(size.0 as f64, size.1 as f64))
            .with_window_icon(assistant_icon.clone());
        #[cfg(target_os = "windows")]
        {
            wb = wb
                .with_undecorated_shadow(false)
                .with_skip_taskbar(true)
                .with_background_color(ASSISTANT_BG_LIGHT);
        }
        let win = wb.build(target).inspect_err(|err| tracing::error!("快捷问答窗口创建失败：{err}")).ok()?;
        let (area, scale) = target_monitor_for_cursor(&win, primary_area);
        let phys_w = (size.0 as f64 * scale).round() as i32;
        let phys_h = (size.1 as f64 * scale).round() as i32;
        let px = (area.x + (area.width - phys_w as f64) * 0.5).round() as i32;
        let py = (area.y + (area.height - phys_h as f64) * 0.5).round() as i32;

        #[cfg(target_os = "windows")]
        let is_dark = win.theme() == tao::window::Theme::Dark;
        #[cfg(not(target_os = "windows"))]
        let is_dark = false;

        #[cfg(target_os = "windows")]
        {
            let bg = assistant_bg_color(is_dark);
            win.set_background_color(Some(bg));
            configure_assistant_window(win.hwnd(), is_dark, false);
            // 无论预热还是首次冷启动，均先在 DWMWA_CLOAK 隐身斗篷下就位并激活 WebView2 首帧渲染，杜绝白屏/错位闪烁
            prepare_assistant_window_cloaked(win.hwnd(), px, py, phys_w, phys_h, is_dark);
        }
        #[cfg(not(target_os = "windows"))]
        {
            win.set_outer_position(PhysicalPosition::new(px, py));
            win.set_inner_size(LogicalSize::new(size.0 as f64, size.1 as f64));
        }

        let url = match mode {
            Some(m) if !m.is_empty() => {
                format!("http://127.0.0.1:{server_port}/desktop/assistant?mode={m}")
            }
            _ => format!("http://127.0.0.1:{server_port}/desktop/assistant"),
        };
        let tx = ipc_proxy.clone();
        let edge_flag = if cfg!(target_os = "windows") { "true" } else { "false" };
        let init_script = format!(
            "window.__dafeiyuEdgeToEdge = {edge_flag};\n{ASSISTANT_BRIDGE_SCRIPT}\nwindow.__dafeiyuSetPinnedState({});",
            if pinned_state { "true" } else { "false" }
        );
        let mut wvb = WebViewBuilder::new()
            .with_url(&url)
            .with_focused(false)
            .with_initialization_script_for_main_only(&init_script, true)
            .with_ipc_handler(move |req| {
                let _ = tx.send_event(AppEvent::AssistantIpc(req.body().clone()));
            });
        #[cfg(target_os = "windows")]
        {
            wvb = wvb
                .with_background_color(assistant_bg_color(is_dark))
                .with_additional_browser_args(WINDOWS_WEBVIEW_ARGS);
        }
        #[cfg(not(target_os = "windows"))]
        {
            wvb = wvb.with_transparent(true);
        }
        let wv = build_webview(wvb, &win).inspect_err(|err| tracing::error!("快捷问答页面创建失败：{err}")).ok()?;
        #[cfg(target_os = "windows")]
        let (pending_show, visible_now) = {
            let pending = if show_now {
                *show_seq += 1;
                Some(PendingAssistantShow {
                    seq: *show_seq,
                    mode: mode.map(String::from),
                    requested_at: Instant::now(),
                })
            } else {
                None
            };
            (pending, false)
        };
        #[cfg(not(target_os = "windows"))]
        let (pending_show, visible_now) = {
            let _ = show_seq;
            if show_now {
                win.set_visible(true);
                win.set_focus();
                let _ = wv.set_visible(true);
                let _ = wv.focus();
            } else {
                let _ = wv.set_visible(false);
            }
            (None, show_now)
        };
        Some(ManagedWebView {
            window: win,
            webview: wv,
            opened_at: Instant::now(),
            visible: visible_now,
            page_ready: false,
            needs_reset: false,
            dark_mode: is_dark,
            cloaked_prewarm: cfg!(target_os = "windows"),
            pending_show,
        })
    };

    let open_assistant_window =
        move |target: &tao::event_loop::EventLoopWindowTarget<AppEvent>,
              slot: &mut Option<ManagedWebView>,
              size: (u32, u32),
              pinned_state: bool,
              mode: Option<&str>,
              show_now: bool,
              show_seq: &mut u64,
              ipc_proxy: &EventLoopProxy<AppEvent>| {
            if let Some(existing) = slot.as_mut() {
                if !show_now {
                    return;
                }
                let (area, scale) = target_monitor_for_cursor(&existing.window, primary_area);
                let phys_w = (size.0 as f64 * scale).round() as i32;
                let phys_h = (size.1 as f64 * scale).round() as i32;
                let px = (area.x + (area.width - phys_w as f64) * 0.5).round() as i32;
                let py = (area.y + (area.height - phys_h as f64) * 0.5).round() as i32;

                #[cfg(target_os = "windows")]
                {
                    if existing.visible {
                        show_assistant_window_at(
                            existing.window.hwnd(),
                            px,
                            py,
                            phys_w,
                            phys_h,
                            existing.dark_mode,
                        );
                        let _ = existing.webview.focus();
                        existing.opened_at = Instant::now();
                        let mode_arg = match mode {
                            Some(m) if !m.is_empty() => format!("{m:?}"),
                            _ => "null".to_string(),
                        };
                        let js = format!(
                            "window.__dafeiyuOnShown && window.__dafeiyuOnShown({mode_arg});"
                        );
                        let _ = existing.webview.evaluate_script(&js);
                        return;
                    }

                    // 窗口当前隐藏：先在隐身斗篷下移至目标位置/尺寸并激活合成，等页面确认重绘完成再单帧揭开
                    *show_seq += 1;
                    let seq = *show_seq;
                    existing.pending_show = Some(PendingAssistantShow {
                        seq,
                        mode: mode.map(String::from),
                        requested_at: Instant::now(),
                    });
                    existing.cloaked_prewarm = true;
                    prepare_assistant_window_cloaked(
                        existing.window.hwnd(),
                        px,
                        py,
                        phys_w,
                        phys_h,
                        existing.dark_mode,
                    );
                    if existing.page_ready {
                        let needs_reset = std::mem::take(&mut existing.needs_reset);
                        let mode_arg = match mode {
                            Some(m) if !m.is_empty() => format!("{m:?}"),
                            _ => "null".to_string(),
                        };
                        let js = format!(
                            "window.__dafeiyuPrepareShow && window.__dafeiyuPrepareShow({seq}, {mode_arg}, {needs_reset});"
                        );
                        let _ = existing.webview.evaluate_script(&js);
                    }
                    return;
                }

                #[cfg(not(target_os = "windows"))]
                {
                    let _ = show_seq;
                    existing.window.set_outer_position(PhysicalPosition::new(px, py));
                    existing.window.set_inner_size(LogicalSize::new(size.0 as f64, size.1 as f64));
                    existing.window.set_visible(true);
                    existing.window.set_focus();
                    let _ = existing.webview.set_visible(true);
                    let _ = existing.webview.focus();
                    existing.visible = true;
                    existing.opened_at = Instant::now();
                    let mode_arg = match mode {
                        Some(m) if !m.is_empty() => format!("{m:?}"),
                        _ => "null".to_string(),
                    };
                    let js =
                        format!("window.__dafeiyuOnShown && window.__dafeiyuOnShown({mode_arg});");
                    let _ = existing.webview.evaluate_script(&js);
                    return;
                }
            }
            *slot = create_assistant_webview(
                target,
                size,
                pinned_state,
                mode,
                show_now,
                show_seq,
                ipc_proxy,
            );
        };

    let pet_win_id: WindowId = pet_window.id();

    event_loop.run(move |event, target, control_flow| {
        *control_flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(16));

        // 统一播放助手（自动处理 noMirror 朝向修正与资产存在性）
        let play_named_anim = |name: &str,
                               looping: bool,
                               kind: CurrentAnimKind,
                               play_seq: &mut u64,
                               facing_right: &mut bool,
                               current_anim_kind: &mut CurrentAnimKind,
                               raw_config: &Value| {
            let path = assets_dir.join("webm").join(format!("{name}.webm"));
            if !path.exists() {
                return;
            }
            if is_no_mirror_animation(raw_config, name) {
                *facing_right = false;
            }
            *play_seq += 1;
            *current_anim_kind = kind;
            player.play(PlayRequest {
                id: *play_seq,
                path,
                looping,
            });
        };

        // 仅在 HandlingMainEvents 阶段轮询菜单与全局快捷键，避免在 MainEventsCleared/Redraw 阶段创建 WebView 触发 tao 0.38 重入。
        if matches!(event, Event::NewEvents(_)) {
        while let Ok(ev) = MenuEvent::receiver().try_recv() {
            let id = ev.id.0.as_str();
            match id {
                "pet:ask" | "tray:assistant" => {
                    open_assistant_window(
                        target,
                        &mut assistant_wv,
                        assistant_size,
                        assistant_pinned,
                        None,
                        true,
                        &mut assistant_show_seq,
                        &proxy,
                    );
                }
                "pet:chat" | "tray:chat" => {
                    open_assistant_window(
                        target,
                        &mut assistant_wv,
                        assistant_size,
                        assistant_pinned,
                        Some("pet"),
                        true,
                        &mut assistant_show_seq,
                        &proxy,
                    );
                }
                "pet:whisper" => {
                    if !pet_sleeping {
                        server_handle.trigger_whisper_in_background();
                    }
                }
                "pet:toggle-sleep" => {
                    pet_sleeping = !pet_sleeping;
                    server_handle.set_sleeping(pet_sleeping);
                    tray_sleep.set_text(if pet_sleeping { "唤醒桌宠" } else { "让桌宠休息" });
                    tray_whisper.set_enabled(!pet_sleeping);
                    pet_menu = build_pet_context_menu(&raw_config, &all_actions, pet_sleeping);
                    if pet_sleeping {
                        throw_state = None;
                        bubble_text = None;
                        bubble_meme = None;
                        play_named_anim(
                            SLEEP_ANIMATION,
                            true,
                            CurrentAnimKind::Sleep,
                            &mut play_seq,
                            &mut facing_right,
                            &mut current_anim_kind,
                            &raw_config,
                        );
                    } else {
                        let idle = runtime_cfg.default_idle().to_string();
                        play_named_anim(
                            &idle,
                            false,
                            CurrentAnimKind::Idle,
                            &mut play_seq,
                            &mut facing_right,
                            &mut current_anim_kind,
                            &raw_config,
                        );
                    }
                }
                "pet:reset-pos" => {
                    throw_state = None;
                    let (nx, ny) =
                        compute_corner_position(primary_area, pet_w, pet_h, &runtime_cfg);
                    pet_x = nx;
                    pet_y = ny;
                }
                "pet:settings" | "tray:settings" => {
                    open_settings_window(target, &mut settings_wv);
                }
                "pet:reload" => {
                    if let Ok(reloaded) = read_merged_config(
                        &assets_dir.join("config.jsonc"),
                        &main_config_path(&data_dir),
                    ) {
                        raw_config = reloaded;
                        runtime_cfg = PetRuntimeConfig::from_config(&raw_config);
                        let (nw, nh) = runtime_cfg.effective_pet_size(primary_area.width);
                        pet_w = nw;
                        pet_h = nh;
                        top_pad = bubble_top_pad(pet_w);
                        canvas_w = (pet_w + BUBBLE_SIDE_PAD * 2.0).round() as u32;
                        canvas_h = (pet_h + top_pad + BUBBLE_BOTTOM_PAD).round() as u32;
                        #[cfg(not(target_os = "windows"))]
                        pet_window.set_inner_size(PhysicalSize::new(canvas_w, canvas_h));
                        throw_space = build_throw_space(pet_w);
                        let (cx, cy) = clamp_pet_to_work_area(pet_x, pet_y, pet_w, pet_h, &throw_space, primary_area);
                        pet_x = cx;
                        pet_y = cy;
                        pet_menu = build_pet_context_menu(&raw_config, &all_actions, pet_sleeping);
                    }
                }
                "tray:show" => {
                    pet_visible = true;
                    tray_show.set_enabled(false);
                    tray_hide.set_enabled(true);
                    #[cfg(target_os = "windows")]
                    show_pet_window(pet_hwnd);
                    #[cfg(not(target_os = "windows"))]
                    pet_window.set_visible(true);
                }
                "tray:hide" => {
                    pet_visible = false;
                    tray_show.set_enabled(true);
                    tray_hide.set_enabled(false);
                    #[cfg(target_os = "windows")]
                    hide_window(pet_hwnd);
                    #[cfg(not(target_os = "windows"))]
                    pet_window.set_visible(false);
                }
                "pet:quit" | "tray:quit" => {
                    *control_flow = ControlFlow::Exit;
                    return;
                }
                _ if id.starts_with("anim:") => {
                    if !pet_sleeping {
                        let name = &id[5..];
                        let looping = name == SLEEP_ANIMATION;
                        play_named_anim(
                            name,
                            looping,
                            CurrentAnimKind::Action,
                            &mut play_seq,
                            &mut facing_right,
                            &mut current_anim_kind,
                            &raw_config,
                        );
                    }
                }
                _ => {}
            }
        }
        }

        match event {
            Event::NewEvents(StartCause::Init) => {
                if open_settings_on_start {
                    open_settings_window(target, &mut settings_wv);
                }
            }
            Event::UserEvent(AppEvent::HotKey(ev)) => {
                if hotkey_ctrl.active_id() == Some(ev.id) && ev.state == HotKeyState::Pressed {
                    open_assistant_window(
                        target,
                        &mut assistant_wv,
                        assistant_size,
                        assistant_pinned,
                        None,
                        true,
                        &mut assistant_show_seq,
                        &proxy,
                    );
                }
            }
            Event::UserEvent(AppEvent::PrewarmAssistant) => {
                if !poc_smoke && assistant_wv.is_none() {
                    open_assistant_window(
                        target,
                        &mut assistant_wv,
                        assistant_size,
                        assistant_pinned,
                        None,
                        false,
                        &mut assistant_show_seq,
                        &proxy,
                    );
                }
            }
            Event::UserEvent(AppEvent::Server(cmd)) => match cmd {
                ServerCommand::OpenSettings => open_settings_window(target, &mut settings_wv),
                ServerCommand::OpenAssistant { mode } => {
                    open_assistant_window(
                        target,
                        &mut assistant_wv,
                        assistant_size,
                        assistant_pinned,
                        mode.as_deref(),
                        true,
                        &mut assistant_show_seq,
                        &proxy,
                    );
                    if poc_smoke && !smoke_webview_opened && assistant_wv.is_some() {
                        smoke_webview_opened = true;
                        smoke_webview_opened_at = Some(Instant::now());
                    }
                }
                ServerCommand::PlayAnim(name) => {
                    if !pet_sleeping {
                        let looping = name == SLEEP_ANIMATION;
                        play_named_anim(
                            &name,
                            looping,
                            CurrentAnimKind::Action,
                            &mut play_seq,
                            &mut facing_right,
                            &mut current_anim_kind,
                            &raw_config,
                        );
                    }
                }
                ServerCommand::ShowBubble { text, meme } => {
                    if !pet_sleeping {
                        bubble_text = Some(text);
                        bubble_meme = meme.as_deref().and_then(&mut load_meme);
                        bubble_shown_at = Some(Instant::now());
                        bubble_shrink_start = None;
                    }
                }
                ServerCommand::SetSleep(sleeping) => {
                    pet_sleeping = sleeping;
                    tray_sleep.set_text(if pet_sleeping { "唤醒桌宠" } else { "让桌宠休息" });
                    tray_whisper.set_enabled(!pet_sleeping);
                    pet_menu = build_pet_context_menu(&raw_config, &all_actions, pet_sleeping);
                    if sleeping {
                        throw_state = None;
                        bubble_text = None;
                        bubble_meme = None;
                        play_named_anim(
                            SLEEP_ANIMATION,
                            true,
                            CurrentAnimKind::Sleep,
                            &mut play_seq,
                            &mut facing_right,
                            &mut current_anim_kind,
                            &raw_config,
                        );
                    } else {
                        let idle = runtime_cfg.default_idle().to_string();
                        play_named_anim(
                            &idle,
                            false,
                            CurrentAnimKind::Idle,
                            &mut play_seq,
                            &mut facing_right,
                            &mut current_anim_kind,
                            &raw_config,
                        );
                    }
                }
                ServerCommand::ConfigUpdated(next_cfg) => {
                    raw_config = next_cfg;
                    runtime_cfg = PetRuntimeConfig::from_config(&raw_config);
                    let (nw, nh) = runtime_cfg.effective_pet_size(primary_area.width);
                    if (nw - pet_w).abs() > 0.5 {
                        pet_w = nw;
                        pet_h = nh;
                        top_pad = bubble_top_pad(pet_w);
                        canvas_w = (pet_w + BUBBLE_SIDE_PAD * 2.0).round() as u32;
                        canvas_h = (pet_h + top_pad + BUBBLE_BOTTOM_PAD).round() as u32;
                        #[cfg(not(target_os = "windows"))]
                        pet_window.set_inner_size(PhysicalSize::new(canvas_w, canvas_h));
                    }
                    throw_space = build_throw_space(pet_w);
                    let (cx, cy) = clamp_pet_to_work_area(pet_x, pet_y, pet_w, pet_h, &throw_space, primary_area);
                    pet_x = cx;
                    pet_y = cy;
                    pet_menu = build_pet_context_menu(&raw_config, &all_actions, pet_sleeping);
                }
                ServerCommand::Reload => {
                    if let Ok(reloaded) = read_merged_config(
                        &assets_dir.join("config.jsonc"),
                        &main_config_path(&data_dir),
                    ) {
                        raw_config = reloaded;
                        runtime_cfg = PetRuntimeConfig::from_config(&raw_config);
                        let (nw, nh) = runtime_cfg.effective_pet_size(primary_area.width);
                        pet_w = nw;
                        pet_h = nh;
                        top_pad = bubble_top_pad(pet_w);
                        canvas_w = (pet_w + BUBBLE_SIDE_PAD * 2.0).round() as u32;
                        canvas_h = (pet_h + top_pad + BUBBLE_BOTTOM_PAD).round() as u32;
                        #[cfg(not(target_os = "windows"))]
                        pet_window.set_inner_size(PhysicalSize::new(canvas_w, canvas_h));
                        throw_space = build_throw_space(pet_w);
                        let (cx, cy) = clamp_pet_to_work_area(pet_x, pet_y, pet_w, pet_h, &throw_space, primary_area);
                        pet_x = cx;
                        pet_y = cy;
                        pet_menu = build_pet_context_menu(&raw_config, &all_actions, pet_sleeping);
                    }
                }
                ServerCommand::ApplyShortcut { shortcut, reply } => {
                    let res = hotkey_ctrl.apply(&shortcut);
                    if let Ok(ref st) = res {
                        server_handle.update_shortcut_status(st.clone());
                    }
                    let _ = reply.send(res);
                }
                ServerCommand::Shutdown => {
                    *control_flow = ControlFlow::Exit;
                    return;
                }
            },
            Event::UserEvent(AppEvent::AssistantIpc(raw)) => {
                if let Ok(msg) = serde_json::from_str::<Value>(&raw) {
                    match msg.get("type").and_then(|v| v.as_str()) {
                        Some("ready") => {
                            let via = msg.get("via").and_then(|v| v.as_str()).unwrap_or("unknown");
                            let ms = msg.get("ms").and_then(|v| v.as_u64()).unwrap_or(0);
                            tracing::debug!(via, ms, "快捷问答首帧预热就绪");
                            if let Some(wv) = assistant_wv.as_mut() {
                                wv.page_ready = true;
                                if let Some(theme) = msg.get("theme").and_then(|v| v.as_str()) {
                                    let dark = theme == "dark";
                                    wv.dark_mode = dark;
                                    #[cfg(target_os = "windows")]
                                    {
                                        let bg = assistant_bg_color(dark);
                                        wv.window.set_background_color(Some(bg));
                                        let _ = wv.webview.set_background_color(bg);
                                        update_assistant_dark_mode(wv.window.hwnd(), dark);
                                    }
                                }
                                #[cfg(target_os = "windows")]
                                {
                                    if let Some(pending) = wv.pending_show.clone() {
                                        let needs_reset = std::mem::take(&mut wv.needs_reset);
                                        let mode_arg = match pending.mode.as_deref() {
                                            Some(m) if !m.is_empty() => format!("{m:?}"),
                                            _ => "null".to_string(),
                                        };
                                        let seq = pending.seq;
                                        let js = format!(
                                            "window.__dafeiyuPrepareShow && window.__dafeiyuPrepareShow({seq}, {mode_arg}, {needs_reset});"
                                        );
                                        let _ = wv.webview.evaluate_script(&js);
                                    } else if !wv.visible && wv.cloaked_prewarm {
                                        hide_assistant_window(wv.window.hwnd());
                                        wv.cloaked_prewarm = false;
                                    }
                                }
                            }
                        }
                        Some("paint-ready") => {
                            let seq = msg.get("seq").and_then(|v| v.as_u64()).unwrap_or(0);
                            let via = msg.get("via").and_then(|v| v.as_str()).unwrap_or("unknown");
                            let ms = msg.get("ms").and_then(|v| v.as_u64()).unwrap_or(0);
                            tracing::debug!(seq, via, ms, "快捷问答重绘就绪，准备揭开隐身斗篷");
                            if let Some(wv) = assistant_wv.as_mut() {
                                if let Some(theme) = msg.get("theme").and_then(|v| v.as_str()) {
                                    let dark = theme == "dark";
                                    wv.dark_mode = dark;
                                    #[cfg(target_os = "windows")]
                                    {
                                        let bg = assistant_bg_color(dark);
                                        wv.window.set_background_color(Some(bg));
                                        let _ = wv.webview.set_background_color(bg);
                                    }
                                }
                                if wv.pending_show.as_ref().is_some_and(|p| p.seq == seq) {
                                    wv.pending_show = None;
                                    wv.cloaked_prewarm = false;
                                    #[cfg(target_os = "windows")]
                                    reveal_assistant_window(wv.window.hwnd(), wv.dark_mode);
                                    let _ = wv.webview.focus();
                                    wv.visible = true;
                                    wv.opened_at = Instant::now();
                                    let _ = wv.webview.evaluate_script(
                                        "window.__dafeiyuFocusInput && window.__dafeiyuFocusInput();",
                                    );
                                }
                            }
                        }
                        Some("theme") => {
                            if let (Some(theme), Some(wv)) =
                                (msg.get("theme").and_then(|v| v.as_str()), assistant_wv.as_mut())
                            {
                                let dark = theme == "dark";
                                wv.dark_mode = dark;
                                #[cfg(target_os = "windows")]
                                {
                                    let bg = assistant_bg_color(dark);
                                    wv.window.set_background_color(Some(bg));
                                    let _ = wv.webview.set_background_color(bg);
                                    update_assistant_dark_mode(wv.window.hwnd(), dark);
                                }
                            }
                        }
                        Some("close") => {
                            assistant_resize = None;
                            assistant_pinned = false;
                            server_handle.clear_assistant_session();
                            if poc_smoke {
                                assistant_wv = None;
                            } else if let Some(wv) = assistant_wv.as_mut() {
                                let logical = wv
                                    .window
                                    .inner_size()
                                    .to_logical::<u32>(wv.window.scale_factor());
                                assistant_size = (logical.width.max(440), logical.height.max(240));
                                wv.pending_show = None;
                                wv.cloaked_prewarm = false;
                                wv.needs_reset = true;
                                let _ = wv.webview.evaluate_script(
                                    "window.__dafeiyuResetSession && window.__dafeiyuResetSession();",
                                );
                                #[cfg(target_os = "windows")]
                                hide_assistant_window(wv.window.hwnd());
                                #[cfg(not(target_os = "windows"))]
                                {
                                    wv.window.set_visible(false);
                                    let _ = wv.webview.set_visible(false);
                                }
                                wv.visible = false;
                            }
                        }
                        Some("set-pinned") => {
                            assistant_pinned =
                                msg.get("value").and_then(|v| v.as_bool()).unwrap_or(false);
                        }
                        Some("start-drag") => {
                            if let Some(wv) = assistant_wv.as_ref() {
                                let _ = wv.window.drag_window();
                            }
                        }
                        Some("resize") => {
                            if let Some(input) = msg.get("input") {
                                let phase = input.get("phase").and_then(|v| v.as_str());
                                match phase {
                                    Some("start") => {
                                        if let Some(wv) = assistant_wv.as_ref() {
                                            let dir = input
                                                .get("direction")
                                                .and_then(|v| v.as_str())
                                                .unwrap_or("se")
                                                .to_string();
                                            let sx = input
                                                .get("x")
                                                .and_then(|v| v.as_f64())
                                                .unwrap_or(0.0);
                                            let sy = input
                                                .get("y")
                                                .and_then(|v| v.as_f64())
                                                .unwrap_or(0.0);
                                            let scale = wv.window.scale_factor();
                                            let pos = wv
                                                .window
                                                .outer_position()
                                                .unwrap_or(PhysicalPosition::new(0, 0))
                                                .to_logical::<f64>(scale);
                                            let sz = wv.window.inner_size().to_logical::<f64>(scale);
                                            assistant_resize = Some(AssistantResizeDrag {
                                                direction: dir,
                                                start_x: sx,
                                                start_y: sy,
                                                orig_x: pos.x,
                                                orig_y: pos.y,
                                                orig_w: sz.width,
                                                orig_h: sz.height,
                                            });
                                        }
                                    }
                                    Some("move") => {
                                        if let (Some(drag), Some(wv)) =
                                            (assistant_resize.as_ref(), assistant_wv.as_ref())
                                        {
                                            let cx = input
                                                .get("x")
                                                .and_then(|v| v.as_f64())
                                                .unwrap_or(drag.start_x);
                                            let cy = input
                                                .get("y")
                                                .and_then(|v| v.as_f64())
                                                .unwrap_or(drag.start_y);
                                            let scale = wv.window.scale_factor();
                                            let (mon_area, _) = target_monitor_for_cursor(&wv.window, primary_area);
                                            let logical_screen = Rect {
                                                x: mon_area.x / scale,
                                                y: mon_area.y / scale,
                                                width: mon_area.width / scale,
                                                height: mon_area.height / scale,
                                            };
                                            let (nx, ny, nw, nh) =
                                                drag.compute(cx, cy, logical_screen);
                                            wv.window.set_outer_position(LogicalPosition::new(nx, ny));
                                            wv.window.set_inner_size(LogicalSize::new(nw, nh));
                                            assistant_size =
                                                (nw.round() as u32, nh.round() as u32);
                                        }
                                    }
                                    Some("end") => {
                                        assistant_resize = None;
                                    }
                                    _ => {}
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Event::UserEvent(AppEvent::Video(PlaybackEvent::Ended(ended_id))) => {
                if ended_id != play_seq || pet_sleeping || dragging || poc_smoke {
                    return;
                }
                // 转向动画结束后翻转朝向
                if matches!(current_anim_kind, CurrentAnimKind::Turn) {
                    facing_right = !facing_right;
                }
                match pick_next_random_step(
                    &runtime_cfg,
                    &raw_config,
                    facing_right,
                    pet_w,
                    &mut rng_seed,
                ) {
                    NextRandomAction::Idle(anim) => {
                        play_named_anim(
                            &anim,
                            false,
                            CurrentAnimKind::Idle,
                            &mut play_seq,
                            &mut facing_right,
                            &mut current_anim_kind,
                            &raw_config,
                        );
                    }
                    NextRandomAction::Turn(anim) => {
                        play_named_anim(
                            &anim,
                            false,
                            CurrentAnimKind::Turn,
                            &mut play_seq,
                            &mut facing_right,
                            &mut current_anim_kind,
                            &raw_config,
                        );
                    }
                    NextRandomAction::Move {
                        anim,
                        dist_px,
                        margin,
                        lead_sec,
                        tail_sec,
                    } => {
                        // 默认移动视频总时长约 10s，扣除起止静止时间后匀速平移
                        let move_dur = (10.0 - lead_sec - tail_sec).max(1.5);
                        let dir = if facing_right { 1.0 } else { -1.0 };
                        let mv = ActiveMove {
                            started_at: Instant::now(),
                            lead_sec,
                            move_duration_sec: move_dur,
                            speed_px_s: dir * (dist_px / move_dur),
                            margin,
                        };
                        play_named_anim(
                            &anim,
                            false,
                            CurrentAnimKind::Move(mv),
                            &mut play_seq,
                            &mut facing_right,
                            &mut current_anim_kind,
                            &raw_config,
                        );
                    }
                    NextRandomAction::Play {
                        anim,
                        force_face_left,
                    } => {
                        if force_face_left {
                            facing_right = false;
                        }
                        play_named_anim(
                            &anim,
                            false,
                            CurrentAnimKind::Action,
                            &mut play_seq,
                            &mut facing_right,
                            &mut current_anim_kind,
                            &raw_config,
                        );
                    }
                }
            }
            Event::WindowEvent {
                window_id,
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if settings_wv.as_ref().is_some_and(|w| w.window.id() == window_id) {
                    settings_wv = None; // 设置页关闭即销毁 WebView，任务栏图标随之消失
                } else if assistant_wv.as_ref().is_some_and(|w| w.window.id() == window_id) {
                    assistant_resize = None;
                    assistant_pinned = false;
                    server_handle.clear_assistant_session();
                    if poc_smoke {
                        assistant_wv = None;
                    } else if let Some(wv) = assistant_wv.as_mut() {
                        let logical = wv
                            .window
                            .inner_size()
                            .to_logical::<u32>(wv.window.scale_factor());
                        assistant_size = (logical.width.max(440), logical.height.max(240));
                        wv.pending_show = None;
                        wv.cloaked_prewarm = false;
                        wv.needs_reset = true;
                        let _ = wv.webview.evaluate_script(
                            "window.__dafeiyuResetSession && window.__dafeiyuResetSession();",
                        );
                        #[cfg(target_os = "windows")]
                        hide_assistant_window(wv.window.hwnd());
                        #[cfg(not(target_os = "windows"))]
                        {
                            wv.window.set_visible(false);
                            let _ = wv.webview.set_visible(false);
                        }
                        wv.visible = false;
                    }
                } else if window_id == pet_win_id {
                    *control_flow = ControlFlow::Exit;
                    return;
                }
            }
            Event::WindowEvent {
                window_id,
                event: WindowEvent::Focused(false),
                ..
            } => {
                if !poc_smoke
                    && !assistant_pinned
                    && assistant_resize.is_none()
                    && assistant_wv.as_ref().is_some_and(|w| {
                        w.visible
                            && w.pending_show.is_none()
                            && w.window.id() == window_id
                            && w.opened_at.elapsed() >= Duration::from_millis(300)
                    })
                {
                    #[cfg(target_os = "windows")]
                    let still_inside = assistant_wv
                        .as_ref()
                        .is_some_and(|w| is_window_or_child_focused(w.window.hwnd()));
                    #[cfg(not(target_os = "windows"))]
                    let still_inside = false;

                    if !still_inside {
                        if let Some(wv) = assistant_wv.as_mut() {
                            let logical = wv
                                .window
                                .inner_size()
                                .to_logical::<u32>(wv.window.scale_factor());
                            assistant_size = (logical.width.max(440), logical.height.max(240));
                            // 失焦仅通过隐身斗篷隐藏父窗口并保留热态 WebView2 合成表面，下次快捷键零闪烁秒开且上下文不丢
                            #[cfg(target_os = "windows")]
                            hide_assistant_window(wv.window.hwnd());
                            #[cfg(not(target_os = "windows"))]
                            {
                                wv.window.set_visible(false);
                                let _ = wv.webview.set_visible(false);
                            }
                            wv.visible = false;
                        }
                    }
                }
            }
            Event::WindowEvent {
                window_id,
                event: WindowEvent::MouseInput { state, button, .. },
                ..
            } if window_id == pet_win_id => {
                #[cfg(target_os = "windows")]
                let cur = cursor_sample()
                    .map(|p| (p.x as f64, p.y as f64))
                    .unwrap_or((0.0, 0.0));
                #[cfg(target_os = "linux")]
                let cur = x11_helper
                    .as_ref()
                    .and_then(|x| x.cursor_sample())
                    .map(|p| (p.x as f64, p.y as f64))
                    .unwrap_or((0.0, 0.0));
                #[cfg(not(any(target_os = "windows", target_os = "linux")))]
                let cur = (0.0, 0.0);

                let local_x = cur.0 - (pet_x - BUBBLE_SIDE_PAD);
                let local_y = cur.1 - (pet_y - top_pad);

                match (button, state) {
                    (MouseButton::Left, tao::event::ElementState::Pressed) => {
                        if let Some(br) = last_bubble_rect {
                            if point_in_rect(br, local_x, local_y) && bubble_shrink_start.is_none()
                            {
                                bubble_shrink_start = Some(Instant::now());
                                return;
                            }
                        }
                        throw_state = None;
                        dragging = true;
                        drag_moved = false;
                        drag_start_cursor = cur;
                        drag_grab_offset = (cur.0 - pet_x, cur.1 - pet_y);
                        drag_vel = (0.0, 0.0);
                        #[cfg(not(target_os = "linux"))]
                        {
                            drag_trail.clear();
                            drag_trail.push(DragSample {
                                t: started_at.elapsed().as_secs_f64() * 1000.0,
                                x: cur.0,
                                y: cur.1,
                            });
                        }
                    }
                    (MouseButton::Left, tao::event::ElementState::Released) if dragging => {
                        dragging = false;
                        // GTK 的按下和松开事件可能同帧送达，轨迹也参与点击与拖动的区分。
                        #[cfg(target_os = "linux")]
                        let drag_trail = native_trail.borrow();
                        #[cfg(target_os = "linux")]
                        let now_ms = drag_trail.last().map_or(0.0, |last| {
                            drag_moved |= drag_trail.iter().any(|point| {
                                (point.x - last.x).hypot(point.y - last.y) >= DRAG_THRESHOLD
                            });
                            last.t
                        });
                        #[cfg(not(target_os = "linux"))]
                        let now_ms = started_at.elapsed().as_secs_f64() * 1000.0;
                        if !drag_moved {
                            if pet_sleeping {
                                // 左键轻点睡眠中的桌宠立即唤醒
                                pet_sleeping = false;
                                server_handle.set_sleeping(false);
                                tray_sleep.set_text("让桌宠休息");
                                tray_whisper.set_enabled(true);
                                pet_menu =
                                    build_pet_context_menu(&raw_config, &all_actions, pet_sleeping);
                                let idle = runtime_cfg.default_idle().to_string();
                                play_named_anim(
                                    &idle,
                                    false,
                                    CurrentAnimKind::Idle,
                                    &mut play_seq,
                                    &mut facing_right,
                                    &mut current_anim_kind,
                                    &raw_config,
                                );
                            } else {
                                squash_start = Some((Instant::now(), SQ_SQUASH));
                                if let Some(click_anim) =
                                    pick_from(&runtime_cfg.click_anims, &mut rng_seed)
                                {
                                    play_named_anim(
                                        &click_anim,
                                        false,
                                        CurrentAnimKind::Action,
                                        &mut play_seq,
                                        &mut facing_right,
                                        &mut current_anim_kind,
                                        &raw_config,
                                    );
                                }
                            }
                        } else {
                            if let Some((vx, vy)) =
                                estimate_release_velocity(&drag_trail, now_ms, runtime_cfg.physics)
                            {
                                // 单屏模式在松手时锁定所在屏幕，飞行途中越过屏缝也不能换屏。
                                let lock_screen = if runtime_cfg.confine_to_screen {
                                    throw_space.screen_of_box(pet_x, pet_y)
                                } else {
                                    None
                                };
                                throw_state = Some((ThrowState {
                                    x: pet_x,
                                    y: pet_y,
                                    vx,
                                    vy,
                                }, lock_screen));
                            }
                            if matches!(current_anim_kind, CurrentAnimKind::Drag) {
                                let target_anim = if pet_sleeping {
                                    SLEEP_ANIMATION.to_string()
                                } else {
                                    runtime_cfg.default_idle().to_string()
                                };
                                play_named_anim(
                                    &target_anim,
                                    pet_sleeping,
                                    if pet_sleeping {
                                        CurrentAnimKind::Sleep
                                    } else {
                                        CurrentAnimKind::Idle
                                    },
                                    &mut play_seq,
                                    &mut facing_right,
                                    &mut current_anim_kind,
                                    &raw_config,
                                );
                            }
                        }
                    }
                    (MouseButton::Right, tao::event::ElementState::Released) => {
                        // GTK 与托盘共用菜单事件处理，右键操作在指针处弹出。
                        #[cfg(target_os = "linux")]
                        pet_menu.show_context_menu_for_gtk_window(pet_window.gtk_window().upcast_ref(), None);
                        #[cfg(target_os = "windows")]
                        unsafe {
                            let _ = pet_menu.show_context_menu_for_hwnd(pet_hwnd, None);
                        }
                    }
                    _ => {}
                }
            }
            Event::MainEventsCleared => {
                let now = Instant::now();
                let dt = (now - last_tick).as_secs_f64().min(0.05);
                last_tick = now;

                // 拖拽物理 + 动态点击穿透
                #[cfg(target_os = "windows")]
                let sample_opt = cursor_sample();
                #[cfg(target_os = "linux")]
                let sample_opt = x11_helper.as_ref().and_then(|x| x.cursor_sample());
                #[cfg(not(any(target_os = "windows", target_os = "linux")))]
                let sample_opt: Option<dafeiyu_platform::PointerSample> = None;

                if let Some(sample) = sample_opt {
                    let cx = sample.x as f64;
                    let cy = sample.y as f64;
                    if dragging {
                        if !sample.left_down {
                            // XQueryPointer 可能早于 GTK 的释放事件，不能抢先丢弃拖拽。
                            #[cfg(not(target_os = "linux"))]
                            {
                                dragging = false;
                            }
                        } else {
                            if !drag_moved
                                && (cx - drag_start_cursor.0).hypot(cy - drag_start_cursor.1)
                                    >= DRAG_THRESHOLD
                            {
                                drag_moved = true;
                                if let Some(drag_anim) = runtime_cfg.default_drag() {
                                    let drag_name = drag_anim.to_string();
                                    play_named_anim(
                                        &drag_name,
                                        true,
                                        CurrentAnimKind::Drag,
                                        &mut play_seq,
                                        &mut facing_right,
                                        &mut current_anim_kind,
                                        &raw_config,
                                    );
                                }
                            }
                            let target_x = cx - drag_grab_offset.0;
                            let target_y = cy - drag_grab_offset.1;
                            if runtime_cfg.physics.drag_spring {
                                drag_vel.0 = spring_step(
                                    drag_vel.0,
                                    pet_x,
                                    target_x,
                                    dt,
                                    runtime_cfg.physics.throw_power,
                                );
                                drag_vel.1 = spring_step(
                                    drag_vel.1,
                                    pet_y,
                                    target_y,
                                    dt,
                                    runtime_cfg.physics.throw_power,
                                );
                                pet_x += drag_vel.0 * dt;
                                pet_y += drag_vel.1 * dt;
                            } else {
                                pet_x = target_x;
                                pet_y = target_y;
                            }
                            #[cfg(not(target_os = "linux"))]
                            {
                                let now_ms = started_at.elapsed().as_secs_f64() * 1000.0;
                                drag_trail.push(DragSample { t: now_ms, x: cx, y: cy });
                                drag_trail.retain(|sample| sample.t >= now_ms - TRAIL_KEEP_MS);
                            }
                        }
                    }

                    let win_x = pet_x - BUBBLE_SIDE_PAD;
                    let win_y = pet_y - top_pad;
                    let hit_rect = Rect {
                        x: pet_x + (HIT_BOX.x0 / CANVAS_W) * pet_w,
                        y: pet_y + (HIT_BOX.y0 / CANVAS_H) * pet_h,
                        width: ((HIT_BOX.x1 - HIT_BOX.x0) / CANVAS_W) * pet_w,
                        height: ((HIT_BOX.y1 - HIT_BOX.y0) / CANVAS_H) * pet_h,
                    };
                    let over_bubble = last_bubble_rect
                        .is_some_and(|br| point_in_rect(br, cx - win_x, cy - win_y));
                    let interactive = dragging || point_in_rect(hit_rect, cx, cy) || over_bubble;
                    #[cfg(target_os = "windows")]
                    set_click_through(pet_hwnd, !interactive);
                    #[cfg(target_os = "linux")]
                    let _ = pet_window.set_ignore_cursor_events(!interactive);
                }

                // 甩抛回弹步进
                if let Some((ts, lock_screen)) = throw_state {
                    let prev_vy = ts.vy;
                    let out =
                        throw_step_region(ts, dt, &throw_space, runtime_cfg.physics, lock_screen);
                    pet_x = out.state.x;
                    pet_y = out.state.y;
                    if out.bounced && prev_vy > 180.0 && out.state.vy <= 0.0 {
                        squash_start = Some((Instant::now(), landing_squash(prev_vy)));
                    }
                    if out.at_rest {
                        throw_state = None;
                    } else {
                        throw_state = Some((out.state, lock_screen));
                    }
                } else if !dragging && !pet_sleeping {
                    // 漫游移动步进（在 lead_sec ~ lead_sec + move_duration_sec 间平滑走动，碰边折返）
                    if let CurrentAnimKind::Move(ref mut mv) = current_anim_kind {
                        let elapsed = mv.started_at.elapsed().as_secs_f64();
                        if elapsed >= mv.lead_sec && elapsed <= mv.lead_sec + mv.move_duration_sec {
                            // 拖到副屏后按该屏工作区折返，避免漫游时跳回主屏。
                            let area = throw_space.screen_of_box(pet_x, pet_y)
                                .map(|index| throw_space.areas[index]).unwrap_or(primary_area);
                            pet_x += mv.speed_px_s * dt;
                            let min_x = area.x + mv.margin;
                            let max_x = (area.x + area.width - pet_w - mv.margin)
                                .max(min_x);
                            if pet_x <= min_x {
                                pet_x = min_x;
                                mv.speed_px_s = mv.speed_px_s.abs();
                                facing_right = true;
                            } else if pet_x >= max_x {
                                pet_x = max_x;
                                mv.speed_px_s = -mv.speed_px_s.abs();
                                facing_right = false;
                            }
                        }
                    }
                }

                // 自动碎碎念定时触发
                if !poc_smoke
                    && auto_whisper_env
                    && runtime_cfg.whisper_enabled
                    && !pet_sleeping
                    && last_whisper_at.elapsed() >= Duration::from_secs(runtime_cfg.whisper_sec)
                {
                    last_whisper_at = Instant::now();
                    server_handle.trigger_whisper_in_background();
                }

                // 气泡超时自动触发柔和收缩关闭
                if !poc_smoke
                    && bubble_text.is_some()
                    && bubble_shrink_start.is_none()
                    && bubble_shown_at
                        .is_some_and(|t| t.elapsed() >= Duration::from_secs(BUBBLE_AUTO_DISMISS_SEC))
                {
                    bubble_shrink_start = Some(Instant::now());
                }

                // 置顶看门狗（每 2 秒）
                #[cfg(target_os = "windows")]
                if pet_visible && last_topmost.elapsed() >= Duration::from_secs(2) {
                    reassert_topmost(pet_hwnd);
                    last_topmost = Instant::now();
                }

                // 挤压弹性与 420ms 气泡收缩动画
                let squash_y = match squash_start {
                    Some((t0, sq)) => {
                        let u = (t0.elapsed().as_secs_f64() * 1000.0) / SQ_DURATION_MS;
                        if u >= 1.0 {
                            squash_start = None;
                            1.0_f32
                        } else {
                            squash_scale(u, sq) as f32
                        }
                    }
                    None => 1.0_f32,
                };
                let bubble_overlay = match (&bubble_text, bubble_shrink_start) {
                    (Some(text), Some(t0)) => {
                        let p = (t0.elapsed().as_secs_f32() / 0.42).min(1.0);
                        if p >= 1.0 {
                            bubble_text = None;
                            bubble_meme = None;
                            bubble_shown_at = None;
                            bubble_shrink_start = None;
                            None
                        } else {
                            Some(BubbleOverlay {
                                text: text.clone(),
                                shrink_progress: p,
                                meme: bubble_meme.clone(),
                            })
                        }
                    }
                    (Some(text), None) => Some(BubbleOverlay {
                        text: text.clone(),
                        shrink_progress: 0.0,
                        meme: bubble_meme.clone(),
                    }),
                    (None, _) => None,
                };

                // 合成并提交透明分层帧
                if pet_visible {
                    if let Some((_id, frame)) = player.latest_frame() {
                        let t0 = Instant::now();
                        let state = RenderState {
                            pet_x: BUBBLE_SIDE_PAD as f32,
                            pet_y: top_pad as f32,
                            pet_w: pet_w as f32,
                            pet_h: pet_h as f32,
                            facing_right,
                            squash_y,
                            bubble: bubble_overlay,
                        };
                        if let Ok(out) = renderer.render(canvas_w, canvas_h, &frame, &state) {
                            last_bubble_rect = out.bubble_rect;
                            #[cfg(target_os = "windows")]
                            if layered_surface
                                .present_bgra(
                                    pet_hwnd,
                                    (pet_x - BUBBLE_SIDE_PAD).round() as i32,
                                    (pet_y - top_pad).round() as i32,
                                    out.width,
                                    out.height,
                                    &out.premultiplied_bgra,
                                )
                                .is_ok()
                            {
                                smoke_frames_presented += 1;
                                smoke_render_total_ms += t0.elapsed().as_secs_f64() * 1000.0;
                            }
                            #[cfg(not(target_os = "windows"))]
                            {
                                // 传递实际帧给 GTK，不能只移动透明窗口就计为上屏。
                                #[cfg(target_os = "linux")]
                                {
                                    let Ok(surface) = gtk::cairo::ImageSurface::create_for_data(
                                        out.premultiplied_bgra, gtk::cairo::Format::ARgb32,
                                        out.width as i32, out.height as i32, out.width as i32 * 4,
                                    ) else { return; };
                                    let scale = pet_window.scale_factor();
                                    surface.set_device_scale(scale, scale);
                                    linux_frame.replace(Some(surface));
                                    pet_window.gtk_window().queue_draw();
                                }
                                pet_window.set_outer_position(PhysicalPosition::new(
                                    (pet_x - BUBBLE_SIDE_PAD).round() as i32,
                                    (pet_y - top_pad).round() as i32,
                                ));
                                smoke_frames_presented += 1;
                                smoke_render_total_ms += t0.elapsed().as_secs_f64() * 1000.0;
                            }
                        }
                    }
                }

                // 快捷问答隐身斗篷兜底守护：防止异常情况下长期停留在隐身预热或待揭开状态
                #[cfg(target_os = "windows")]
                if let Some(wv) = assistant_wv.as_mut() {
                    if let Some(pending) = wv.pending_show.as_ref() {
                        let timeout = if wv.page_ready {
                            Duration::from_millis(180)
                        } else {
                            Duration::from_millis(900)
                        };
                        if pending.requested_at.elapsed() >= timeout {
                            wv.pending_show = None;
                            wv.cloaked_prewarm = false;
                            reveal_assistant_window(wv.window.hwnd(), wv.dark_mode);
                            let _ = wv.webview.focus();
                            wv.visible = true;
                            wv.opened_at = Instant::now();
                            let _ = wv.webview.evaluate_script(
                                "window.__dafeiyuFocusInput && window.__dafeiyuFocusInput();",
                            );
                        }
                    } else if !wv.visible
                        && wv.cloaked_prewarm
                        && wv.opened_at.elapsed() >= Duration::from_secs(3)
                    {
                        hide_assistant_window(wv.window.hwnd());
                        wv.cloaked_prewarm = false;
                    }
                }

                // 桌宠首两帧上屏后异步预热隐藏的快捷问答 WebView，保证首次按快捷键也零卡顿秒开
                if !poc_smoke && !assistant_prewarm_requested && smoke_frames_presented >= 2 {
                    assistant_prewarm_requested = true;
                    let _ = proxy.send_event(AppEvent::PrewarmAssistant);
                }

                // 自动化冒烟验收状态机（通过 UserEvent 异步触发 WebView 创建，确保处于 HandlingMainEvents 状态）
                if poc_smoke {
                    if !smoke_webview_requested && smoke_frames_presented >= 12 {
                        smoke_webview_requested = true;
                        let _ = proxy.send_event(AppEvent::Server(ServerCommand::OpenAssistant {
                            mode: Some("pet".to_string()),
                        }));
                    } else if smoke_webview_opened
                        && !smoke_webview_destroyed
                        && smoke_webview_opened_at
                            .is_some_and(|t| t.elapsed() >= Duration::from_millis(700))
                    {
                        assistant_wv = None;
                        smoke_webview_destroyed = true;
                        let avg_ms = if smoke_frames_presented > 0 {
                            smoke_render_total_ms / smoke_frames_presented as f64
                        } else {
                            0.0
                        };
                        let report = serde_json::json!({
                            "passed": smoke_frames_presented >= 12 && smoke_webview_opened && smoke_webview_destroyed,
                            "runtime": "rust-hybrid",
                            "version": version,
                            "serverPort": server_port,
                            "actions": all_actions.len(),
                            "hotkeyRegistered": hotkey_registered,
                            "framesPresented": smoke_frames_presented,
                            "avgRenderMs": (avg_ms * 100.0).round() / 100.0,
                            "webviewOpened": smoke_webview_opened,
                            "webviewDestroyed": smoke_webview_destroyed,
                        });
                        println!("{}", serde_json::to_string_pretty(&report).unwrap());
                        *control_flow = ControlFlow::Exit;
                        return;
                    } else if started_at.elapsed() >= Duration::from_secs(12) {
                        eprintln!("Rust 冒烟超时：frames={smoke_frames_presented}");
                        std::process::exit(1);
                    }
                }
            }
            _ => {}
        }
    });
}
