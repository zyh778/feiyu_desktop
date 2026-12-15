//! 全局快捷键规范化（与 desktop/assistant-shortcut.cjs 逐项对齐）。

use std::collections::HashSet;
use thiserror::Error;

pub const DEFAULT_SHORTCUT: &str = "Control+Alt+Space";

#[derive(Debug, Error)]
pub enum ShortcutError {
    #[error("快捷键必须是有效的组合键文本")]
    TooLong,
    #[error("快捷键格式无效，请使用 Ctrl+Alt+Space、Ctrl+Alt+Q 或 F8 等组合")]
    Invalid,
}

pub fn normalize_shortcut(value: &str, platform: &str) -> Result<String, ShortcutError> {
    if value.len() > 100 {
        return Err(ShortcutError::TooLong);
    }
    if value.trim().is_empty() {
        return Ok(String::new());
    }
    let mut parts: Vec<String> = value
        .split('+')
        .map(|part| part.trim().to_lowercase())
        .collect();
    let raw_key = parts.pop().ok_or(ShortcutError::Invalid)?;
    let key = match raw_key.as_str() {
        "space" | "空格" => "Space".to_string(),
        "enter" | "return" | "回车" => "Return".to_string(),
        "tab" => "Tab".to_string(),
        "escape" | "esc" => "Escape".to_string(),
        "up" => "Up".to_string(),
        "down" => "Down".to_string(),
        "left" => "Left".to_string(),
        "right" => "Right".to_string(),
        "home" => "Home".to_string(),
        "end" => "End".to_string(),
        "pageup" | "上翻页" => "PageUp".to_string(),
        "pagedown" | "下翻页" => "PageDown".to_string(),
        "insert" => "Insert".to_string(),
        "delete" => "Delete".to_string(),
        "plus" | "+" => "Plus".to_string(),
        s if s.len() == 1 && s.chars().all(|c| c.is_ascii_alphanumeric()) => s.to_ascii_uppercase(),
        s if s.starts_with('f') => {
            let num: u8 = s[1..].parse().map_err(|_| ShortcutError::Invalid)?;
            if (1..=24).contains(&num) {
                format!("F{num}")
            } else {
                return Err(ShortcutError::Invalid);
            }
        }
        _ => return Err(ShortcutError::Invalid),
    };

    let mut seen = HashSet::new();
    for raw_mod in parts {
        let mapped = match raw_mod.as_str() {
            "ctrl" | "control" => "Control",
            "alt" | "option" => "Alt",
            "shift" => "Shift",
            "win" | "cmd" | "command" | "meta" | "super" => {
                if platform == "darwin" {
                    "Command"
                } else {
                    "Super"
                }
            }
            "commandorcontrol" | "cmdorctrl" => {
                if platform == "darwin" {
                    "Command"
                } else {
                    "Control"
                }
            }
            _ => return Err(ShortcutError::Invalid),
        };
        if !seen.insert(mapped) {
            return Err(ShortcutError::Invalid);
        }
    }

    let is_fn_key = key.starts_with('F') && key.len() >= 2 && key[1..].chars().all(|c| c.is_ascii_digit());
    if !is_fn_key && !seen.iter().any(|&m| m != "Shift") {
        return Err(ShortcutError::Invalid);
    }

    let mut ordered = Vec::new();
    for canonical in ["Control", "Alt", "Shift", "Command", "Super"] {
        if seen.contains(canonical) {
            ordered.push(canonical.to_string());
        }
    }
    ordered.push(key);
    Ok(ordered.join("+"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_aliases_and_roundtrips() {
        assert_eq!(normalize_shortcut(" shift + ctrl + alt + q ", "win32").unwrap(), "Control+Alt+Shift+Q");
        assert_eq!(normalize_shortcut("Ctrl+Alt+空格", "linux").unwrap(), "Control+Alt+Space");
        assert_eq!(normalize_shortcut("Win+Alt+上翻页", "win32").unwrap(), "Alt+Super+PageUp");
        assert_eq!(normalize_shortcut("F8", "linux").unwrap(), "F8");
        assert_eq!(normalize_shortcut("", "win32").unwrap(), "");
        assert!(normalize_shortcut("Shift+Q", "win32").is_err());
        assert!(normalize_shortcut("A", "win32").is_err());
    }
}
