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

/// 读取指定宠物的完整记忆列表（兼容 Electron 1.3.2 双层 `{ main: { dafeiyu: { messages: [...] } } }`、旧版 `{ dafeiyu: [...] }` 及顶层数组）。
pub fn load_memory(path: &Path, pet_id: &str) -> Vec<MemoryMessage> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return Vec::new();
    };
    if let Some(arr) = val
        .get("main")
        .and_then(|m| m.get(pet_id))
        .and_then(|p| p.get("messages"))
        .and_then(|v| v.as_array())
    {
        return arr
            .iter()
            .filter_map(|item| serde_json::from_value(item.clone()).ok())
            .collect();
    }
    if let Some(obj) = val.as_object() {
        for (_bucket, entries) in obj {
            if let Some(arr) = entries
                .get(pet_id)
                .and_then(|p| p.get("messages"))
                .and_then(|v| v.as_array())
            {
                return arr
                    .iter()
                    .filter_map(|item| serde_json::from_value(item.clone()).ok())
                    .collect();
            }
        }
    }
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
    let messages_val = serde_json::to_value(list)?;
    let main_bucket = root
        .entry("main".to_string())
        .or_insert_with(|| serde_json::json!({}));
    if !main_bucket.is_object() {
        *main_bucket = serde_json::json!({});
    }
    if let Some(main_obj) = main_bucket.as_object_mut() {
        let pet_entry = main_obj
            .entry(pet_id.to_string())
            .or_insert_with(|| serde_json::json!({}));
        if !pet_entry.is_object() {
            *pet_entry = serde_json::json!({});
        }
        if let Some(pet_obj) = pet_entry.as_object_mut() {
            pet_obj.insert("messages".to_string(), messages_val);
        }
    }
    root.remove(pet_id);

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_string_pretty(&root)? + "\n")?;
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

    #[test]
    fn reads_electron_nested_and_legacy_flat_memory_and_writes_nested() {
        let dir = std::env::temp_dir().join(format!("dafeiyu-mem-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("memory.json");

        // Electron 1.3.2 双层格式
        fs::write(
            &file,
            r#"{"main":{"dafeiyu":{"messages":[{"role":"user","content":"嗨","ts":1},{"role":"assistant","content":"在呢","ts":2}]}}}"#,
        )
        .unwrap();
        assert_eq!(load_memory(&file, "dafeiyu").len(), 2);
        append_round(&file, "dafeiyu", "吃什么", "涮火锅", None).unwrap();
        let updated: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(updated["main"]["dafeiyu"]["messages"].as_array().unwrap().len(), 4);

        // 旧版扁平格式无损迁移
        fs::write(
            &file,
            r#"{"dafeiyu":[{"role":"user","content":"旧消息","ts":1}]}"#,
        )
        .unwrap();
        assert_eq!(load_memory(&file, "dafeiyu").len(), 1);
        append_round(&file, "dafeiyu", "新消息", "新回复", None).unwrap();
        let migrated: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        assert!(migrated.get("dafeiyu").is_none());
        assert_eq!(migrated["main"]["dafeiyu"]["messages"].as_array().unwrap().len(), 3);

        let _ = fs::remove_dir_all(&dir);
    }
}
