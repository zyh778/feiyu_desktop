//! 本机回环 HTTP 服务（axum）与内嵌前端资源（rust-embed）：
//! 完整实现 /desktop/* 与 /dsh-pet-7340/* 契约，兼容 1.3.2 设置页、快捷问答页及 API 集成测试。

use std::collections::HashMap;
use std::convert::Infallible;
use std::io::Cursor;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::sse::{Event as SseEvent, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use dafeiyu_ai::{
    clear_assistant_history, delete_assistant_history_session, is_valid_session_id,
    read_ai_settings, read_ai_store, read_assistant_history, record_assistant_history_turn,
    trim_assistant_history, validate_assistant_messages, write_ai_store, ApiLlmClient,
    AssistantSession, ChatMessage, SessionTurn,
};
use dafeiyu_core::app_settings::{
    normalize_app_settings, read_app_settings, write_app_settings, AppSettings,
};
use dafeiyu_core::config::{
    prepare_user_config, read_merged_config, validate_and_save_config, write_json_atomic,
};
use dafeiyu_core::memory::{append_round, load_memory, slice_recent_rounds};
use dafeiyu_core::paths::{
    ai_settings_path, app_settings_path, assistant_history_path, main_config_path, memory_path,
};
use dafeiyu_core::sleep::{SleepStore, SLEEP_ANIMATION};
use dafeiyu_platform::autostart::AutostartManager;
use futures_util::stream::Stream;
use image::{ColorType, ImageEncoder};
use rust_embed::Embed;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

#[derive(Embed)]
#[folder = "../../lib/"]
struct EmbeddedLibAssets;

const SETTINGS_HTML: &str = include_str!("../../../desktop/settings.html");
const ASSISTANT_HTML: &str = include_str!("../../../desktop/assistant.html");
const EVENT_STREAM_JS: &str = include_str!("../../../desktop/event-stream.cjs");
const SHORTCUT_CAPTURE_JS: &str = include_str!("../../../desktop/shortcut-capture.mjs");

#[derive(Debug, Clone)]
pub struct ShortcutStatus {
    pub active_shortcut: String,
    pub registered: bool,
    pub error: String,
}

impl Default for ShortcutStatus {
    fn default() -> Self {
        Self {
            active_shortcut: String::new(),
            registered: false,
            error: String::new(),
        }
    }
}

#[derive(Debug)]
pub enum ServerCommand {
    OpenSettings,
    OpenAssistant { mode: Option<String> },
    PlayAnim(String),
    ShowBubble { text: String, meme: Option<String> },
    SetSleep(bool),
    ConfigUpdated(Value),
    Reload,
    ApplyShortcut {
        shortcut: String,
        reply: oneshot::Sender<Result<ShortcutStatus, String>>,
    },
    Shutdown,
}

#[derive(Debug, Clone, Default)]
struct LeafSlot {
    counter: u64,
    data: Value,
}

#[derive(Debug, Default)]
struct PetPollState {
    say: LeafSlot,
    anim: LeafSlot,
    sleep: LeafSlot,
}

struct SharedRuntime {
    app_settings: AppSettings,
    shortcut_status: ShortcutStatus,
    sleep_store: SleepStore,
    poll_states: HashMap<String, PetPollState>,
    assistant_session: AssistantSession,
}

pub struct ServerInit {
    pub assets_dir: PathBuf,
    pub data_dir: PathBuf,
    pub exec_path: PathBuf,
    pub version: String,
    pub auto_whisper: bool,
    pub initial_shortcut_status: ShortcutStatus,
    pub cmd_tx: mpsc::UnboundedSender<ServerCommand>,
    pub headless: bool,
}

#[derive(Clone)]
struct AppState {
    assets_dir: PathBuf,
    data_dir: PathBuf,
    default_config_file: PathBuf,
    user_config_file: PathBuf,
    version: String,
    actions: Arc<Vec<String>>,
    llm: ApiLlmClient,
    autostart: AutostartManager,
    runtime: Arc<Mutex<SharedRuntime>>,
    cmd_tx: mpsc::UnboundedSender<ServerCommand>,
    port: u16,
    headless: bool,
}

pub struct ServerHandle {
    pub port: u16,
    pub actions: Vec<String>,
    pub config: Value,
    pub app_settings: AppSettings,
    pub llm: ApiLlmClient,
    state: AppState,
    rt_handle: tokio::runtime::Handle,
}

impl ServerHandle {
    /// 从原生 UI 同步睡眠/唤醒状态，保证 /dsh-pet-7340/state 与桌宠本体一致。
    pub fn set_sleeping(&self, sleeping: bool) -> bool {
        let mut rt = self.state.runtime.lock().unwrap();
        let res = rt.sleep_store.set_sleeping("dafeiyu", sleeping);
        let entry = rt.poll_states.entry("dafeiyu".to_string()).or_default();
        if res.changed {
            entry.sleep.counter += 1;
        }
        entry.sleep.data = if sleeping {
            json!({ "sleeping": true, "animation": SLEEP_ANIMATION })
        } else {
            json!({ "sleeping": false, "animation": null })
        };
        res.changed
    }

    pub fn is_sleeping(&self) -> bool {
        self.state
            .runtime
            .lock()
            .unwrap()
            .sleep_store
            .is_sleeping("dafeiyu")
    }

    pub fn clear_assistant_session(&self) {
        if let Ok(mut rt) = self.state.runtime.lock() {
            rt.assistant_session.clear();
        }
    }

    pub fn update_shortcut_status(&self, status: ShortcutStatus) {
        if let Ok(mut rt) = self.state.runtime.lock() {
            rt.shortcut_status = status;
        }
    }

    /// 异步触发一次碎碎念生成（使用持有的 Tokio Runtime Handle，可安全从原生 GUI 线程直接调用）。
    pub fn trigger_whisper_in_background(&self) {
        let state = self.state.clone();
        self.rt_handle.spawn(async move {
            if let Err((_, msg)) = execute_pet_whisper(&state, "dafeiyu").await {
                let _ = state.cmd_tx.send(ServerCommand::ShowBubble {
                    text: msg,
                    meme: None,
                });
            }
        });
    }
}

fn current_platform_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "win32"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    }
}

/// 启动本机回环 HTTP 服务（127.0.0.1:0），初始化用户配置并返回运行句柄。
pub async fn start_server(init: ServerInit) -> Result<ServerHandle> {
    let default_config_file = init.assets_dir.join("config.jsonc");
    let user_config_file = main_config_path(&init.data_dir);
    prepare_user_config(&default_config_file, &user_config_file, init.auto_whisper)?;
    let config = read_merged_config(&default_config_file, &user_config_file)?;
    let actions = list_webm_actions(&init.assets_dir)?;

    let autostart = AutostartManager::for_current_system(init.exec_path);
    let app_settings = read_app_settings(
        &app_settings_path(&init.data_dir),
        autostart.is_enabled(),
        current_platform_name(),
    );
    let _ = autostart.apply(app_settings.autostart_enabled);

    let mut poll_states = HashMap::new();
    poll_states.insert(
        "dafeiyu".to_string(),
        PetPollState {
            say: LeafSlot { counter: 0, data: Value::Null },
            anim: LeafSlot { counter: 0, data: Value::Null },
            sleep: LeafSlot {
                counter: 0,
                data: json!({ "sleeping": false, "animation": null }),
            },
        },
    );

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .context("绑定本机回环端口失败")?;
    let addr: SocketAddr = listener.local_addr()?;
    let port = addr.port();
    let llm = ApiLlmClient::new();

    let state = AppState {
        assets_dir: init.assets_dir,
        data_dir: init.data_dir,
        default_config_file,
        user_config_file,
        version: init.version,
        actions: Arc::new(actions.clone()),
        llm: llm.clone(),
        autostart,
        runtime: Arc::new(Mutex::new(SharedRuntime {
            app_settings: app_settings.clone(),
            shortcut_status: init.initial_shortcut_status,
            sleep_store: SleepStore::default(),
            poll_states,
            assistant_session: AssistantSession::default(),
        })),
        cmd_tx: init.cmd_tx,
        port,
        headless: init.headless,
    };

    let handle_state = state.clone();
    let app = Router::new()
        .route("/health", get(health))
        .route("/desktop", get(serve_settings_html))
        .route("/desktop/assistant", get(serve_assistant_html))
        .route("/desktop/event-stream.js", get(serve_event_stream_js))
        .route("/desktop/shortcut-capture.js", get(serve_shortcut_capture_js))
        .route("/desktop/pet-weights.js", get(serve_pet_weights_js))
        .route("/desktop/markdown/{*file}", get(serve_markdown_asset))
        .route("/desktop/icon.png", get(serve_icon_png))
        .route("/desktop/status", get(health))
        .route("/desktop/actions", get(serve_actions))
        .route("/desktop/ai", get(get_ai).post(save_ai))
        .route("/desktop/ai/providers/select", post(select_ai_provider))
        .route("/desktop/ai/providers/delete", post(delete_ai_provider))
        .route("/desktop/ai/models", get(get_ai_models).post(post_ai_models))
        .route("/desktop/ai/model", post(select_ai_model))
        .route("/desktop/ai/test", post(test_ai))
        .route("/desktop/app-settings", get(get_app_settings).post(post_app_settings))
        .route("/desktop/shortcut/connect", post(reject_shortcut_connect))
        .route("/desktop/preferences", post(post_preferences))
        .route("/desktop/assistant/ask", post(post_assistant_ask))
        .route("/desktop/assistant/session", get(get_assistant_session))
        .route("/desktop/assistant/session/clear", post(clear_assistant_session))
        .route("/desktop/assistant/history", get(get_assistant_history))
        .route("/desktop/assistant/history/select", post(select_assistant_history))
        .route("/desktop/assistant/history/delete", post(delete_assistant_history))
        .route("/desktop/assistant/history/clear", post(clear_assistant_history_route))
        .route("/desktop/open-settings", post(open_settings))
        .route("/desktop/open-assistant", post(open_assistant))
        .route("/dsh-pet-7340/config", get(get_pet_config).put(put_pet_config))
        .route("/dsh-pet-7340/state", get(get_pet_state))
        .route("/dsh-pet-7340/sleep", post(post_pet_sleep))
        .route("/dsh-pet-7340/wake", post(post_pet_wake))
        .route("/dsh-pet-7340/whisper", post(post_pet_whisper))
        .route("/dsh-pet-7340/chat", post(post_pet_chat))
        .route("/dsh-pet-7340/anim", post(post_pet_anim))
        .route("/dsh-pet-7340/broadcast", post(post_pet_broadcast))
        .route("/dsh-pet-7340/reload", post(post_pet_reload))
        .route("/dsh-pet-7340/thumb/main/{file}", get(serve_webm_thumb))
        .route("/dsh-pet-7340/preview/main/{file}", get(serve_png_preview))
        .route("/dsh-pet-7340/memes/{file}", get(serve_meme_png))
        .route("/dsh-pet-7340/pic/memes/{file}", get(serve_meme_png))
        .route("/dsh-pet-7340/pic/memes/main/{file}", get(serve_meme_png))
        .route("/shutdown", post(trigger_shutdown))
        .with_state(state);

    let rt_handle = tokio::runtime::Handle::current();
    tokio::spawn(async move {
        if let Err(err) = axum::serve(listener, app).await {
            tracing::error!("本机 HTTP 服务异常退出：{err}");
        }
    });

    Ok(ServerHandle {
        port,
        actions,
        config,
        app_settings,
        llm,
        state: handle_state,
        rt_handle,
    })
}

pub fn list_webm_actions(assets_dir: &Path) -> Result<Vec<String>> {
    let webm_dir = assets_dir.join("webm");
    let mut names = Vec::new();
    for entry in std::fs::read_dir(&webm_dir)
        .with_context(|| format!("读取动画目录失败：{}", webm_dir.display()))?
    {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) == Some("webm") {
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                names.push(stem.to_string());
            }
        }
    }
    names.sort();
    Ok(names)
}

fn check_origin(headers: &HeaderMap, port: u16) -> Result<(), Response> {
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if origin != format!("http://127.0.0.1:{port}") {
            return Err(json_err(StatusCode::FORBIDDEN, "只接受本软件的设置页请求"));
        }
    }
    Ok(())
}

fn json_err(status: StatusCode, msg: impl AsRef<str>) -> Response {
    (
        status,
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({ "error": msg.as_ref() })),
    )
        .into_response()
}

fn build_app_status(state: &AppState) -> Value {
    let rt = state.runtime.lock().unwrap();
    json!({
        "autostartEnabled": state.autostart.is_enabled(),
        "autostartAvailable": state.autostart.available,
        "assistantShortcut": rt.app_settings.assistant_shortcut,
        "assistantHistoryLimit": rt.app_settings.assistant_history_limit,
        "shortcutStatus": {
            "activeShortcut": rt.shortcut_status.active_shortcut,
            "registered": rt.shortcut_status.registered,
            "error": rt.shortcut_status.error,
        }
    })
}

async fn health(State(state): State<AppState>) -> Json<Value> {
    let ai_pub = read_ai_store(&ai_settings_path(&state.data_dir)).public();
    let llm_status = state.llm.status();
    Json(json!({
        "name": "dafeiyu-desktop",
        "version": state.version,
        "runtime": "rust-hybrid",
        "port": state.port,
        "actions": state.actions.len(),
        "ai": {
            "backend": llm_status.backend,
            "busy": llm_status.busy,
            "lastSuccessAt": llm_status.last_success_at,
            "lastError": llm_status.last_error,
            "baseUrl": ai_pub.base_url,
            "model": ai_pub.model,
            "hasApiKey": ai_pub.has_api_key,
            "configured": ai_pub.configured,
            "activeProviderId": ai_pub.active_provider_id,
            "activeProviderName": ai_pub.active_provider_name,
            "providers": ai_pub.providers,
        },
        "app": build_app_status(&state),
        "config": state.user_config_file,
        "initializationFailures": []
    }))
}

async fn serve_settings_html() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], SETTINGS_HTML)
}

async fn serve_assistant_html() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], ASSISTANT_HTML)
}

async fn serve_event_stream_js() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        EVENT_STREAM_JS,
    )
}

async fn serve_shortcut_capture_js() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        SHORTCUT_CAPTURE_JS,
    )
}

async fn serve_pet_weights_js() -> Response {
    match EmbeddedLibAssets::get("pet-weights.js") {
        Some(file) => (
            [
                (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            file.data.into_owned(),
        )
            .into_response(),
        None => (StatusCode::NOT_FOUND, "missing pet-weights.js").into_response(),
    }
}

async fn serve_markdown_asset(AxumPath(file): AxumPath<String>) -> Response {
    let allowed = file == "assistant-markdown.js"
        || file == "assistant-markdown.css"
        || (file.starts_with("markdown-fonts/KaTeX_")
            && !file.contains("..")
            && (file.ends_with(".woff2") || file.ends_with(".woff") || file.ends_with(".ttf")));
    if !allowed {
        return json_err(StatusCode::NOT_FOUND, "没有此排版资源");
    }
    match EmbeddedLibAssets::get(&file) {
        Some(asset) => {
            let content_type = if file.ends_with(".js") {
                "text/javascript; charset=utf-8"
            } else if file.ends_with(".css") {
                "text/css; charset=utf-8"
            } else if file.ends_with(".woff2") {
                "font/woff2"
            } else if file.ends_with(".woff") {
                "font/woff"
            } else if file.ends_with(".ttf") {
                "font/ttf"
            } else {
                "application/octet-stream"
            };
            (
                [
                    (header::CONTENT_TYPE, content_type.to_string()),
                    (header::CACHE_CONTROL, "no-cache".to_string()),
                ],
                asset.data.into_owned(),
            )
                .into_response()
        }
        None => json_err(StatusCode::NOT_FOUND, "排版资源未构建"),
    }
}

async fn serve_icon_png(State(state): State<AppState>) -> Response {
    match tokio::fs::read(state.assets_dir.join("logo.png")).await {
        Ok(bytes) => ([(header::CONTENT_TYPE, "image/png")], bytes).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn serve_actions(State(state): State<AppState>) -> Json<Vec<String>> {
    Json((*state.actions).clone())
}

#[derive(Deserialize)]
struct ModelsQuery {
    #[serde(rename = "providerId")]
    provider_id: Option<String>,
}

async fn get_ai(State(state): State<AppState>) -> Json<Value> {
    let pub_ai = read_ai_store(&ai_settings_path(&state.data_dir)).public();
    Json(serde_json::to_value(pub_ai).unwrap_or_default())
}

async fn save_ai(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(input): Json<Value>,
) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    let path = ai_settings_path(&state.data_dir);
    let current = read_ai_store(&path);
    let clear_key = input
        .get("clearApiKey")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let next = match current.upsert_provider(&input, !clear_key) {
        Ok(s) => s,
        Err(e) => return json_err(StatusCode::BAD_REQUEST, e.to_string()),
    };
    if let Err(e) = write_ai_store(&path, &next) {
        return json_err(StatusCode::BAD_REQUEST, e.to_string());
    }
    Json(next.public()).into_response()
}

async fn select_ai_provider(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(input): Json<Value>,
) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    let Some(provider_id) = input
        .get("providerId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return json_err(StatusCode::BAD_REQUEST, "请指定要切换的供应商");
    };
    let path = ai_settings_path(&state.data_dir);
    let current = read_ai_store(&path);
    let next = match current.select_provider(provider_id) {
        Ok(s) => s,
        Err(e) => return json_err(StatusCode::NOT_FOUND, e.to_string()),
    };
    if let Err(e) = write_ai_store(&path, &next) {
        return json_err(StatusCode::BAD_REQUEST, e.to_string());
    }
    Json(next.public()).into_response()
}

async fn delete_ai_provider(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(input): Json<Value>,
) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    let Some(provider_id) = input
        .get("providerId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return json_err(StatusCode::BAD_REQUEST, "请指定要删除的供应商");
    };
    let path = ai_settings_path(&state.data_dir);
    let current = read_ai_store(&path);
    let next = match current.delete_provider(provider_id) {
        Ok(s) => s,
        Err(e) => return json_err(StatusCode::BAD_REQUEST, e.to_string()),
    };
    if let Err(e) = write_ai_store(&path, &next) {
        return json_err(StatusCode::BAD_REQUEST, e.to_string());
    }
    Json(next.public()).into_response()
}

async fn get_ai_models(
    State(state): State<AppState>,
    Query(query): Query<ModelsQuery>,
) -> Response {
    let store = read_ai_store(&ai_settings_path(&state.data_dir));
    let (provider_id, settings) = match query
        .provider_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(pid) => match store.provider_by_id(pid) {
            Some(p) => (p.id.clone(), p.as_settings()),
            None => return json_err(StatusCode::NOT_FOUND, "找不到指定的供应商配置"),
        },
        None => (store.active_provider().id.clone(), store.active_settings()),
    };
    match state.llm.fetch_models(&settings).await {
        Ok(models) => Json(json!({
            "models": models,
            "baseUrl": settings.base_url,
            "providerId": provider_id
        }))
        .into_response(),
        Err(e) => json_err(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

async fn post_ai_models(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(input): Json<Value>,
) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    let store = read_ai_store(&ai_settings_path(&state.data_dir));
    let settings = match store.settings_for_preview(&input) {
        Ok(s) => s,
        Err(e) => return json_err(StatusCode::BAD_REQUEST, e.to_string()),
    };
    match state.llm.fetch_models(&settings).await {
        Ok(models) => Json(json!({ "models": models, "baseUrl": settings.base_url })).into_response(),
        Err(e) => json_err(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

async fn select_ai_model(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(input): Json<Value>,
) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    let path = ai_settings_path(&state.data_dir);
    let current = read_ai_store(&path);
    let requested_provider_id = input
        .get("providerId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let target_provider = match requested_provider_id {
        Some(pid) => match current.provider_by_id(pid) {
            Some(p) => p,
            None => return json_err(StatusCode::CONFLICT, "供应商配置已变化，请重新获取模型列表"),
        },
        None => current.active_provider(),
    };
    let base_url = input.get("baseUrl").and_then(|v| v.as_str()).unwrap_or("");
    if base_url != target_provider.base_url {
        return json_err(StatusCode::CONFLICT, "接口配置已变化，请重新获取模型列表");
    }
    let model = input
        .get("model")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    if model.is_empty() {
        return json_err(StatusCode::BAD_REQUEST, "请选择或输入模型 ID");
    }
    let next = match current.upsert_provider(
        &json!({
            "providerId": target_provider.id,
            "model": model,
            "activate": true
        }),
        true,
    ) {
        Ok(s) => s,
        Err(e) => return json_err(StatusCode::BAD_REQUEST, e.to_string()),
    };
    if let Err(e) = write_ai_store(&path, &next) {
        return json_err(StatusCode::BAD_REQUEST, e.to_string());
    }
    Json(next.public()).into_response()
}

async fn test_ai(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(input): Json<Value>,
) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    let store = read_ai_store(&ai_settings_path(&state.data_dir));
    let settings = match store.settings_for_preview(&input) {
        Ok(s) => s,
        Err(e) => return json_err(StatusCode::BAD_REQUEST, e.to_string()),
    };
    if settings.model.is_empty() {
        return json_err(StatusCode::BAD_REQUEST, "请填写模型名称");
    }
    match state.llm.test_connection(&settings).await {
        Ok((reply, latency_ms)) => Json(json!({ "reply": reply, "latencyMs": latency_ms })).into_response(),
        Err(e) => json_err(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

async fn get_app_settings(State(state): State<AppState>) -> Json<Value> {
    Json(build_app_status(&state))
}

async fn reject_shortcut_connect() -> Response {
    json_err(StatusCode::FORBIDDEN, "不允许注册后台控制通道")
}

async fn post_app_settings(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(input): Json<Value>,
) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    let current = state.runtime.lock().unwrap().app_settings.clone();
    let next = match normalize_app_settings(&input, &current, current_platform_name()) {
        Ok(s) => s,
        Err(e) => return json_err(StatusCode::BAD_REQUEST, e.to_string()),
    };

    let changing_shortcut = input
        .as_object()
        .is_some_and(|o| o.contains_key("assistantShortcut"));
    let mut applied_shortcut = false;
    if changing_shortcut && !state.headless {
        let (tx, rx) = oneshot::channel();
        let _ = state.cmd_tx.send(ServerCommand::ApplyShortcut {
            shortcut: next.assistant_shortcut.clone(),
            reply: tx,
        });
        match rx.await {
            Ok(Ok(st)) => {
                state.runtime.lock().unwrap().shortcut_status = st;
                applied_shortcut = true;
            }
            Ok(Err(err)) => {
                let active = state.runtime.lock().unwrap().shortcut_status.active_shortcut.clone();
                return (
                    StatusCode::CONFLICT,
                    Json(json!({ "error": err, "activeShortcut": active })),
                )
                    .into_response();
            }
            Err(_) => return json_err(StatusCode::INTERNAL_SERVER_ERROR, "无法更新全局快捷键"),
        }
    }

    let changing_autostart = input
        .as_object()
        .is_some_and(|o| o.contains_key("autostartEnabled"));
    let prev_autostart = state.autostart.is_enabled();
    if changing_autostart {
        if let Err(e) = state.autostart.apply(next.autostart_enabled) {
            if applied_shortcut {
                let (tx, rx) = oneshot::channel();
                let _ = state.cmd_tx.send(ServerCommand::ApplyShortcut {
                    shortcut: current.assistant_shortcut.clone(),
                    reply: tx,
                });
                let _ = rx.await;
            }
            return json_err(StatusCode::BAD_REQUEST, e.to_string());
        }
    }

    if let Err(e) = write_app_settings(&app_settings_path(&state.data_dir), &next) {
        if changing_autostart && state.autostart.is_enabled() != prev_autostart {
            let _ = state.autostart.apply(prev_autostart);
        }
        return json_err(StatusCode::BAD_REQUEST, e.to_string());
    }
    if next.assistant_history_limit != current.assistant_history_limit {
        let _ = trim_assistant_history(
            &assistant_history_path(&state.data_dir),
            next.assistant_history_limit,
        );
    }
    state.runtime.lock().unwrap().app_settings = next;
    Json(build_app_status(&state)).into_response()
}

async fn post_preferences(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(input): Json<Value>,
) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    let Some(sec) = input.get("whisperSec").and_then(|v| v.as_i64()) else {
        return json_err(StatusCode::BAD_REQUEST, "碎碎念间隔必须是 30 至 86400 的整数秒");
    };
    if !(30..=86400).contains(&sec) {
        return json_err(StatusCode::BAD_REQUEST, "碎碎念间隔必须是 30 至 86400 的整数秒");
    }
    let mut cfg = match read_merged_config(&state.default_config_file, &state.user_config_file) {
        Ok(c) => c,
        Err(e) => return json_err(StatusCode::BAD_REQUEST, e.to_string()),
    };
    if let Some(obj) = cfg.as_object_mut() {
        let mut refresh = obj
            .get("eventsRefreshSec")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        refresh.insert("whisper".into(), json!(sec));
        obj.insert("eventsRefreshSec".into(), Value::Object(refresh));
    }
    if let Err(e) = write_json_atomic(&state.user_config_file, &cfg) {
        return json_err(StatusCode::BAD_REQUEST, e.to_string());
    }
    let _ = state.cmd_tx.send(ServerCommand::ConfigUpdated(cfg));
    Json(json!({ "whisperSec": sec })).into_response()
}

async fn get_assistant_session(State(state): State<AppState>) -> Json<Value> {
    let session = state.runtime.lock().unwrap().assistant_session.clone();
    Json(serde_json::to_value(session).unwrap_or_default())
}

async fn clear_assistant_session(headers: HeaderMap, State(state): State<AppState>) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    state.runtime.lock().unwrap().assistant_session.clear();
    Json(json!({ "ok": true })).into_response()
}

async fn get_assistant_history(State(state): State<AppState>) -> Json<Value> {
    let limit = state
        .runtime
        .lock()
        .unwrap()
        .app_settings
        .assistant_history_limit;
    let store = read_assistant_history(&assistant_history_path(&state.data_dir), limit);
    Json(json!({
        "limit": limit,
        "sessions": store.sessions,
    }))
}

async fn select_assistant_history(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(input): Json<Value>,
) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    let id = input
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    if !is_valid_session_id(id) {
        return json_err(StatusCode::BAD_REQUEST, "历史会话 ID 无效");
    }
    let limit = state
        .runtime
        .lock()
        .unwrap()
        .app_settings
        .assistant_history_limit;
    let store = read_assistant_history(&assistant_history_path(&state.data_dir), limit);
    let Some(found) = store.sessions.into_iter().find(|s| s.id == id) else {
        return json_err(StatusCode::NOT_FOUND, "找不到指定的历史对话");
    };
    let session = AssistantSession {
        id: Some(found.id.clone()),
        mode: found.mode.clone(),
        turns: found
            .turns
            .iter()
            .map(|t| SessionTurn {
                question: t.question.clone(),
                model: t.model.clone(),
                mode: t.mode.clone(),
                status: "done".to_string(),
                answer: t.answer.clone(),
                error: None,
            })
            .collect(),
    };
    state.runtime.lock().unwrap().assistant_session = session;
    Json(json!({ "session": found })).into_response()
}

async fn delete_assistant_history(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(input): Json<Value>,
) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    let id = input
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    if !is_valid_session_id(id) {
        return json_err(StatusCode::BAD_REQUEST, "历史会话 ID 无效");
    }
    let limit = state
        .runtime
        .lock()
        .unwrap()
        .app_settings
        .assistant_history_limit;
    let store = match delete_assistant_history_session(
        &assistant_history_path(&state.data_dir),
        id,
        limit,
    ) {
        Ok(s) => s,
        Err(e) => return json_err(StatusCode::BAD_REQUEST, e.to_string()),
    };
    if let Ok(mut rt) = state.runtime.lock() {
        if rt.assistant_session.id.as_deref() == Some(id) {
            rt.assistant_session.id = None;
        }
    }
    Json(json!({
        "limit": limit,
        "sessions": store.sessions,
    }))
    .into_response()
}

async fn clear_assistant_history_route(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    let limit = state
        .runtime
        .lock()
        .unwrap()
        .app_settings
        .assistant_history_limit;
    if let Err(e) = clear_assistant_history(&assistant_history_path(&state.data_dir)) {
        return json_err(StatusCode::BAD_REQUEST, e.to_string());
    }
    if let Ok(mut rt) = state.runtime.lock() {
        rt.assistant_session.id = None;
    }
    Json(json!({
        "limit": limit,
        "sessions": [],
    }))
    .into_response()
}

async fn post_assistant_ask(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(input): Json<Value>,
) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    let text = input
        .get("text")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().chars().take(8000).collect::<String>())
        .unwrap_or_default();
    if text.is_empty() {
        return json_err(StatusCode::BAD_REQUEST, "请输入内容后再提问");
    }
    let mode = match input.get("mode").and_then(|v| v.as_str()) {
        Some("translate") => "translate",
        Some("summary") => "summary",
        Some("explain") => "explain",
        Some("pet") => "pet",
        _ => "ask",
    };

    let settings = read_ai_settings(&ai_settings_path(&state.data_dir));
    if settings.model.is_empty() {
        return json_err(StatusCode::BAD_REQUEST, "请先在桌宠设置中配置 AI 模型");
    }

    let messages = if mode == "pet" {
        let cfg = read_merged_config(&state.default_config_file, &state.user_config_file)
            .unwrap_or(Value::Null);
        let rounds = cfg
            .get("chatMemoryRounds")
            .and_then(|v| v.as_u64())
            .unwrap_or(5) as usize;
        let mem = load_memory(&memory_path(&state.data_dir), "dafeiyu");
        let mut msgs: Vec<ChatMessage> = slice_recent_rounds(&mem, rounds)
            .into_iter()
            .map(|m| ChatMessage {
                role: m.role,
                content: m.content,
            })
            .collect();
        msgs.push(ChatMessage {
            role: "user".to_string(),
            content: text.clone(),
        });
        msgs
    } else {
        match validate_assistant_messages(input.get("history"), &text) {
            Ok(m) => m,
            Err(e) => return json_err(StatusCode::BAD_REQUEST, e.to_string()),
        }
    };

    let system = if mode == "pet" {
        let cfg = read_merged_config(&state.default_config_file, &state.user_config_file)
            .unwrap_or(Value::Null);
        let persona = cfg
            .get("whisperPrompt")
            .and_then(|v| v.as_str())
            .unwrap_or("你是大肥鱼，是主人桌面上的Q版蓝发小女仆。自然、温柔、俏皮地回复主人。");
        format!("{persona}\n当前在与主人进行有记忆对话，回复自然简洁。")
    } else {
        let base = match mode {
            "translate" => "你是翻译助手：把用户提供的文本翻译成中文；若原文本身是中文，则翻译成英文。只输出译文，不附加说明。",
            "summary" => "你是总结助手：用简洁的中文分点总结用户提供的文本，保留关键信息，不添加原文没有的内容。",
            "explain" => "你是解释助手：用通俗易懂的中文解释用户提供的概念或文本，必要时举例说明。",
            _ => "你是桌面快捷问答助手，请直接、准确地回答用户的问题，保持简洁。",
        };
        format!("{base}\n请使用 Markdown 排版；数学公式用 $...$ 或 $$...$$，代码使用注明语言的围栏代码块。不要把整条回答包进一个代码块。")
    };

    let requested_session_id = input
        .get("sessionId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| is_valid_session_id(s))
        .map(String::from);

    let want_stream = input.get("stream").and_then(|v| v.as_bool()) == Some(true)
        || headers
            .get(header::ACCEPT)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|a| a.contains("text/event-stream"));

    if want_stream {
        let (tx, rx) = mpsc::unbounded_channel::<Result<SseEvent, Infallible>>();
        let cancel = CancellationToken::new();
        let cancel_bg = cancel.clone();
        let state_bg = state.clone();
        let text_bg = text.clone();
        let mode_str = mode.to_string();
        let model_name = settings.model.clone();
        let sid_bg = requested_session_id.clone();

        tokio::spawn(async move {
            let tx_delta = tx.clone();
            let res = state_bg
                .llm
                .stream_completion(&settings, &system, &messages, cancel_bg, |chunk| {
                    let ev = SseEvent::default()
                        .event("delta")
                        .data(json!({ "text": chunk }).to_string());
                    tx_delta.send(Ok(ev)).is_ok()
                })
                .await;
            match res {
                Ok(full) => {
                    let sid = record_completed_assistant_turn(
                        &state_bg,
                        sid_bg.as_deref(),
                        &mode_str,
                        &model_name,
                        &text_bg,
                        &full,
                    );
                    let _ = tx.send(Ok(SseEvent::default()
                        .event("done")
                        .data(json!({ "sessionId": sid }).to_string())));
                }
                Err(err) => {
                    let _ = tx.send(Ok(SseEvent::default()
                        .event("error")
                        .data(json!({ "error": err.to_string() }).to_string())));
                }
            }
        });

        struct CancelOnDrop {
            rx: mpsc::UnboundedReceiver<Result<SseEvent, Infallible>>,
            cancel: CancellationToken,
        }
        impl Drop for CancelOnDrop {
            fn drop(&mut self) {
                self.cancel.cancel();
            }
        }
        impl Stream for CancelOnDrop {
            type Item = Result<SseEvent, Infallible>;
            fn poll_next(
                mut self: std::pin::Pin<&mut Self>,
                cx: &mut std::task::Context<'_>,
            ) -> std::task::Poll<Option<Self::Item>> {
                self.rx.poll_recv(cx)
            }
        }

        let stream = CancelOnDrop { rx, cancel };
        let mut resp = Sse::new(stream).into_response();
        resp.headers_mut()
            .insert(header::CACHE_CONTROL, "no-cache, no-transform".parse().unwrap());
        resp.headers_mut()
            .insert("x-accel-buffering", "no".parse().unwrap());
        resp
    } else {
        let cancel = CancellationToken::new();
        let cancel_drop = cancel.clone();
        struct DropGuard(CancellationToken);
        impl Drop for DropGuard {
            fn drop(&mut self) {
                self.0.cancel();
            }
        }
        let _guard = DropGuard(cancel_drop);
        match state
            .llm
            .complete(&settings, &system, &messages, cancel)
            .await
        {
            Ok(reply) => {
                let trimmed = reply.trim().to_string();
                let sid = record_completed_assistant_turn(
                    &state,
                    requested_session_id.as_deref(),
                    mode,
                    &settings.model,
                    &text,
                    &trimmed,
                );
                (
                    StatusCode::OK,
                    [(header::CACHE_CONTROL, "no-store")],
                    Json(json!({ "reply": trimmed, "sessionId": sid })),
                )
                    .into_response()
            }
            Err(e) => json_err(StatusCode::BAD_REQUEST, e.to_string()),
        }
    }
}

fn record_completed_assistant_turn(
    state: &AppState,
    session_id: Option<&str>,
    mode: &str,
    model: &str,
    question: &str,
    answer: &str,
) -> String {
    if mode == "pet" {
        let _ = append_round(&memory_path(&state.data_dir), "dafeiyu", question, answer, None);
        bump_say_state(state, "dafeiyu", answer, None);
        let _ = state.cmd_tx.send(ServerCommand::ShowBubble {
            text: answer.to_string(),
            meme: None,
        });
    }
    let (limit, fallback_sid) = match state.runtime.lock() {
        Ok(rt) => (
            rt.app_settings.assistant_history_limit,
            rt.assistant_session.id.clone(),
        ),
        Err(_) => (0, None),
    };
    let effective_input = session_id.or(fallback_sid.as_deref());
    let persisted_sid = record_assistant_history_turn(
        &assistant_history_path(&state.data_dir),
        limit,
        effective_input,
        mode,
        model,
        question,
        answer,
    )
    .unwrap_or_else(|_| {
        effective_input
            .map(String::from)
            .unwrap_or_else(dafeiyu_ai::generate_session_id)
    });

    if let Ok(mut rt) = state.runtime.lock() {
        rt.assistant_session.id = Some(persisted_sid.clone());
        rt.assistant_session.mode = mode.to_string();
        rt.assistant_session.push_turn(SessionTurn {
            question: question.to_string(),
            model: model.to_string(),
            mode: mode.to_string(),
            status: "done".to_string(),
            answer: answer.to_string(),
            error: None,
        });
    }
    persisted_sid
}

async fn open_settings(headers: HeaderMap, State(state): State<AppState>) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    let _ = state.cmd_tx.send(ServerCommand::OpenSettings);
    Json(json!({ "ok": true })).into_response()
}

async fn open_assistant(headers: HeaderMap, State(state): State<AppState>) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    let _ = state
        .cmd_tx
        .send(ServerCommand::OpenAssistant { mode: None });
    Json(json!({ "ok": true })).into_response()
}

async fn trigger_shutdown(headers: HeaderMap, State(state): State<AppState>) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    let _ = state.cmd_tx.send(ServerCommand::Shutdown);
    Json(json!({ "ok": true })).into_response()
}

#[derive(Deserialize)]
struct PetQuery {
    pet: Option<String>,
}

fn pet_exists(state: &AppState, pet_id: &str) -> bool {
    read_merged_config(&state.default_config_file, &state.user_config_file)
        .ok()
        .and_then(|cfg| {
            cfg.get("pets")?
                .as_array()?
                .iter()
                .find(|p| p.get("id").and_then(|v| v.as_str()) == Some(pet_id))
                .map(|_| true)
        })
        .unwrap_or(false)
}

fn bump_say_state(state: &AppState, pet_id: &str, text: &str, meme: Option<&str>) {
    if let Ok(mut rt) = state.runtime.lock() {
        let entry = rt.poll_states.entry(pet_id.to_string()).or_default();
        entry.say.counter += 1;
        entry.say.data = json!({ "text": text, "meme": meme });
    }
}

async fn get_pet_config(State(state): State<AppState>) -> Response {
    match read_merged_config(&state.default_config_file, &state.user_config_file) {
        Ok(cfg) => Json(json!({ "main": cfg })).into_response(),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn put_pet_config(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(input): Json<Value>,
) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    match validate_and_save_config(&state.default_config_file, &state.user_config_file, &input) {
        Ok(merged) => {
            let _ = state.cmd_tx.send(ServerCommand::ConfigUpdated(merged.clone()));
            Json(json!({ "main": merged })).into_response()
        }
        Err(e) => json_err(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

async fn get_pet_state(State(state): State<AppState>) -> Json<Value> {
    let rt = state.runtime.lock().unwrap();
    let mut pets_map = serde_json::Map::new();
    for (id, slot) in &rt.poll_states {
        pets_map.insert(
            id.clone(),
            json!({
                "say": { "counter": slot.say.counter, "data": slot.say.data },
                "anim": { "counter": slot.anim.counter, "data": slot.anim.data },
                "sleep": { "counter": slot.sleep.counter, "data": slot.sleep.data },
            }),
        );
    }
    Json(json!({ "sections": {}, "pets": pets_map }))
}

async fn post_pet_sleep(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<PetQuery>,
) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    let pet_id = query.pet.unwrap_or_else(|| "dafeiyu".to_string());
    if !pet_exists(&state, &pet_id) {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "reason": "pet-not-found" })),
        )
            .into_response();
    }
    let res = {
        let mut rt = state.runtime.lock().unwrap();
        let res = rt.sleep_store.set_sleeping(&pet_id, true);
        let entry = rt.poll_states.entry(pet_id).or_default();
        if res.changed {
            entry.sleep.counter += 1;
        }
        entry.sleep.data = json!({ "sleeping": true, "animation": SLEEP_ANIMATION });
        res
    };
    let _ = state.cmd_tx.send(ServerCommand::SetSleep(true));
    Json(res).into_response()
}

async fn post_pet_wake(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<PetQuery>,
) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    let pet_id = query.pet.unwrap_or_else(|| "dafeiyu".to_string());
    if !pet_exists(&state, &pet_id) {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "reason": "pet-not-found" })),
        )
            .into_response();
    }
    let res = {
        let mut rt = state.runtime.lock().unwrap();
        let res = rt.sleep_store.set_sleeping(&pet_id, false);
        let entry = rt.poll_states.entry(pet_id).or_default();
        if res.changed {
            entry.sleep.counter += 1;
        }
        entry.sleep.data = json!({ "sleeping": false, "animation": null });
        res
    };
    let _ = state.cmd_tx.send(ServerCommand::SetSleep(false));
    Json(res).into_response()
}

fn pick_optional_meme(cfg: &Value, assets_dir: &Path) -> Option<String> {
    let enabled = cfg
        .get("whisperImageEnabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !enabled {
        return None;
    }
    let memes: Vec<String> = match cfg.get("memes") {
        Some(Value::Object(map)) => map
            .keys()
            .filter(|name| assets_dir.join("memes").join(format!("{name}.png")).exists())
            .cloned()
            .collect(),
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|x| x.as_str())
            .filter(|name| assets_dir.join("memes").join(format!("{name}.png")).exists())
            .map(String::from)
            .collect(),
        _ => Vec::new(),
    };
    if memes.is_empty() {
        return None;
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as usize)
        .unwrap_or(0);
    Some(memes[nanos % memes.len()].clone())
}

async fn execute_pet_whisper(state: &AppState, pet_id: &str) -> Result<Value, (StatusCode, String)> {
    if state.runtime.lock().unwrap().sleep_store.is_sleeping(pet_id) {
        return Ok(json!({ "ok": false, "reason": "sleeping" }));
    }
    let cfg = read_merged_config(&state.default_config_file, &state.user_config_file)
        .unwrap_or(Value::Null);
    let system = cfg
        .get("whisperPrompt")
        .and_then(|v| v.as_str())
        .unwrap_or("你叫大肥鱼，自然俏皮地说一句日常碎碎念，20字以内。");
    let settings = read_ai_settings(&ai_settings_path(&state.data_dir));
    if settings.model.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "请先在桌宠设置中配置 AI 模型".to_string()));
    }
    let cancel = CancellationToken::new();
    let messages = vec![ChatMessage {
        role: "user".to_string(),
        content: "现在随口说一句日常碎碎念吧。".to_string(),
    }];
    match state.llm.complete(&settings, system, &messages, cancel).await {
        Ok(reply) => {
            if state.runtime.lock().unwrap().sleep_store.is_sleeping(pet_id) {
                return Ok(json!({ "ok": false, "reason": "sleeping" }));
            }
            let text = reply.trim().to_string();
            let meme = pick_optional_meme(&cfg, &state.assets_dir);
            bump_say_state(state, pet_id, &text, meme.as_deref());
            let _ = state.cmd_tx.send(ServerCommand::ShowBubble { text, meme });
            Ok(json!({ "ok": true }))
        }
        Err(e) => Err((StatusCode::BAD_REQUEST, e.to_string())),
    }
}

async fn post_pet_whisper(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<PetQuery>,
) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    let pet_id = query.pet.unwrap_or_else(|| "dafeiyu".to_string());
    match execute_pet_whisper(&state, &pet_id).await {
        Ok(v) => Json(v).into_response(),
        Err((status, msg)) => json_err(status, msg),
    }
}

async fn post_pet_chat(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<PetQuery>,
    Json(input): Json<Value>,
) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    let pet_id = query.pet.unwrap_or_else(|| "dafeiyu".to_string());
    if state.runtime.lock().unwrap().sleep_store.is_sleeping(&pet_id) {
        return Json(json!({ "ok": false, "reason": "sleeping" })).into_response();
    }
    let text = input
        .get("text")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    if text.is_empty() {
        return json_err(StatusCode::BAD_REQUEST, "请输入对话内容");
    }
    if text.chars().count() > 2000 {
        return json_err(StatusCode::BAD_REQUEST, "消息过长（限 2000 字）");
    }
    let settings = read_ai_settings(&ai_settings_path(&state.data_dir));
    if settings.model.is_empty() {
        return json_err(StatusCode::BAD_REQUEST, "请先在桌宠设置中配置 AI 模型");
    }
    let cfg = read_merged_config(&state.default_config_file, &state.user_config_file)
        .unwrap_or(Value::Null);
    let system = cfg
        .get("whisperPrompt")
        .and_then(|v| v.as_str())
        .unwrap_or("你叫大肥鱼，自然俏皮地回复主人。");
    let rounds = cfg
        .get("chatMemoryRounds")
        .and_then(|v| v.as_u64())
        .unwrap_or(5) as usize;
    let mem = load_memory(&memory_path(&state.data_dir), &pet_id);
    let mut messages: Vec<ChatMessage> = slice_recent_rounds(&mem, rounds)
        .into_iter()
        .map(|m| ChatMessage {
            role: m.role,
            content: m.content,
        })
        .collect();
    messages.push(ChatMessage {
        role: "user".to_string(),
        content: text.to_string(),
    });

    let cancel = CancellationToken::new();
    match state.llm.complete(&settings, system, &messages, cancel).await {
        Ok(reply) => {
            // 睡眠竞态保护：生成中途入睡时，迟到回复不得写记忆或弹气泡
            if state.runtime.lock().unwrap().sleep_store.is_sleeping(&pet_id) {
                return Json(json!({ "ok": false, "reason": "sleeping" })).into_response();
            }
            let reply_trimmed = reply.trim().to_string();
            let meme = pick_optional_meme(&cfg, &state.assets_dir);
            let _ = append_round(
                &memory_path(&state.data_dir),
                &pet_id,
                text,
                &reply_trimmed,
                None,
            );
            bump_say_state(&state, &pet_id, &reply_trimmed, meme.as_deref());
            let _ = state.cmd_tx.send(ServerCommand::ShowBubble {
                text: reply_trimmed,
                meme,
            });
            Json(json!({ "ok": true })).into_response()
        }
        Err(e) => json_err(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

async fn post_pet_anim(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<PetQuery>,
    Json(input): Json<Value>,
) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    let pet_id = query.pet.unwrap_or_else(|| "dafeiyu".to_string());
    if state.runtime.lock().unwrap().sleep_store.is_sleeping(&pet_id) {
        return Json(json!({ "ok": false, "reason": "sleeping" })).into_response();
    }
    let Some(name) = input.get("name").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) else {
        return json_err(StatusCode::BAD_REQUEST, "缺少动画名称");
    };
    if let Ok(mut rt) = state.runtime.lock() {
        let entry = rt.poll_states.entry(pet_id).or_default();
        entry.anim.counter += 1;
        entry.anim.data = json!(name);
    }
    let _ = state.cmd_tx.send(ServerCommand::PlayAnim(name.to_string()));
    Json(json!({ "ok": true })).into_response()
}

fn resolve_broadcast_meme(cfg: &Value, assets_dir: &Path, requested: &str) -> Option<String> {
    let trimmed = requested.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return None;
    }
    let in_pool = match cfg.get("memes") {
        Some(Value::Object(map)) => map.contains_key(trimmed),
        Some(Value::Array(arr)) => arr.iter().any(|x| x.as_str() == Some(trimmed)),
        _ => false,
    };
    if !in_pool {
        return None;
    }
    if assets_dir.join("memes").join(format!("{trimmed}.png")).is_file() {
        Some(trimmed.to_string())
    } else {
        None
    }
}

async fn post_pet_broadcast(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<PetQuery>,
    Json(input): Json<Value>,
) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    let pet_id = query.pet.unwrap_or_else(|| "dafeiyu".to_string());
    if state.runtime.lock().unwrap().sleep_store.is_sleeping(&pet_id) {
        return Json(json!({ "ok": false, "reason": "sleeping" })).into_response();
    }
    let Some(text) = input.get("text").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) else {
        return json_err(StatusCode::BAD_REQUEST, "缺少广播文本");
    };
    let meme = match input
        .get("image")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw_img) => {
            let cfg = read_merged_config(&state.default_config_file, &state.user_config_file)
                .unwrap_or(Value::Null);
            match resolve_broadcast_meme(&cfg, &state.assets_dir, raw_img) {
                Some(name) => Some(name),
                None => {
                    return Json(json!({
                        "ok": false,
                        "reason": "unknown-image",
                        "message": format!("配图不在表情包池内：{raw_img}")
                    }))
                    .into_response();
                }
            }
        }
        None => None,
    };
    bump_say_state(&state, &pet_id, text, meme.as_deref());
    let _ = state.cmd_tx.send(ServerCommand::ShowBubble {
        text: text.to_string(),
        meme,
    });
    Json(json!({ "ok": true })).into_response()
}

async fn post_pet_reload(headers: HeaderMap, State(state): State<AppState>) -> Response {
    if let Err(resp) = check_origin(&headers, state.port) {
        return resp;
    }
    let _ = state.cmd_tx.send(ServerCommand::Reload);
    Json(json!({ "ok": true })).into_response()
}

fn safe_anim_path(assets_dir: &Path, file: &str, expected_ext: &str) -> Option<PathBuf> {
    if file.contains('/') || file.contains('\\') || file.contains("..") {
        return None;
    }
    let stem = file.strip_suffix(expected_ext)?;
    if stem.is_empty() {
        return None;
    }
    Some(assets_dir.join("webm").join(format!("{stem}.webm")))
}

async fn serve_webm_thumb(
    State(state): State<AppState>,
    AxumPath(file): AxumPath<String>,
) -> Response {
    let Some(path) = safe_anim_path(&state.assets_dir, &file, ".webm") else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    match tokio::fs::read(path).await {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, "video/webm"),
                (header::CACHE_CONTROL, "public, max-age=3600"),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Linux WebKitGTK 设置页预览兜底：直接用 Rust 解码首帧并输出透明 PNG。
async fn serve_png_preview(
    State(state): State<AppState>,
    AxumPath(file): AxumPath<String>,
) -> Response {
    let Some(path) = safe_anim_path(&state.assets_dir, &file, ".png") else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let decoded = tokio::task::spawn_blocking(move || dafeiyu_video::decode_first_frame(&path)).await;
    let Ok(Ok(frame)) = decoded else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut straight = frame.premultiplied_rgba;
    for px in straight.chunks_exact_mut(4) {
        let a = px[3] as u16;
        if a > 0 && a < 255 {
            px[0] = ((px[0] as u16 * 255) / a).min(255) as u8;
            px[1] = ((px[1] as u16 * 255) / a).min(255) as u8;
            px[2] = ((px[2] as u16 * 255) / a).min(255) as u8;
        }
    }
    let mut buf = Cursor::new(Vec::new());
    let encoder = image::codecs::png::PngEncoder::new(&mut buf);
    if encoder
        .write_image(&straight, frame.width, frame.height, ColorType::Rgba8.into())
        .is_err()
    {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    (
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "public, max-age=3600"),
        ],
        buf.into_inner(),
    )
        .into_response()
}

async fn serve_meme_png(
    State(state): State<AppState>,
    AxumPath(file): AxumPath<String>,
) -> Response {
    if file.contains('/') || file.contains('\\') || file.contains("..") || !file.ends_with(".png") {
        return StatusCode::BAD_REQUEST.into_response();
    }
    match tokio::fs::read(state.assets_dir.join("memes").join(file)).await {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, "image/png"),
                (header::CACHE_CONTROL, "public, max-age=3600"),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_broadcast_meme_validates_pool_and_blocks_traversal() {
        let assets_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let cfg = json!({ "memes": { "可爱": "卖萌立绘" } });
        assert_eq!(resolve_broadcast_meme(&cfg, &assets_dir, "可爱").as_deref(), Some("可爱"));
        assert!(resolve_broadcast_meme(&cfg, &assets_dir, "不存在的图").is_none());
        assert!(resolve_broadcast_meme(&cfg, &assets_dir, "../logo").is_none());
        assert!(resolve_broadcast_meme(&cfg, &assets_dir, "Ciallo").is_none());
    }

    #[test]
    fn trigger_whisper_from_non_tokio_thread_does_not_panic() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let tmp = std::env::temp_dir().join(format!("dafeiyu-srv-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let assets_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel();

        let handle = rt
            .block_on(start_server(ServerInit {
                assets_dir,
                data_dir: tmp.clone(),
                exec_path: std::env::current_exe().unwrap(),
                version: "2.0.0-test".to_string(),
                auto_whisper: false,
                initial_shortcut_status: ShortcutStatus::default(),
                cmd_tx,
                headless: true,
            }))
            .unwrap();

        // 模拟原生 GUI 主线程（无 Tokio 上下文）点击「现在碎碎念一句」
        let spawned = std::thread::spawn(move || {
            handle.trigger_whisper_in_background();
        });
        spawned.join().expect("在非 Tokio 线程触发碎碎念不应 panic");

        // 未配置模型时应友好弹出提示气泡而非崩溃
        let msg = rt.block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(10), cmd_rx.recv())
                .await
                .ok()
                .flatten()
        });
        assert!(matches!(msg, Some(ServerCommand::ShowBubble { .. })));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
