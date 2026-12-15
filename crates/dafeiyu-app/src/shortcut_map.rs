//! 全局快捷键解析与热更新（先注册新键再释放旧键，冲突时保留原快捷键）。

use anyhow::{anyhow, Result};
use dafeiyu_server::ShortcutStatus;
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::GlobalHotKeyManager;

/// 将 dafeiyu-core 规范化后的快捷键字符串解析为 global-hotkey 的 HotKey。
pub fn parse_global_hotkey(canonical: &str) -> Result<Option<HotKey>> {
    let trimmed = canonical.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let mut parts: Vec<&str> = trimmed.split('+').map(str::trim).collect();
    let key_part = parts.pop().ok_or_else(|| anyhow!("快捷键缺少主键"))?;

    let mut mods = Modifiers::empty();
    for part in parts {
        match part {
            "Control" => mods |= Modifiers::CONTROL,
            "Alt" => mods |= Modifiers::ALT,
            "Shift" => mods |= Modifiers::SHIFT,
            "Super" | "Command" => mods |= Modifiers::META,
            other => return Err(anyhow!("不支持的修饰键：{other}")),
        }
    }

    let code = match key_part {
        "Space" => Code::Space,
        "Return" => Code::Enter,
        "Tab" => Code::Tab,
        "Escape" => Code::Escape,
        "Up" => Code::ArrowUp,
        "Down" => Code::ArrowDown,
        "Left" => Code::ArrowLeft,
        "Right" => Code::ArrowRight,
        "Home" => Code::Home,
        "End" => Code::End,
        "PageUp" => Code::PageUp,
        "PageDown" => Code::PageDown,
        "Insert" => Code::Insert,
        "Delete" => Code::Delete,
        "Plus" => Code::Equal,
        "A" => Code::KeyA,
        "B" => Code::KeyB,
        "C" => Code::KeyC,
        "D" => Code::KeyD,
        "E" => Code::KeyE,
        "F" => Code::KeyF,
        "G" => Code::KeyG,
        "H" => Code::KeyH,
        "I" => Code::KeyI,
        "J" => Code::KeyJ,
        "K" => Code::KeyK,
        "L" => Code::KeyL,
        "M" => Code::KeyM,
        "N" => Code::KeyN,
        "O" => Code::KeyO,
        "P" => Code::KeyP,
        "Q" => Code::KeyQ,
        "R" => Code::KeyR,
        "S" => Code::KeyS,
        "T" => Code::KeyT,
        "U" => Code::KeyU,
        "V" => Code::KeyV,
        "W" => Code::KeyW,
        "X" => Code::KeyX,
        "Y" => Code::KeyY,
        "Z" => Code::KeyZ,
        "0" => Code::Digit0,
        "1" => Code::Digit1,
        "2" => Code::Digit2,
        "3" => Code::Digit3,
        "4" => Code::Digit4,
        "5" => Code::Digit5,
        "6" => Code::Digit6,
        "7" => Code::Digit7,
        "8" => Code::Digit8,
        "9" => Code::Digit9,
        "F1" => Code::F1,
        "F2" => Code::F2,
        "F3" => Code::F3,
        "F4" => Code::F4,
        "F5" => Code::F5,
        "F6" => Code::F6,
        "F7" => Code::F7,
        "F8" => Code::F8,
        "F9" => Code::F9,
        "F10" => Code::F10,
        "F11" => Code::F11,
        "F12" => Code::F12,
        "F13" => Code::F13,
        "F14" => Code::F14,
        "F15" => Code::F15,
        "F16" => Code::F16,
        "F17" => Code::F17,
        "F18" => Code::F18,
        "F19" => Code::F19,
        "F20" => Code::F20,
        "F21" => Code::F21,
        "F22" => Code::F22,
        "F23" => Code::F23,
        "F24" => Code::F24,
        other => return Err(anyhow!("暂不支持主键：{other}")),
    };

    let mods_opt = if mods.is_empty() { None } else { Some(mods) };
    Ok(Some(HotKey::new(mods_opt, code)))
}

pub struct HotkeyController {
    manager: Option<GlobalHotKeyManager>,
    active: Option<(String, HotKey)>,
}

impl HotkeyController {
    pub fn new() -> Self {
        Self {
            manager: GlobalHotKeyManager::new().ok(),
            active: None,
        }
    }

    pub fn active_id(&self) -> Option<u32> {
        self.active.as_ref().map(|(_, hk)| hk.id())
    }

    /// 原子切换全局快捷键：新键注册成功后再注销旧键，失败时保留旧快捷键不受影响。
    pub fn apply(&mut self, canonical: &str) -> std::result::Result<ShortcutStatus, String> {
        let parsed = parse_global_hotkey(canonical).map_err(|e| e.to_string())?;
        let Some(next_hk) = parsed else {
            if let (Some(mgr), Some((_, old_hk))) = (self.manager.as_ref(), self.active.take()) {
                let _ = mgr.unregister(old_hk);
            }
            return Ok(ShortcutStatus {
                active_shortcut: String::new(),
                registered: false,
                error: String::new(),
            });
        };

        if let Some((cur_name, cur_hk)) = &self.active {
            if cur_name == canonical && cur_hk.id() == next_hk.id() {
                return Ok(ShortcutStatus {
                    active_shortcut: canonical.to_string(),
                    registered: true,
                    error: String::new(),
                });
            }
        }

        let Some(mgr) = self.manager.as_ref() else {
            return Err("当前桌面环境暂不支持全局快捷键注册".to_string());
        };
        if let Err(err) = mgr.register(next_hk) {
            return Err(format!(
                "快捷键 {canonical} 已被其他程序占用或不受系统支持（{err}）"
            ));
        }

        if let Some((_, old_hk)) = self.active.replace((canonical.to_string(), next_hk)) {
            let _ = mgr.unregister(old_hk);
        }
        Ok(ShortcutStatus {
            active_shortcut: canonical.to_string(),
            registered: true,
            error: String::new(),
        })
    }

    /// 启动阶段尽最大努力注册初始快捷键，失败时返回带错误原因的状态而不阻断应用启动。
    pub fn register_initial(&mut self, canonical: &str) -> ShortcutStatus {
        match self.apply(canonical) {
            Ok(st) => st,
            Err(err) => ShortcutStatus {
                active_shortcut: String::new(),
                registered: false,
                error: err,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_canonical_shortcuts() {
        assert!(parse_global_hotkey("").unwrap().is_none());
        assert!(parse_global_hotkey("Control+Alt+Space").unwrap().is_some());
        assert!(parse_global_hotkey("Control+Alt+Q").unwrap().is_some());
        assert!(parse_global_hotkey("F8").unwrap().is_some());
        assert!(parse_global_hotkey("F24").unwrap().is_some());
        assert!(parse_global_hotkey("Alt+Super+PageUp").unwrap().is_some());
        assert!(parse_global_hotkey("Control+Alt+UnknownKey").is_err());
    }
}
