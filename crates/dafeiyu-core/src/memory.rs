//! 桌宠聊天记忆（dsh-pet/memory.json）读写，与 Electron 1.3.2 格式完全兼容。

use std::fs;
use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MemoryMessage {
    pub role: String,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meme: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ts: Option<i64>,
}

/// 读取指定宠物的完整记忆列表（兼容 `{ "dafeiyu": [...] }` 或顶层数组两种历史结构）。
pub fn load_memory(path: &Path, pet_id: &str) -> Vec<MemoryMessage> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return Vec::new();
    };
    if let Some(arr) = val.get(pet_id).and_then(|v| v.as_array()) {
        return arr
            .iter()
            .filter_map(|item| serde_json::from_value(item.clone()).ok())
            .collect();
    }
    if let Some(arr) = val.as_array() {
        return arr
            .iter()
            .filter_map(|item| serde_json::from_value(item.clone()).ok())
            .collect();
    }
    Vec::new()
}

/// 截取最近 N 轮（1 轮 = 1 问 1 答 = 2 条）供上下文发送，落盘仍保留完整记录。
pub fn slice_recent_rounds(messages: &[MemoryMessage], rounds: usize) -> Vec<MemoryMessage> {
    if rounds == 0 || messages.is_empty() {
        return Vec::new();
    }
    let keep = rounds.saturating_mul(2);
    if messages.len() <= keep {
        messages.to_vec()
    } else {
        messages[messages.len() - keep..].to_vec()
    }
}

/// 追加一轮问答并原子写回 memory.json。
pub fn append_round(
    path: &Path,
    pet_id: &str,
    user_text: &str,
    assistant_text: &str,
    meme: Option<String>,
) -> Result<()> {
    let mut root = fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();

    let mut list = load_memory(path, pet_id);
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .ok();
    list.push(MemoryMessage {
        role: "user".to_string(),
        content: user_text.to_string(),
        meme: None,
        ts,
    });
    list.push(MemoryMessage {
        role: "assistant".to_string(),
        content: assistant_text.to_string(),
        meme,
        ts,
    });
    root.insert(pet_id.to_string(), serde_json::to_value(list)?);

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_string_pretty(&root)? + "\n")?;
    fs::rename(&tmp, path)?;
    Ok(())
}
