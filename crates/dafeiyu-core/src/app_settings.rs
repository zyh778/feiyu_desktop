//! 桌面偏好设置（preferences.json），与 desktop/app-settings.mjs 逐项对齐。

use std::fs;
use std::path::Path;

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::shortcut::{normalize_shortcut, DEFAULT_SHORTCUT};

pub const DEFAULT_ASSISTANT_HISTORY_LIMIT: usize = 20;
pub const MAX_ASSISTANT_HISTORY_LIMIT: usize = 100;

fn default_assistant_history_limit() -> usize {
    DEFAULT_ASSISTANT_HISTORY_LIMIT
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub autostart_enabled: bool,
    pub assistant_shortcut: String,
    #[serde(default = "default_assistant_history_limit")]
    pub assistant_history_limit: usize,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            autostart_enabled: false,
            assistant_shortcut: DEFAULT_SHORTCUT.to_string(),
            assistant_history_limit: DEFAULT_ASSISTANT_HISTORY_LIMIT,
        }
    }
}

pub fn normalize_app_settings(input: &Value, current: &AppSettings, platform: &str) -> Result<AppSettings> {
    let obj = input
        .as_object()
        .ok_or_else(|| anyhow!("设置必须是 JSON 对象"))?;

    let autostart_enabled = match obj.get("autostartEnabled") {
        None => current.autostart_enabled,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(anyhow!("autostartEnabled 必须是布尔值")),
    };

    let assistant_shortcut = match obj.get("assistantShortcut") {
        None => current.assistant_shortcut.clone(),
        Some(Value::String(s)) => normalize_shortcut(s, platform)?,
        Some(_) => return Err(anyhow!("快捷键必须是有效的组合键文本")),
    };

    let assistant_history_limit = match obj.get("assistantHistoryLimit") {
        None => current.assistant_history_limit,
        Some(Value::Number(n)) => {
            let Some(v) = n.as_u64() else {
                return Err(anyhow!("快捷问答历史记录条数必须是 0 至 100 的整数"));
            };
            if v > MAX_ASSISTANT_HISTORY_LIMIT as u64 {
                return Err(anyhow!("快捷问答历史记录条数必须是 0 至 100 的整数"));
            }
            v as usize
        }
        Some(_) => return Err(anyhow!("快捷问答历史记录条数必须是 0 至 100 的整数")),
    };

    Ok(AppSettings {
        autostart_enabled,
        assistant_shortcut,
        assistant_history_limit,
    })
}

pub fn read_app_settings(path: &Path, fallback_autostart: bool, platform: &str) -> AppSettings {
    let Ok(raw) = fs::read_to_string(path) else {
        return AppSettings {
            autostart_enabled: fallback_autostart,
            ..Default::default()
        };
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return AppSettings {
            autostart_enabled: fallback_autostart,
            ..Default::default()
        };
    };
    normalize_app_settings(&val, &AppSettings::default(), platform).unwrap_or(AppSettings {
        autostart_enabled: fallback_autostart,
        ..Default::default()
    })
}

pub fn write_app_settings(path: &Path, settings: &AppSettings) -> Result<()> {
    let mut stored: Map<String, Value> = fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    stored.insert("autostartEnabled".into(), Value::Bool(settings.autostart_enabled));
    stored.insert(
        "assistantShortcut".into(),
        Value::String(settings.assistant_shortcut.clone()),
    );
    stored.insert(
        "assistantHistoryLimit".into(),
        Value::Number((settings.assistant_history_limit as u64).into()),
    );
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_string_pretty(&stored)? + "\n")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn normalize_history_limit_validates_bounds_and_preserves_current() {
        let cur = AppSettings {
            autostart_enabled: true,
            assistant_shortcut: "Control+Alt+Q".to_string(),
            assistant_history_limit: 15,
        };
        let kept = normalize_app_settings(&json!({ "autostartEnabled": false }), &cur, "win32").unwrap();
        assert_eq!(kept.assistant_history_limit, 15);
        assert_eq!(kept.assistant_shortcut, "Control+Alt+Q");

        let zero = normalize_app_settings(&json!({ "assistantHistoryLimit": 0 }), &cur, "win32").unwrap();
        assert_eq!(zero.assistant_history_limit, 0);

        let max = normalize_app_settings(&json!({ "assistantHistoryLimit": 100 }), &cur, "win32").unwrap();
        assert_eq!(max.assistant_history_limit, 100);

        assert!(normalize_app_settings(&json!({ "assistantHistoryLimit": -1 }), &cur, "win32").is_err());
        assert!(normalize_app_settings(&json!({ "assistantHistoryLimit": 101 }), &cur, "win32").is_err());
        assert!(normalize_app_settings(&json!({ "assistantHistoryLimit": 12.5 }), &cur, "win32").is_err());
        assert!(normalize_app_settings(&json!({ "assistantHistoryLimit": "10" }), &cur, "win32").is_err());
    }
}
