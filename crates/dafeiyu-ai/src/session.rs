//! 零常驻 WebView 的 Rust 侧临时会话托管：失焦销毁 WebView 时保留 6 轮问答与模式，关闭/Esc 时清空。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionTurn {
    pub question: String,
    pub model: String,
    pub mode: String,
    pub status: String,
    pub answer: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantSession {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub mode: String,
    pub turns: Vec<SessionTurn>,
}

impl Default for AssistantSession {
    fn default() -> Self {
        Self {
            id: None,
            mode: "ask".to_string(),
            turns: Vec::new(),
        }
    }
}

impl AssistantSession {
    pub fn push_turn(&mut self, turn: SessionTurn) {
        self.turns.push(turn);
        if self.turns.len() > 50 {
            let excess = self.turns.len() - 50;
            self.turns.drain(..excess);
        }
    }

    pub fn clear(&mut self) {
        self.id = None;
        self.turns.clear();
    }
}
