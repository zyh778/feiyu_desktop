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
    local_http: Client,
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
        let local_http = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .build()
            .expect("build loopback reqwest client");
        Self {
            http,
            local_http,
            status: Arc::new(Mutex::new(LlmStatus::default())),
        }
    }

    fn client_for(&self, url: &Url) -> &Client {
        if is_loopback_url(url) {
            &self.local_http
        } else {
            &self.http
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

        let client = self.client_for(&url);
        let mut req = client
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
        let client = self.client_for(&url);
        let mut req = client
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
        let mut utf8_pending: Vec<u8> = Vec::new();
        let mut raw_buf = String::new();
        let mut collected = String::new();
        let mut completed = false;
        let mut current_event = String::new();
        let mut data_lines: Vec<String> = Vec::new();
        let mut event_size: usize = 0;

        loop {
            let next_chunk = tokio::select! {
                _ = cancel.cancelled() => bail!("已取消生成"),
                chunk = stream.next() => chunk,
            };
            match next_chunk {
                Some(Ok(bytes)) => {
                    decode_utf8_chunk(&mut utf8_pending, &bytes, false, &mut raw_buf);
                    if drain_sse_lines(
                        &mut raw_buf,
                        false,
                        &mut current_event,
                        &mut data_lines,
                        &mut event_size,
                        &mut collected,
                        on_delta,
                    )? {
                        completed = true;
                        break;
                    }
                }
                Some(Err(err)) => bail!("流式传输中断：{err}"),
                None => {
                    decode_utf8_chunk(&mut utf8_pending, &[], true, &mut raw_buf);
                    if drain_sse_lines(
                        &mut raw_buf,
                        true,
                        &mut current_event,
                        &mut data_lines,
                        &mut event_size,
                        &mut collected,
                        on_delta,
                    )? {
                        completed = true;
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
        let client = self.client_for(&url);
        let mut req = client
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

const MAX_SSE_EVENT_BYTES: usize = 1_048_576;

/// 增量解码 UTF-8 字节流，避免多字节中文字符被 TCP 分包切开时变成 U+FFFD 乱码。
fn decode_utf8_chunk(pending: &mut Vec<u8>, chunk: &[u8], flush: bool, out: &mut String) {
    if !chunk.is_empty() {
        pending.extend_from_slice(chunk);
    }
    loop {
        match std::str::from_utf8(pending) {
            Ok(valid) => {
                out.push_str(valid);
                pending.clear();
                break;
            }
            Err(err) => {
                let valid_up_to = err.valid_up_to();
                if valid_up_to > 0 {
                    // SAFETY: err.valid_up_to() guarantees valid UTF-8 prefix.
                    let prefix = unsafe { std::str::from_utf8_unchecked(&pending[..valid_up_to]) };
                    out.push_str(prefix);
                }
                if let Some(invalid_len) = err.error_len() {
                    out.push('\u{FFFD}');
                    pending.drain(..valid_up_to + invalid_len);
                } else if flush {
                    out.push('\u{FFFD}');
                    pending.clear();
                    break;
                } else {
                    pending.drain(..valid_up_to);
                    break;
                }
            }
        }
    }
}

/// 逐行解析 SSE（兼容 CRLF、单独 CR、LF、心跳注释、尾帧及 1 MiB 保护上限）。
fn drain_sse_lines<F>(
    raw_buf: &mut String,
    eof: bool,
    current_event: &mut String,
    data_lines: &mut Vec<String>,
    event_size: &mut usize,
    collected: &mut String,
    on_delta: &mut F,
) -> Result<bool>
where
    F: FnMut(&str) -> bool,
{
    while let Some(pos) = raw_buf.find(['\r', '\n']) {
        let ch = raw_buf.as_bytes()[pos];
        if !eof && ch == b'\r' && pos == raw_buf.len() - 1 {
            break;
        }
        let width = if ch == b'\r' && raw_buf.as_bytes().get(pos + 1) == Some(&b'\n') {
            2
        } else {
            1
        };
        let line = raw_buf[..pos].to_string();
        raw_buf.drain(..pos + width);
        if process_sse_line(&line, current_event, data_lines, event_size, collected, on_delta)? {
            return Ok(true);
        }
        if raw_buf.len() + *event_size > MAX_SSE_EVENT_BYTES {
            bail!("流式响应的单个事件过大");
        }
    }
    if eof {
        if !raw_buf.is_empty() {
            let tail = std::mem::take(raw_buf);
            if process_sse_line(&tail, current_event, data_lines, event_size, collected, on_delta)? {
                return Ok(true);
            }
        }
        if process_sse_line("", current_event, data_lines, event_size, collected, on_delta)? {
            return Ok(true);
        }
    } else if raw_buf.len() + *event_size > MAX_SSE_EVENT_BYTES {
        bail!("流式响应的单个事件过大");
    }
    Ok(false)
}

fn process_sse_line<F>(
    line: &str,
    current_event: &mut String,
    data_lines: &mut Vec<String>,
    event_size: &mut usize,
    collected: &mut String,
    on_delta: &mut F,
) -> Result<bool>
where
    F: FnMut(&str) -> bool,
{
    if line.is_empty() {
        let ev = std::mem::take(current_event);
        *event_size = 0;
        if data_lines.is_empty() {
            return Ok(false);
        }
        let payload = data_lines.join("\n");
        data_lines.clear();
        return handle_sse_event(&ev, &payload, collected, on_delta);
    }
    if line.starts_with(':') {
        return Ok(false);
    }
    if let Some(rest) = line.strip_prefix("event:") {
        *current_event = rest.strip_prefix(' ').unwrap_or(rest).to_string();
    } else if let Some(rest) = line.strip_prefix("data:") {
        let value = rest.strip_prefix(' ').unwrap_or(rest);
        *event_size += value.len();
        if *event_size > MAX_SSE_EVENT_BYTES {
            bail!("流式响应的单个事件过大");
        }
        data_lines.push(value.to_string());
    }
    Ok(false)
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

fn is_loopback_url(url: &Url) -> bool {
    match url.host_str() {
        Some(host) => {
            let trimmed = host.trim_start_matches('[').trim_end_matches(']');
            trimmed.eq_ignore_ascii_case("localhost")
                || trimmed
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        }
        None => false,
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_split_utf8_chinese_sse_byte_by_byte() {
        let payload = "data: {\"choices\":[{\"delta\":{\"content\":\"你好，大肥鱼！\"}}]}\r\n\r\ndata: [DONE]\r\n\r\n";
        let mut pending = Vec::new();
        let mut raw_buf = String::new();
        let mut current_event = String::new();
        let mut data_lines = Vec::new();
        let mut event_size = 0usize;
        let mut collected = String::new();
        let mut completed = false;
        for b in payload.as_bytes() {
            decode_utf8_chunk(&mut pending, &[*b], false, &mut raw_buf);
            if drain_sse_lines(
                &mut raw_buf,
                false,
                &mut current_event,
                &mut data_lines,
                &mut event_size,
                &mut collected,
                &mut |_| true,
            )
            .unwrap()
            {
                completed = true;
                break;
            }
        }
        assert!(completed);
        assert_eq!(collected, "你好，大肥鱼！");
    }

    #[test]
    fn detects_loopback_urls_to_bypass_system_proxy() {
        assert!(is_loopback_url(&Url::parse("http://127.0.0.1:11434/v1").unwrap()));
        assert!(is_loopback_url(&Url::parse("http://localhost:8080/v1").unwrap()));
        assert!(is_loopback_url(&Url::parse("http://[::1]:11434/v1").unwrap()));
        assert!(!is_loopback_url(&Url::parse("https://api.deepseek.com/v1").unwrap()));
        assert!(!is_loopback_url(&Url::parse("https://api.openai.com/v1").unwrap()));
    }

    #[test]
    fn handles_lone_cr_and_eof_tail_event() {
        let payload = "data: {\"choices\":[{\"delta\":{\"content\":\"尾帧\"}}]}\r\rdata: [DONE]";
        let mut raw_buf = payload.to_string();
        let mut current_event = String::new();
        let mut data_lines = Vec::new();
        let mut event_size = 0usize;
        let mut collected = String::new();
        let completed = drain_sse_lines(
            &mut raw_buf,
            true,
            &mut current_event,
            &mut data_lines,
            &mut event_size,
            &mut collected,
            &mut |_| true,
        )
        .unwrap();
        assert!(completed);
        assert_eq!(collected, "尾帧");
    }
}
