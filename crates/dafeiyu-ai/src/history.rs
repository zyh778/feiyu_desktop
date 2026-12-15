//! 快捷问答历史对话持久化（assistant-history.json），与 Node 侧 desktop/assistant-history.mjs 格式完全对齐。

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde::{Deserialize, Serialize};

pub const ASSISTANT_HISTORY_VERSION: u32 = 1;
pub const MAX_TURNS_PER_SESSION: usize = 50;
pub const MAX_TITLE_CHARS: usize = 48;
const MAX_QUESTION_CHARS: usize = 8000;
const MAX_ANSWER_CHARS: usize = 32000;

static SESSION_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryTurn {
    pub question: String,
    pub answer: String,
    pub model: String,
    pub mode: String,
    #[serde(default = "default_turn_status")]
    pub status: String,
    #[serde(default)]
    pub ts: i64,
}

fn default_turn_status() -> String {
    "done".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HistorySession {
    pub id: String,
    pub title: String,
    pub mode: String,
    pub model: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub turns: Vec<HistoryTurn>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AssistantHistoryStore {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub sessions: Vec<HistorySession>,
}

fn default_version() -> u32 {
    ASSISTANT_HISTORY_VERSION
}

impl Default for AssistantHistoryStore {
    fn default() -> Self {
        Self {
            version: ASSISTANT_HISTORY_VERSION,
            sessions: Vec::new(),
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn is_valid_session_id(id: &str) -> bool {
    let len = id.len();
    (1..=64).contains(&len)
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn generate_session_id() -> String {
    let seq = SESSION_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("conv-{}-{seq:x}", now_ms())
}

pub fn derive_session_title(question: &str) -> String {
    let collapsed = question
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if collapsed.is_empty() {
        return "未命名对话".to_string();
    }
    let mut chars = collapsed.chars();
    let head: String = chars.by_ref().take(MAX_TITLE_CHARS).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

fn normalize_mode(mode: &str) -> String {
    match mode {
        "translate" | "summary" | "explain" | "pet" => mode.to_string(),
        _ => "ask".to_string(),
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

fn read_raw_store(path: &Path) -> AssistantHistoryStore {
    let Ok(raw) = fs::read_to_string(path) else {
        return AssistantHistoryStore::default();
    };
    let Ok(mut store) = serde_json::from_str::<AssistantHistoryStore>(&raw) else {
        return AssistantHistoryStore::default();
    };
    store.version = ASSISTANT_HISTORY_VERSION;
    store.sessions.retain(|s| is_valid_session_id(&s.id) && !s.turns.is_empty());
    store.sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    store
}

pub fn read_assistant_history(path: &Path, limit: usize) -> AssistantHistoryStore {
    if limit == 0 {
        return AssistantHistoryStore::default();
    }
    let mut store = read_raw_store(path);
    store.sessions.truncate(limit);
    store
}

pub fn write_assistant_history(path: &Path, store: &AssistantHistoryStore) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_string_pretty(store)? + "\n")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

/// 记录一轮已完成的快捷问答对话并按上限裁剪最近 N 次会话；返回实际使用的 session_id。
pub fn record_assistant_history_turn(
    path: &Path,
    limit: usize,
    session_id: Option<&str>,
    mode: &str,
    model: &str,
    question: &str,
    answer: &str,
) -> Result<String> {
    let sid = session_id
        .map(str::trim)
        .filter(|s| is_valid_session_id(s))
        .map(String::from)
        .unwrap_or_else(generate_session_id);

    if limit == 0 {
        if path.exists() {
            let _ = write_assistant_history(path, &AssistantHistoryStore::default());
        }
        return Ok(sid);
    }

    let ts = now_ms();
    let mode_norm = normalize_mode(mode);
    let model_norm = if model.trim().is_empty() {
        "AI".to_string()
    } else {
        truncate_chars(model.trim(), 200)
    };
    let turn = HistoryTurn {
        question: truncate_chars(question.trim(), MAX_QUESTION_CHARS),
        answer: truncate_chars(answer, MAX_ANSWER_CHARS),
        model: model_norm.clone(),
        mode: mode_norm.clone(),
        status: "done".to_string(),
        ts,
    };

    let mut store = read_raw_store(path);
    if let Some(idx) = store.sessions.iter().position(|s| s.id == sid) {
        let mut session = store.sessions.remove(idx);
        session.turns.push(turn);
        if session.turns.len() > MAX_TURNS_PER_SESSION {
            let excess = session.turns.len() - MAX_TURNS_PER_SESSION;
            session.turns.drain(..excess);
        }
        if session.title.trim().is_empty() {
            session.title = derive_session_title(question);
        }
        session.mode = mode_norm;
        session.model = model_norm;
        session.updated_at = ts;
        store.sessions.insert(0, session);
    } else {
        store.sessions.insert(
            0,
            HistorySession {
                id: sid.clone(),
                title: derive_session_title(question),
                mode: mode_norm,
                model: model_norm,
                created_at: ts,
                updated_at: ts,
                turns: vec![turn],
            },
        );
    }

    store.sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    store.sessions.truncate(limit);
    write_assistant_history(path, &store)?;
    Ok(sid)
}

/// 当用户在设置中调整保留次数上限时，立即按新上限裁剪历史文件。
pub fn trim_assistant_history(path: &Path, limit: usize) -> Result<AssistantHistoryStore> {
    let mut store = if limit == 0 {
        AssistantHistoryStore::default()
    } else {
        read_raw_store(path)
    };
    store.sessions.truncate(limit);
    if path.exists() || !store.sessions.is_empty() {
        write_assistant_history(path, &store)?;
    }
    Ok(store)
}

pub fn delete_assistant_history_session(
    path: &Path,
    id: &str,
    limit: usize,
) -> Result<AssistantHistoryStore> {
    let mut store = read_raw_store(path);
    store.sessions.retain(|s| s.id != id);
    store.sessions.truncate(limit);
    write_assistant_history(path, &store)?;
    Ok(store)
}

pub fn clear_assistant_history(path: &Path) -> Result<AssistantHistoryStore> {
    let empty = AssistantHistoryStore::default();
    write_assistant_history(path, &empty)?;
    Ok(empty)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_history_path(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "dafeiyu-history-test-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        dir.join("assistant-history.json")
    }

    #[test]
    fn records_updates_trims_and_deletes_sessions() {
        let path = temp_history_path("crud");
        let s1 = record_assistant_history_turn(&path, 3, Some("conv-1"), "ask", "m1", "第一个问题", "回答1").unwrap();
        assert_eq!(s1, "conv-1");
        record_assistant_history_turn(&path, 3, Some("conv-1"), "ask", "m1", "追问1", "回答1-2").unwrap();
        record_assistant_history_turn(&path, 3, Some("conv-2"), "translate", "m2", "Hello", "你好").unwrap();
        record_assistant_history_turn(&path, 3, Some("conv-3"), "summary", "m2", "总结文本", "摘要").unwrap();
        record_assistant_history_turn(&path, 3, Some("conv-4"), "explain", "m3", "解释一下", "说明").unwrap();

        let store = read_assistant_history(&path, 3);
        assert_eq!(store.sessions.len(), 3);
        assert_eq!(store.sessions[0].id, "conv-4");
        assert!(!store.sessions.iter().any(|s| s.id == "conv-1"));

        // 下调上限时立即裁剪
        let trimmed = trim_assistant_history(&path, 2).unwrap();
        assert_eq!(trimmed.sessions.len(), 2);

        // 删除单条
        let after_del = delete_assistant_history_session(&path, "conv-4", 2).unwrap();
        assert_eq!(after_del.sessions.len(), 1);
        assert_eq!(after_del.sessions[0].id, "conv-3");

        // 上限设为 0 时清空并不再写入
        let disabled = trim_assistant_history(&path, 0).unwrap();
        assert!(disabled.sessions.is_empty());
        record_assistant_history_turn(&path, 0, Some("conv-5"), "ask", "m1", "不保存", "答").unwrap();
        assert!(read_assistant_history(&path, 10).sessions.is_empty());

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn derive_title_collapses_whitespace_and_truncates() {
        assert_eq!(derive_session_title("  第一行\n\t第二行  "), "第一行 第二行");
        assert_eq!(derive_session_title("   "), "未命名对话");
        let long = "长".repeat(60);
        let titled = derive_session_title(&long);
        assert_eq!(titled.chars().count(), MAX_TITLE_CHARS + 1);
        assert!(titled.ends_with('…'));
    }
}
