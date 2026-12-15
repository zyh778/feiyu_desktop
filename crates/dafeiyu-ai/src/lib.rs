//! OpenAI 兼容模型客户端、SSE 流式转发、模型发现与临时问答会话托管。

pub mod client;
pub mod history;
pub mod session;
pub mod settings;

pub use client::{
    completion_url, validate_assistant_messages, ApiLlmClient, ChatMessage, LlmStatus, ModelEntry,
};
pub use history::{
    clear_assistant_history, delete_assistant_history_session, derive_session_title,
    generate_session_id, is_valid_session_id, read_assistant_history,
    record_assistant_history_turn, trim_assistant_history, write_assistant_history,
    AssistantHistoryStore, HistorySession, HistoryTurn,
};
pub use session::{AssistantSession, SessionTurn};
pub use settings::{
    infer_provider_name, mask_secret, model_discovery_settings, normalize_ai_settings,
    read_ai_settings, read_ai_store, write_ai_settings, write_ai_store, AiProvider, AiSettings,
    AiStore, PublicAiProvider, PublicAiSettings, DEFAULT_BASE_URL,
};
