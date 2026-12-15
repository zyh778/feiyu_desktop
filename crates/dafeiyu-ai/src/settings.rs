//! OpenAI 兼容多供应商接口配置管理：规范化、原子落盘（0600）、密钥脱敏、自动兼容旧版单供应商与跨 origin 密钥隔离。

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

pub const DEFAULT_BASE_URL: &str = "https://api.openai.com/v1";
pub const DEFAULT_PROVIDER_ID: &str = "default";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiSettings {
    pub base_url: String,
    pub model: String,
    pub api_key: String,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            base_url: DEFAULT_BASE_URL.to_string(),
            model: String::new(),
            api_key: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiProvider {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub model: String,
    pub api_key: String,
}

impl AiProvider {
    pub fn as_settings(&self) -> AiSettings {
        AiSettings {
            base_url: self.base_url.clone(),
            model: self.model.clone(),
            api_key: self.api_key.clone(),
        }
    }

    pub fn public(&self, is_active: bool) -> PublicAiProvider {
        PublicAiProvider {
            id: self.id.clone(),
            name: self.name.clone(),
            base_url: self.base_url.clone(),
            model: self.model.clone(),
            has_api_key: !self.api_key.is_empty(),
            configured: !self.base_url.is_empty() && !self.model.is_empty(),
            is_active,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PublicAiProvider {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub model: String,
    pub has_api_key: bool,
    pub configured: bool,
    pub is_active: bool,
}

/// 持久化在 ai-settings.json 中的多供应商仓库；顶层同时镜像当前启用供应商的 baseUrl/model/apiKey 以保持 100% 向后兼容。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiStore {
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub active_provider_id: String,
    pub providers: Vec<AiProvider>,
}

impl Default for AiStore {
    fn default() -> Self {
        let def = AiProvider {
            id: DEFAULT_PROVIDER_ID.to_string(),
            name: "OpenAI".to_string(),
            base_url: DEFAULT_BASE_URL.to_string(),
            model: String::new(),
            api_key: String::new(),
        };
        Self {
            base_url: def.base_url.clone(),
            model: def.model.clone(),
            api_key: def.api_key.clone(),
            active_provider_id: def.id.clone(),
            providers: vec![def],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PublicAiSettings {
    pub base_url: String,
    pub model: String,
    pub has_api_key: bool,
    pub configured: bool,
    pub active_provider_id: String,
    pub active_provider_name: String,
    pub providers: Vec<PublicAiProvider>,
}

impl AiSettings {
    pub fn public(&self) -> PublicAiSettings {
        let name = infer_provider_name(&self.base_url);
        let provider = PublicAiProvider {
            id: DEFAULT_PROVIDER_ID.to_string(),
            name: name.clone(),
            base_url: self.base_url.clone(),
            model: self.model.clone(),
            has_api_key: !self.api_key.is_empty(),
            configured: !self.base_url.is_empty() && !self.model.is_empty(),
            is_active: true,
        };
        PublicAiSettings {
            base_url: self.base_url.clone(),
            model: self.model.clone(),
            has_api_key: !self.api_key.is_empty(),
            configured: !self.base_url.is_empty() && !self.model.is_empty(),
            active_provider_id: DEFAULT_PROVIDER_ID.to_string(),
            active_provider_name: name,
            providers: vec![provider],
        }
    }
}

impl AiStore {
    pub fn from_single(settings: AiSettings) -> Self {
        let provider = AiProvider {
            id: DEFAULT_PROVIDER_ID.to_string(),
            name: infer_provider_name(&settings.base_url),
            base_url: settings.base_url.clone(),
            model: settings.model.clone(),
            api_key: settings.api_key.clone(),
        };
        Self {
            base_url: settings.base_url,
            model: settings.model,
            api_key: settings.api_key,
            active_provider_id: DEFAULT_PROVIDER_ID.to_string(),
            providers: vec![provider],
        }
    }

    pub fn active_provider(&self) -> &AiProvider {
        self.providers
            .iter()
            .find(|p| p.id == self.active_provider_id)
            .or_else(|| self.providers.first())
            .expect("AiStore always has at least one provider")
    }

    pub fn active_settings(&self) -> AiSettings {
        self.active_provider().as_settings()
    }

    pub fn provider_by_id(&self, id: &str) -> Option<&AiProvider> {
        self.providers.iter().find(|p| p.id == id)
    }

    pub fn sync_mirror(&mut self) {
        if self.providers.is_empty() {
            *self = Self::default();
            return;
        }
        if !self.providers.iter().any(|p| p.id == self.active_provider_id) {
            self.active_provider_id = self.providers[0].id.clone();
        }
        let active = self.active_provider().clone();
        self.base_url = active.base_url;
        self.model = active.model;
        self.api_key = active.api_key;
    }

    pub fn public(&self) -> PublicAiSettings {
        let active = self.active_provider();
        let providers = self
            .providers
            .iter()
            .map(|p| p.public(p.id == active.id))
            .collect();
        PublicAiSettings {
            base_url: active.base_url.clone(),
            model: active.model.clone(),
            has_api_key: !active.api_key.is_empty(),
            configured: !active.base_url.is_empty() && !active.model.is_empty(),
            active_provider_id: active.id.clone(),
            active_provider_name: active.name.clone(),
            providers,
        }
    }

    /// 新增或更新指定供应商；省略 providerId 时默认更新当前启用供应商（兼容旧接口）。
    pub fn upsert_provider(&self, input: &Value, require_model: bool) -> Result<Self> {
        let obj = input.as_object();
        let requested_id = obj
            .and_then(|m| m.get("providerId"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let force_create = obj
            .and_then(|m| m.get("create"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let activate_opt = obj.and_then(|m| m.get("activate")).and_then(|v| v.as_bool());

        let mut next = self.clone();
        let existing_idx = if force_create {
            None
        } else if let Some(id) = requested_id {
            next.providers.iter().position(|p| p.id == id)
        } else {
            next.providers
                .iter()
                .position(|p| p.id == next.active_provider_id)
                .or(Some(0))
        };

        let base_settings = existing_idx
            .and_then(|i| next.providers.get(i))
            .map(AiProvider::as_settings)
            .unwrap_or_default();
        let normalized = normalize_ai_settings(input, &base_settings)?;
        if require_model && normalized.model.is_empty() {
            bail!("请填写模型名称");
        }

        let supplied_name = obj
            .and_then(|m| m.get("name"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        if let Some(ref name) = supplied_name {
            if name.chars().count() > 60 {
                bail!("供应商名称不能超过 60 个字符");
            }
        }

        if let Some(idx) = existing_idx {
            let entry = &mut next.providers[idx];
            let prev_inferred = infer_provider_name(&entry.base_url);
            entry.base_url = normalized.base_url;
            entry.model = normalized.model;
            entry.api_key = normalized.api_key;
            if let Some(name) = supplied_name {
                entry.name = name;
            } else if entry.name.trim().is_empty() || entry.name == prev_inferred {
                entry.name = infer_provider_name(&entry.base_url);
            }
            if activate_opt == Some(true) {
                next.active_provider_id = entry.id.clone();
            }
        } else {
            if next.providers.len() >= 32 {
                bail!("最多支持保存 32 个供应商配置");
            }
            let new_id = requested_id
                .filter(|id| is_safe_provider_id(id) && !next.providers.iter().any(|p| p.id == *id))
                .map(String::from)
                .unwrap_or_else(|| next_unique_provider_id(&next.providers));
            let name = supplied_name.unwrap_or_else(|| infer_provider_name(&normalized.base_url));
            next.providers.push(AiProvider {
                id: new_id.clone(),
                name,
                base_url: normalized.base_url,
                model: normalized.model,
                api_key: normalized.api_key,
            });
            if activate_opt != Some(false) {
                next.active_provider_id = new_id;
            }
        }

        next.sync_mirror();
        Ok(next)
    }

    pub fn select_provider(&self, provider_id: &str) -> Result<Self> {
        let id = provider_id.trim();
        if !self.providers.iter().any(|p| p.id == id) {
            bail!("找不到指定的供应商配置");
        }
        let mut next = self.clone();
        next.active_provider_id = id.to_string();
        next.sync_mirror();
        Ok(next)
    }

    pub fn delete_provider(&self, provider_id: &str) -> Result<Self> {
        let id = provider_id.trim();
        if self.providers.len() <= 1 {
            bail!("至少需要保留一个供应商配置");
        }
        let Some(pos) = self.providers.iter().position(|p| p.id == id) else {
            bail!("找不到指定的供应商配置");
        };
        let mut next = self.clone();
        next.providers.remove(pos);
        if next.active_provider_id == id {
            next.active_provider_id = next.providers[0].id.clone();
        }
        next.sync_mirror();
        Ok(next)
    }

    /// 供 /models 预览或连接测试使用：按 providerId 定位对应供应商，且绝不把密钥跨 origin 发送。
    pub fn settings_for_preview(&self, input: &Value) -> Result<AiSettings> {
        let force_new = input
            .get("create")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let provider_id = input
            .get("providerId")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let baseline = if force_new {
            AiSettings::default()
        } else if let Some(id) = provider_id {
            self.provider_by_id(id)
                .map(AiProvider::as_settings)
                .unwrap_or_default()
        } else {
            self.active_settings()
        };
        model_discovery_settings(input, &baseline)
    }
}

fn is_safe_provider_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 48
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

fn next_unique_provider_id(existing: &[AiProvider]) -> String {
    let used: HashSet<&str> = existing.iter().map(|p| p.id.as_str()).collect();
    for i in 1..=9999 {
        let cand = format!("provider-{i}");
        if !used.contains(cand.as_str()) {
            return cand;
        }
    }
    format!("provider-{}", existing.len() + 1)
}

pub fn infer_provider_name(base_url: &str) -> String {
    let Ok(url) = Url::parse(base_url) else {
        return "自定义供应商".to_string();
    };
    let host = url.host_str().unwrap_or("").to_lowercase();
    match host.as_str() {
        "api.openai.com" => "OpenAI".to_string(),
        "api.deepseek.com" => "DeepSeek".to_string(),
        "openrouter.ai" => "OpenRouter".to_string(),
        "api.siliconflow.cn" => "硅基流动".to_string(),
        "api.anthropic.com" => "Anthropic".to_string(),
        "generativelanguage.googleapis.com" => "Gemini".to_string(),
        "dashscope.aliyuncs.com" => "通义千问".to_string(),
        "ark.cn-beijing.volces.com" => "火山方舟".to_string(),
        "127.0.0.1" | "localhost" if url.port() == Some(11434) => "Ollama 本地".to_string(),
        "" => "自定义供应商".to_string(),
        other => other.to_string(),
    }
}

pub fn normalize_ai_settings(input: &Value, current: &AiSettings) -> Result<AiSettings> {
    let obj = input.as_object();
    let raw_base = obj
        .and_then(|m| m.get("baseUrl"))
        .and_then(|v| v.as_str())
        .map(String::from)
        .unwrap_or_else(|| {
            if current.base_url.is_empty() {
                DEFAULT_BASE_URL.to_string()
            } else {
                current.base_url.clone()
            }
        });
    let base_trimmed = raw_base.trim().trim_end_matches('/');
    let parsed = Url::parse(base_trimmed).map_err(|_| anyhow!("接口地址格式无效"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        bail!("接口地址必须使用 http 或 https");
    }

    let model = obj
        .and_then(|m| m.get("model"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| current.model.clone());
    if model.chars().count() > 200 {
        bail!("模型名称不能超过 200 个字符");
    }

    let clear_key = obj
        .and_then(|m| m.get("clearApiKey"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let mut api_key = current.api_key.clone();
    if clear_key {
        api_key.clear();
    } else if let Some(supplied) = obj.and_then(|m| m.get("apiKey")).and_then(|v| v.as_str()) {
        if !supplied.trim().is_empty() {
            api_key = supplied.trim().to_string();
        }
    }
    if api_key.len() > 8192 {
        bail!("API 密钥过长");
    }

    Ok(AiSettings {
        base_url: parsed.as_str().trim_end_matches('/').to_string(),
        model,
        api_key,
    })
}

/// 预览未保存接口的模型时，不把原服务商密钥发送到另一个 origin。
pub fn model_discovery_settings(input: &Value, current: &AiSettings) -> Result<AiSettings> {
    let mut settings = normalize_ai_settings(input, current)?;
    let supplied_key = input
        .get("apiKey")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.trim().is_empty());
    if !supplied_key {
        let next_origin = Url::parse(&settings.base_url)
            .ok()
            .map(|u| u.origin().ascii_serialization());
        let prev_origin = Url::parse(if current.base_url.is_empty() {
            DEFAULT_BASE_URL
        } else {
            &current.base_url
        })
        .ok()
        .map(|u| u.origin().ascii_serialization());
        if next_origin != prev_origin {
            settings.api_key.clear();
        }
    }
    Ok(settings)
}

pub fn read_ai_store(path: &Path) -> AiStore {
    let Ok(raw) = fs::read_to_string(path) else {
        return AiStore::default();
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return AiStore::default();
    };

    if let Some(arr) = val.get("providers").and_then(|v| v.as_array()) {
        let mut providers = Vec::new();
        let mut seen = HashSet::new();
        for item in arr {
            let Ok(norm) = normalize_ai_settings(item, &AiSettings::default()) else {
                continue;
            };
            let id = item
                .get("id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| is_safe_provider_id(s) && !seen.contains(*s))
                .map(String::from)
                .unwrap_or_else(|| next_unique_provider_id(&providers));
            seen.insert(id.clone());
            let name = item
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.chars().take(60).collect())
                .unwrap_or_else(|| infer_provider_name(&norm.base_url));
            providers.push(AiProvider {
                id,
                name,
                base_url: norm.base_url,
                model: norm.model,
                api_key: norm.api_key,
            });
        }
        if !providers.is_empty() {
            let active_id = val
                .get("activeProviderId")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|id| providers.iter().any(|p| p.id == *id))
                .map(String::from)
                .unwrap_or_else(|| providers[0].id.clone());
            let mut store = AiStore {
                base_url: String::new(),
                model: String::new(),
                api_key: String::new(),
                active_provider_id: active_id,
                providers,
            };
            store.sync_mirror();
            return store;
        }
    }

    // 自动迁移旧版单供应商格式 { baseUrl, model, apiKey }
    let single = normalize_ai_settings(&val, &AiSettings::default()).unwrap_or_default();
    AiStore::from_single(single)
}

pub fn read_ai_settings(path: &Path) -> AiSettings {
    read_ai_store(path).active_settings()
}

pub fn write_ai_store(path: &Path, store: &AiStore) -> Result<()> {
    let mut synced = store.clone();
    synced.sync_mirror();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    let text = serde_json::to_string_pretty(&synced)? + "\n";
    fs::write(&tmp, text)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

pub fn write_ai_settings(path: &Path, settings: &AiSettings) -> Result<()> {
    let mut store = read_ai_store(path);
    if let Some(active) = store
        .providers
        .iter_mut()
        .find(|p| p.id == store.active_provider_id)
    {
        active.base_url = settings.base_url.clone();
        active.model = settings.model.clone();
        active.api_key = settings.api_key.clone();
    } else {
        store = AiStore::from_single(settings.clone());
    }
    write_ai_store(path, &store)
}

pub fn mask_secret(text: &str, secret: &str) -> String {
    let replaced = if !secret.is_empty() {
        text.replace(secret, "[已隐藏密钥]")
    } else {
        text.to_string()
    };
    replaced
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(240)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn migrates_legacy_single_provider_and_manages_multiple_providers() {
        let dir = std::env::temp_dir().join(format!("dafeiyu-ai-multi-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("ai-settings.json");

        // 写入旧版单供应商 JSON
        fs::write(
            &file,
            r#"{"baseUrl":"https://api.deepseek.com/v1","model":"deepseek-chat","apiKey":"sk-ds"}"#,
        )
        .unwrap();

        let store = read_ai_store(&file);
        assert_eq!(store.providers.len(), 1);
        assert_eq!(store.active_provider().name, "DeepSeek");
        assert_eq!(store.active_settings().api_key, "sk-ds");

        // 新增第二个供应商且不覆盖第一个密钥
        let store2 = store
            .upsert_provider(
                &json!({
                    "create": true,
                    "name": "中转站",
                    "baseUrl": "https://relay.example.com/v1",
                    "model": "gpt-4o-mini",
                    "apiKey": "sk-relay",
                    "activate": true
                }),
                true,
            )
            .unwrap();
        assert_eq!(store2.providers.len(), 2);
        assert_eq!(store2.active_provider().name, "中转站");
        assert_eq!(store2.base_url, "https://relay.example.com/v1");
        assert_eq!(store2.api_key, "sk-relay");

        // 预览新建供应商时绝不泄露已有供应商密钥
        let preview = store2
            .settings_for_preview(&json!({
                "create": true,
                "baseUrl": "https://other.example.com/v1",
                "apiKey": ""
            }))
            .unwrap();
        assert!(preview.api_key.is_empty());

        // 切换回第一个供应商
        let store3 = store2.select_provider(DEFAULT_PROVIDER_ID).unwrap();
        assert_eq!(store3.active_provider().name, "DeepSeek");
        assert_eq!(store3.api_key, "sk-ds");
        write_ai_store(&file, &store3).unwrap();

        let reloaded = read_ai_store(&file);
        assert_eq!(reloaded.providers.len(), 2);
        assert_eq!(reloaded.active_provider_id, DEFAULT_PROVIDER_ID);

        // 删除非活跃供应商
        let relay_id = reloaded.providers[1].id.clone();
        let store4 = reloaded.delete_provider(&relay_id).unwrap();
        assert_eq!(store4.providers.len(), 1);
        assert!(store4.delete_provider(DEFAULT_PROVIDER_ID).is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
