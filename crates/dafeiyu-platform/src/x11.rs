//! Linux X11 原生透明帧提交（32-bit ARGB）、实时指针轮询（替代 koffi）与 EWMH 隐藏 Dock。

use anyhow::{anyhow, Result};
use x11rb::connection::Connection;
use x11rb::protocol::shape::{self, SK, SO};
use x11rb::protocol::xproto::{
    AtomEnum, ClipOrdering, ConnectionExt, CreateGCAux, ImageFormat, KeyButMask, PropMode,
    Rectangle, Window,
};
use x11rb::rust_connection::RustConnection;

use crate::PointerSample;

pub struct X11Helper {
    conn: RustConnection,
    root: Window,
}

impl X11Helper {
    pub fn connect() -> Result<Self> {
        let (conn, screen_num) = x11rb::connect(None)?;
        let root = conn.setup().roots[screen_num].root;
        Ok(Self { conn, root })
    }

    /// 穿透期间实时读取 X11 屏幕鼠标位置与左右键掩码。
    pub fn cursor_sample(&self) -> Option<PointerSample> {
        let reply = self.conn.query_pointer(self.root).ok()?.reply().ok()?;
        Some(PointerSample {
            x: reply.root_x as i32,
            y: reply.root_y as i32,
            left_down: reply.mask.contains(KeyButMask::BUTTON1),
            right_down: reply.mask.contains(KeyButMask::BUTTON3),
        })
    }

    /// 写入 EWMH 状态：隐藏 Dock/分页器，按需保持置顶。
    pub fn set_skip_taskbar(&self, window: u32, above: bool) -> Result<()> {
        let net_wm_state = self.intern("_NET_WM_STATE")?;
        let mut atoms = vec![
            self.intern("_NET_WM_STATE_SKIP_TASKBAR")?,
            self.intern("_NET_WM_STATE_SKIP_PAGER")?,
        ];
        if above {
            atoms.push(self.intern("_NET_WM_STATE_ABOVE")?);
        }
        let bytes: Vec<u8> = atoms.into_iter().flat_map(|a| a.to_ne_bytes()).collect();
        self.conn.change_property(
            PropMode::REPLACE,
            window,
            net_wm_state,
            AtomEnum::ATOM,
            32,
            (bytes.len() / 4) as u32,
            &bytes,
        )?;
        self.conn.flush()?;
        Ok(())
    }

    /// 通过 X11 SHAPE 输入区域实现点击穿透。
    pub fn set_click_through(&self, window: u32, ignore_mouse: bool, width: u16, height: u16) -> Result<()> {
        let rects = if ignore_mouse {
            vec![]
        } else {
            vec![Rectangle {
                x: 0,
                y: 0,
                width,
                height,
            }]
        };
        shape::rectangles(
            &self.conn,
            SO::SET,
            SK::INPUT,
            ClipOrdering::UNSORTED,
            window,
            0,
            0,
            &rects,
        )?;
        self.conn.flush()?;
        Ok(())
    }

    /// 提交预乘 BGRA 帧至 32-bit ARGB 透明窗口。
    pub fn present_bgra(&self, window: u32, width: u16, height: u16, premultiplied_bgra: &[u8]) -> Result<()> {
        let gc = self.conn.generate_id()?;
        self.conn.create_gc(gc, window, &CreateGCAux::new())?;
        self.conn.put_image(
            ImageFormat::Z_PIXMAP,
            window,
            gc,
            width,
            height,
            0,
            0,
            0,
            32,
            premultiplied_bgra,
        )?;
        self.conn.free_gc(gc)?;
        self.conn.flush()?;
        Ok(())
    }

    fn intern(&self, name: &str) -> Result<u32> {
        let atom = self
            .conn
            .intern_atom(false, name.as_bytes())?
            .reply()?
            .atom;
        if atom == 0 {
            return Err(anyhow!("无法获取 X11 Atom：{name}"));
        }
        Ok(atom)
    }
}
