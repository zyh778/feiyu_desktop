//! OpenAI 兼容模型客户端：/models 发现、连接测试、SSE 增量流式转发与普通 JSON 回退。

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use futures_util::StreamExt;
use reqwest::redirect::Policy;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::settings::{mask_secret, AiSettings};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelEntry {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmStatus {
    pub backend: &'static str,
    pub busy: bool,
    pub last_success_at: Option<String>,
    pub last_error: Option<String>,
}

impl Default for LlmStatus {
    fn default() -> Self {
        Self {
            backend: "openai-compatible",
            busy: false,
            last_success_at: None,
            last_error: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ApiLlmClient {
    http: Client,
    status: Arc<Mutex<LlmStatus>>,
}

struct BusyGuard {
    status: Arc<Mutex<LlmStatus>>,
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        if let Ok(mut s) = self.status.lock() {
            s.busy = false;
        }
    }
}

impl Default for ApiLlmClient {
    fn default() -> Self {
        Self::new()
    }
}

impl ApiLlmClient {
    pub fn new() -> Self {
        let http = Client::builder()
            .redirect(Policy::none())
            .build()
            .expect("build reqwest client");
        Self {
            http,
            status: Arc::new(Mutex::new(LlmStatus::default())),
        }
    }

    pub fn status(&self) -> LlmStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub async fn fetch_models(&self, settings: &AiSettings) -> Result<Vec<ModelEntry>> {
        let mut url = Url::parse(&settings.base_url)?;
        let base_path = url
            .path()
            .trim_end_matches('/')
            .trim_end_matches("/chat/completions");
        let next_path = if base_path.ends_with("/models") {
            base_path.to_string()
        } else {
            format!("{base_path}/models")
        };
        url.set_path(&next_path);

        let mut req = self
            .http
            .get(url)
            .header("accept", "application/json")
            .timeout(Duration::from_secs(15));
        if !settings.api_key.is_empty() {
            req = req.header("authorization", format!("Bearer {}", settings.api_key));
        }

        let resp = req
            .send()
            .await
            .map_err(|e| anyhow!("{}", mask_secret(&e.to_string(), &settings.api_key)))?;
        let status = resp.status();
        let data: Value = resp.json().await.map_err(|_| {
            anyhow!("模型接口未返回 JSON（HTTP {}），可手动输入模型 ID", status.as_u16())
        })?;

        if !status.is_success() {
            let reason = data
                .pointer("/error/message")
                .and_then(|v| v.as_str())
                .or_else(|| data.get("message").and_then(|v| v.as_str()))
                .unwrap_or("请检查接口地址与密钥");
            let msg = format!("获取模型失败（HTTP {}）：{reason}", status.as_u16());
            bail!("{}", mask_secret(&msg, &settings.api_key));
        }

        let entries = data
            .get("data")
            .and_then(|v| v.as_array())
            .or_else(|| data.get("models").and_then(|v| v.as_array()))
            .ok_or_else(|| anyhow!("接口未返回兼容的模型列表，可手动输入模型 ID"))?;

        let mut models = BTreeMap::<String, ModelEntry>::new();
        for entry in entries {
            let id_opt = entry
                .as_str()
                .or_else(|| entry.get("id").and_then(|v| v.as_str()))
                .or_else(|| entry.get("name").and_then(|v| v.as_str()));
            let Some(raw_id) = id_opt else { continue };
            let id = raw_id.trim();
            if id.is_empty() || id.chars().count() > 200 {
                continue;
            }
            let name = entry
                .get("name")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().chars().take(200).collect::<String>())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| id.to_string());
            models
                .entry(id.to_string())
                .or_insert(ModelEntry { id: id.to_string(), name });
        }
        if models.is_empty() {
            bail!("接口没有返回可用模型，可手动输入模型 ID");
        }
        Ok(models.into_values().collect())
    }

    pub async fn test_connection(&self, settings: &AiSettings) -> Result<(String, u64)> {
        if settings.model.is_empty() {
            bail!("请先填写模型名称");
        }
        let started = Instant::now();
        let url = completion_url(&settings.base_url)?;
        let body = json!({
            "model": settings.model,
            "messages": [
                { "role": "system", "content": "只回复 OK。" },
                { "role": "user", "content": "连接测试" }
            ],
            "stream": false
        });
        let mut req = self
            .http
            .post(url)
            .header("content-type", "application/json")
            .header("accept", "application/json")
            .timeout(Duration::from_secs(20))
            .json(&body);
        if !settings.api_key.is_empty() {
            req = req.header("authorization", format!("Bearer {}", settings.api_key));
        }
        let resp = req
            .send()
            .await
            .map_err(|e| anyhow!("{}", mask_secret(&e.to_string(), &settings.api_key)))?;
        let status = resp.status();
        let data: Value = resp
            .json()
            .await
            .map_err(|_| anyhow!("接口返回了非 JSON 内容（HTTP {}）", status.as_u16()))?;
        if !status.is_success() {
            let reason = data
                .pointer("/error/message")
                .and_then(|v| v.as_str())
                .or_else(|| data.get("message").and_then(|v| v.as_str()))
                .unwrap_or("连接测试失败");
            bail!("{}", mask_secret(reason, &settings.api_key));
        }
        let reply = extract_json_reply(&data)?;
        Ok((reply, started.elapsed().as_millis() as u64))
    }

    /// 发起流式或非流式对话，支持中途取消并确保任何出口都释放 busy 锁。
    pub async fn stream_completion<F>(
        &self,
        settings: &AiSettings,
        system: &str,
        messages: &[ChatMessage],
        cancel: CancellationToken,
        on_delta: F,
    ) -> Result<String>
    where
        F: FnMut(&str) -> bool,
    {
        self.complete_with_mode(settings, system, messages, true, cancel, on_delta)
            .await
    }

    /// 发起普通非流式对话（stream=false），同样受 busy 锁和取消令牌保护。
    pub async fn complete(
        &self,
        settings: &AiSettings,
        system: &str,
        messages: &[ChatMessage],
        cancel: CancellationToken,
    ) -> Result<String> {
        self.complete_with_mode(settings, system, messages, false, cancel, |_| true)
            .await
    }

    async fn complete_with_mode<F>(
        &self,
        settings: &AiSettings,
        system: &str,
        messages: &[ChatMessage],
        want_stream: bool,
        cancel: CancellationToken,
        mut on_delta: F,
    ) -> Result<String>
    where
        F: FnMut(&str) -> bool,
    {
        if settings.model.is_empty() {
            bail!("请先填写模型名称");
        }
        {
            let mut st = self.status.lock().map_err(|_| anyhow!("内部状态锁异常"))?;
            if st.busy {
                bail!("大肥鱼正在想上一句话，请稍后再试");
            }
            st.busy = true;
        }
        let _guard = BusyGuard {
            status: Arc::clone(&self.status),
        };

        let result = self
            .run_completion(
                settings,
                system,
                messages,
                want_stream,
                cancel.clone(),
                &mut on_delta,
            )
            .await;

        if let Ok(mut st) = self.status.lock() {
            match &result {
                Ok(_) => {
                    st.last_success_at = Some(iso_now());
                    st.last_error = None;
                }
                Err(err) => {
                    if !cancel.is_cancelled() {
                        st.last_error = Some(mask_secret(&err.to_string(), &settings.api_key));
                    }
                }
            }
        }
        result.map_err(|e| anyhow!("{}", mask_secret(&e.to_string(), &settings.api_key)))
    }

    async fn run_completion<F>(
        &self,
        settings: &AiSettings,
        system: &str,
        messages: &[ChatMessage],
        want_stream: bool,
        cancel: CancellationToken,
        on_delta: &mut F,
    ) -> Result<String>
    where
        F: FnMut(&str) -> bool,
    {
        let mut api_msgs: Vec<ChatMessage> = Vec::with_capacity(messages.len() + 1);
        if !system.trim().is_empty() {
            api_msgs.push(ChatMessage {
                role: "system".to_string(),
                content: system.trim().to_string(),
            });
        }
        for m in messages {
            if matches!(m.role.as_str(), "user" | "assistant") && !m.content.is_empty() {
                api_msgs.push(m.clone());
            }
        }

        let resp = self
            .send_completion_request(settings, &api_msgs, want_stream, &cancel)
            .await?;

        let content_type = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_lowercase();

        if !content_type.contains("text/event-stream") {
            let status = resp.status();
            let data: Value = tokio::select! {
                _ = cancel.cancelled() => bail!("已取消生成"),
                r = resp.json() => r.map_err(|_| anyhow!("接口返回了非 JSON 内容（HTTP {}）", status.as_u16()))?,
            };
            let text = extract_json_reply(&data)?;
            let _ = on_delta(&text);
            return Ok(text);
        }

        let mut stream = resp.bytes_stream();
        let mut raw_buf = String::new();
        let mut collected = String::new();
        let mut completed = false;
        let mut current_event = String::new();
        let mut data_lines: Vec<String> = Vec::new();

        loop {
            let next_chunk = tokio::select! {
                _ = cancel.cancelled() => bail!("已取消生成"),
                chunk = stream.next() => chunk,
            };
            match next_chunk {
                Some(Ok(bytes)) => {
                    raw_buf.push_str(&String::from_utf8_lossy(&bytes));
                    while let Some(pos) = raw_buf.find('\n') {
                        let line = raw_buf[..pos].trim_end_matches('\r').to_string();
                        raw_buf.drain(..=pos);
                        if line.is_empty() {
                            if !data_lines.is_empty() {
                                let payload = data_lines.join("\n");
                                data_lines.clear();
                                let ev = std::mem::take(&mut current_event);
                                if handle_sse_event(&ev, &payload, &mut collected, on_delta)? {
                                    completed = true;
                                    break;
                                }
                            } else {
                                current_event.clear();
                            }
                        } else if let Some(rest) = line.strip_prefix("event:") {
                            current_event = rest.trim().to_string();
                        } else if let Some(rest) = line.strip_prefix("data:") {
                            data_lines.push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
                        }
                    }
                    if completed {
                        break;
                    }
                }
                Some(Err(err)) => bail!("流式传输中断：{err}"),
                None => {
                    if !data_lines.is_empty() {
                        let payload = data_lines.join("\n");
                        let ev = std::mem::take(&mut current_event);
                        if handle_sse_event(&ev, &payload, &mut collected, on_delta)? {
                            completed = true;
                        }
                    }
                    break;
                }
            }
        }

        if !completed {
            bail!("流式响应意外结束，请重新生成");
        }
        if collected.trim().is_empty() {
            bail!("接口没有返回正文，请检查模型名称和接口兼容性");
        }
        Ok(collected)
    }

    async fn send_completion_request(
        &self,
        settings: &AiSettings,
        api_msgs: &[ChatMessage],
        stream_flag: bool,
        cancel: &CancellationToken,
    ) -> Result<reqwest::Response> {
        #[derive(Serialize)]
        struct CompletionBody<'a> {
            model: &'a str,
            messages: &'a [ChatMessage],
            stream: bool,
        }
        let url = completion_url(&settings.base_url)?;
        let body = CompletionBody {
            model: &settings.model,
            messages: api_msgs,
            stream: stream_flag,
        };
        let mut req = self
            .http
            .post(url)
            .header("content-type", "application/json")
            .header(
                "accept",
                if stream_flag {
                    "text/event-stream"
                } else {
                    "application/json"
                },
            )
            .timeout(Duration::from_secs(60))
            .json(&body);
        if !settings.api_key.is_empty() {
            req = req.header("authorization", format!("Bearer {}", settings.api_key));
        }

        let resp = tokio::select! {
            _ = cancel.cancelled() => bail!("已取消生成"),
            r = req.send() => r?,
        };
        if !resp.status().is_success() {
            let status = resp.status();
            let data = resp.json::<Value>().await.ok();
            let reason = data
                .as_ref()
                .and_then(|d| {
                    d.pointer("/error/message")
                        .and_then(|v| v.as_str())
                        .or_else(|| d.get("message").and_then(|v| v.as_str()))
                })
                .map(String::from)
                .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
            let lower = reason.to_lowercase();
            if stream_flag
                && matches!(status.as_u16(), 400 | 422)
                && lower.contains("stream")
                && (lower.contains("not support")
                    || lower.contains("unsupported")
                    || lower.contains("not allowed")
                    || lower.contains("must be false")
                    || reason.contains("不支持"))
            {
                return Box::pin(self.send_completion_request(settings, api_msgs, false, cancel))
                    .await;
            }
            bail!("{reason}");
        }
        Ok(resp)
    }
}

fn handle_sse_event<F>(
    event_name: &str,
    payload: &str,
    collected: &mut String,
    on_delta: &mut F,
) -> Result<bool>
where
    F: FnMut(&str) -> bool,
{
    if payload.trim() == "[DONE]" {
        return Ok(true);
    }
    let data: Value =
        serde_json::from_str(payload).map_err(|_| anyhow!("接口返回了无效的流式数据"))?;
    if !data.is_object() {
        bail!("接口返回了无效的流式数据");
    }
    if event_name == "error" || data.get("error").is_some() {
        let msg = data
            .pointer("/error/message")
            .and_then(|v| v.as_str())
            .or_else(|| data.get("message").and_then(|v| v.as_str()))
            .unwrap_or("流式接口返回错误");
        bail!("{msg}");
    }
    let choice = data.pointer("/choices/0");
    let delta_text = choice
        .and_then(|c| {
            c.pointer("/delta/content")
                .or_else(|| c.get("text"))
                .and_then(|v| v.as_str())
        })
        .unwrap_or("");
    if !delta_text.is_empty() {
        collected.push_str(delta_text);
        if !on_delta(delta_text) {
            bail!("已取消生成");
        }
    }
    let finished = choice
        .and_then(|c| c.get("finish_reason"))
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.is_empty());
    Ok(finished)
}

pub fn completion_url(base_url: &str) -> Result<Url> {
    let mut url = Url::parse(base_url)?;
    let p = url.path().trim_end_matches('/');
    if !p.ends_with("/chat/completions") {
        url.set_path(&format!("{p}/chat/completions"));
    }
    Ok(url)
}

fn extract_json_reply(data: &Value) -> Result<String> {
    let content = data
        .pointer("/choices/0/message/content")
        .or_else(|| data.pointer("/choices/0/text"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if content.is_empty() {
        bail!("接口没有返回正文，请检查模型名称和接口兼容性");
    }
    Ok(content)
}

/// 严格校验快捷问答上下文（与 desktop/api-llm.mjs assistantMessages 对齐）。
pub fn validate_assistant_messages(history: Option<&Value>, text: &str) -> Result<Vec<ChatMessage>> {
    let mut out = Vec::new();
    if let Some(hist_val) = history.filter(|v| !v.is_null()) {
        let arr = hist_val
            .as_array()
            .ok_or_else(|| anyhow!("对话历史必须是最近六轮完整问答"))?;
        if arr.len() > 12 || arr.len() % 2 != 0 {
            bail!("对话历史必须是最近六轮完整问答");
        }
        for (idx, item) in arr.iter().enumerate() {
            let expected_role = if idx % 2 == 0 { "user" } else { "assistant" };
            let role = item.get("role").and_then(|v| v.as_str()).unwrap_or("");
            let content = item.get("content").and_then(|v| v.as_str()).unwrap_or("");
            if role != expected_role || content.trim().is_empty() || content.chars().count() > 8000 {
                bail!("对话历史的角色或正文无效");
            }
            out.push(ChatMessage {
                role: role.to_string(),
                content: content.to_string(),
            });
        }
        if serde_json::to_vec(&out)?.len() > 60_000 {
            bail!("对话历史过长，请减少上下文");
        }
    }
    out.push(ChatMessage {
        role: "user".to_string(),
        content: text.to_string(),
    });
    Ok(out)
}

fn iso_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let hh = sod / 3600;
    let mm = (sod % 3600) / 60;
    let ss = sod % 60;
    // Howard Hinnant civil-from-days 算法（零外部依赖生成 UTC ISO-8601）
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    format!("{year:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}
