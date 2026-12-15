/** 使用用户自行配置的 OpenAI 兼容接口生成文本，不依赖 Codex 登录或本机会话。 */
import eventStream from './event-stream.cjs';

export const DEFAULT_AI_SETTINGS = {
  baseUrl: 'https://api.openai.com/v1',
  model: '',
  apiKey: '',
};

export const DEFAULT_PROVIDER_ID = 'default';

/** 按常见域名推导友好的默认供应商名称。 */
export function inferProviderName(baseUrl = '') {
  try {
    const parsed = new URL(baseUrl);
    const host = parsed.hostname.toLowerCase();
    const map = {
      'api.openai.com': 'OpenAI',
      'api.deepseek.com': 'DeepSeek',
      'openrouter.ai': 'OpenRouter',
      'api.siliconflow.cn': '硅基流动',
      'api.anthropic.com': 'Anthropic',
      'generativelanguage.googleapis.com': 'Gemini',
      'dashscope.aliyuncs.com': '通义千问',
      'ark.cn-beijing.volces.com': '火山方舟',
    };
    if (map[host]) return map[host];
    if ((host === '127.0.0.1' || host === 'localhost') && parsed.port === '11434') return 'Ollama 本地';
    return host || '自定义供应商';
  } catch {
    return '自定义供应商';
  }
}

function isSafeProviderId(id) {
  return typeof id === 'string' && id.length > 0 && id.length <= 48 && /^[A-Za-z0-9_-]+$/.test(id);
}

function nextProviderId(providers) {
  const used = new Set(providers.map(p => p.id));
  for (let i = 1; i <= 9999; i += 1) {
    const candidate = `provider-${i}`;
    if (!used.has(candidate)) return candidate;
  }
  return `provider-${providers.length + 1}`;
}

/** 规范化接口设置；保留已存密钥，并允许用户显式清除。 */
export function normalizeAiSettings(input = {}, current = {}) {
  const baseUrl = String(input.baseUrl ?? current.baseUrl ?? DEFAULT_AI_SETTINGS.baseUrl).trim().replace(/\/+$/, '');
  const model = String(input.model ?? current.model ?? '').trim();
  let apiKey = typeof current.apiKey === 'string' ? current.apiKey : '';
  if (input.clearApiKey === true) {
    apiKey = '';
  } else if (typeof input.apiKey === 'string' && input.apiKey.trim() !== '') {
    apiKey = input.apiKey.trim();
  }
  const parsed = new URL(baseUrl);
  if (!['http:', 'https:'].includes(parsed.protocol)) throw new Error('接口地址必须使用 http 或 https');
  if (model.length > 200) throw new Error('模型名称不能超过 200 个字符');
  if (apiKey.length > 8192) throw new Error('API 密钥过长');
  return { baseUrl: parsed.href.replace(/\/+$/, ''), model, apiKey };
}

/** 从磁盘 JSON 规范化多供应商仓库，自动兼容旧版单供应商结构并镜像顶层字段。 */
export function normalizeAiStore(raw) {
  const providers = [];
  const seen = new Set();
  if (Array.isArray(raw?.providers)) {
    for (const item of raw.providers) {
      try {
        const norm = normalizeAiSettings(item, DEFAULT_AI_SETTINGS);
        const id = isSafeProviderId(item?.id?.trim()) && !seen.has(item.id.trim())
          ? item.id.trim()
          : nextProviderId(providers);
        seen.add(id);
        const name = typeof item?.name === 'string' && item.name.trim()
          ? item.name.trim().slice(0, 60)
          : inferProviderName(norm.baseUrl);
        providers.push({ id, name, ...norm });
      } catch {}
    }
  }
  if (!providers.length) {
    let single;
    try { single = normalizeAiSettings(raw || {}, DEFAULT_AI_SETTINGS); }
    catch { single = { ...DEFAULT_AI_SETTINGS }; }
    providers.push({ id: DEFAULT_PROVIDER_ID, name: inferProviderName(single.baseUrl), ...single });
  }
  const activeId = typeof raw?.activeProviderId === 'string' && providers.some(p => p.id === raw.activeProviderId)
    ? raw.activeProviderId
    : providers[0].id;
  const active = providers.find(p => p.id === activeId) || providers[0];
  return {
    baseUrl: active.baseUrl,
    model: active.model,
    apiKey: active.apiKey,
    activeProviderId: active.id,
    providers,
  };
}

/** 新增或更新供应商配置；兼容未传 providerId 的旧版单供应商写入。 */
export function upsertAiProvider(store, input = {}, { requireModel = true } = {}) {
  const next = normalizeAiStore(store);
  const providers = next.providers.map(p => ({ ...p }));
  const requestedId = typeof input.providerId === 'string' ? input.providerId.trim() : '';
  const forceCreate = input.create === true;
  const activate = input.activate;
  const idx = forceCreate
    ? -1
    : requestedId
      ? providers.findIndex(p => p.id === requestedId)
      : Math.max(0, providers.findIndex(p => p.id === next.activeProviderId));
  const baseline = idx >= 0 ? providers[idx] : DEFAULT_AI_SETTINGS;
  const norm = normalizeAiSettings(input, baseline);
  if (requireModel && !norm.model) throw new Error('请填写模型名称');
  const suppliedName = typeof input.name === 'string' && input.name.trim() ? input.name.trim() : '';
  if (suppliedName.length > 60) throw new Error('供应商名称不能超过 60 个字符');

  let activeProviderId = next.activeProviderId;
  if (idx >= 0) {
    const prevInferred = inferProviderName(providers[idx].baseUrl);
    const nextName = suppliedName
      || (!providers[idx].name || providers[idx].name === prevInferred ? inferProviderName(norm.baseUrl) : providers[idx].name);
    providers[idx] = { ...providers[idx], name: nextName, ...norm };
    if (activate === true) activeProviderId = providers[idx].id;
  } else {
    if (providers.length >= 32) throw new Error('最多支持保存 32 个供应商配置');
    const newId = isSafeProviderId(requestedId) && !providers.some(p => p.id === requestedId)
      ? requestedId
      : nextProviderId(providers);
    providers.push({ id: newId, name: suppliedName || inferProviderName(norm.baseUrl), ...norm });
    if (activate !== false) activeProviderId = newId;
  }
  return normalizeAiStore({ activeProviderId, providers });
}

export function selectAiProvider(store, providerId) {
  const next = normalizeAiStore(store);
  const id = String(providerId || '').trim();
  if (!next.providers.some(p => p.id === id)) throw new Error('找不到指定的供应商配置');
  return normalizeAiStore({ activeProviderId: id, providers: next.providers });
}

export function deleteAiProvider(store, providerId) {
  const next = normalizeAiStore(store);
  const id = String(providerId || '').trim();
  if (next.providers.length <= 1) throw new Error('至少需要保留一个供应商配置');
  const providers = next.providers.filter(p => p.id !== id);
  if (providers.length === next.providers.length) throw new Error('找不到指定的供应商配置');
  const activeProviderId = next.activeProviderId === id ? providers[0].id : next.activeProviderId;
  return normalizeAiStore({ activeProviderId, providers });
}

export function providerPreviewSettings(store, input = {}) {
  const next = normalizeAiStore(store);
  const pid = typeof input.providerId === 'string' ? input.providerId.trim() : '';
  const baseline = input.create === true
    ? DEFAULT_AI_SETTINGS
    : pid
      ? (next.providers.find(p => p.id === pid) || DEFAULT_AI_SETTINGS)
      : next;
  return modelDiscoverySettings(input, baseline);
}

/** 生成可返回给设置页的公开信息，永不包含密钥正文；传入旧版单供应商对象时保持精简结构兼容既有单测。 */
export function publicAiSettings(settingsOrStore) {
  if (!Array.isArray(settingsOrStore?.providers)) {
    return {
      baseUrl: settingsOrStore.baseUrl,
      model: settingsOrStore.model,
      hasApiKey: Boolean(settingsOrStore.apiKey),
      configured: Boolean(settingsOrStore.baseUrl && settingsOrStore.model),
    };
  }
  const store = normalizeAiStore(settingsOrStore);
  const active = store.providers.find(p => p.id === store.activeProviderId) || store.providers[0];
  return {
    baseUrl: active.baseUrl,
    model: active.model,
    hasApiKey: Boolean(active.apiKey),
    configured: Boolean(active.baseUrl && active.model),
    activeProviderId: active.id,
    activeProviderName: active.name,
    providers: store.providers.map(p => ({
      id: p.id,
      name: p.name,
      baseUrl: p.baseUrl,
      model: p.model,
      hasApiKey: Boolean(p.apiKey),
      configured: Boolean(p.baseUrl && p.model),
      isActive: p.id === active.id,
    })),
  };
}

/** 预览未保存接口的模型时，不把原服务商的密钥发送到另一个 origin。 */
export function modelDiscoverySettings(input = {}, current = {}) {
  const settings = normalizeAiSettings(input, current);
  const suppliedKey = typeof input.apiKey === 'string' && input.apiKey.trim();
  if (!suppliedKey && new URL(settings.baseUrl).origin !== new URL(current.baseUrl || DEFAULT_AI_SETTINGS.baseUrl).origin) settings.apiKey = '';
  return settings;
}

/** 使用兼容接口的模型目录；不要求先填写模型，也不自动更改用户选择。 */
export async function fetchApiModels(settings, { fetchImpl = fetch, timeoutMs = 15000, signal } = {}) {
  const url = new URL(settings.baseUrl);
  const basePath = url.pathname.replace(/\/+$/, '').replace(/\/chat\/completions$/, '');
  url.pathname = basePath.endsWith('/models') ? basePath : basePath + '/models';
  const headers = { accept: 'application/json' };
  if (settings.apiKey) headers.authorization = `Bearer ${settings.apiKey}`;
  try {
    const response = await fetchImpl(url.href, {
      method: 'GET', headers, redirect: 'error',
      signal: signal ? AbortSignal.any([signal, AbortSignal.timeout(timeoutMs)]) : AbortSignal.timeout(timeoutMs),
    });
    let data;
    try { data = await response.json(); }
    catch { throw new Error(`模型接口未返回 JSON（HTTP ${response.status}），可手动输入模型 ID`); }
    if (!response.ok) throw new Error(`获取模型失败（HTTP ${response.status}）：${data?.error?.message || data?.message || '请检查接口地址与密钥'}`);
    const entries = Array.isArray(data?.data) ? data.data : Array.isArray(data?.models) ? data.models : null;
    if (!entries) throw new Error('接口未返回兼容的模型列表，可手动输入模型 ID');
    const models = new Map();
    for (const entry of entries) {
      const value = typeof entry === 'string' ? entry : entry?.id ?? entry?.name;
      if (typeof value !== 'string' || !value.trim() || value.trim().length > 200) continue;
      const id = value.trim();
      const name = typeof entry?.name === 'string' ? entry.name.trim().slice(0, 200) : id;
      if (!models.has(id)) models.set(id, { id, name: name || id });
    }
    if (!models.size) throw new Error('接口没有返回可用模型，可手动输入模型 ID');
    return [...models.values()].sort((left, right) => left.id.localeCompare(right.id, 'en'));
  } catch (error) {
    let message = error.name === 'TimeoutError' ? '获取模型列表超时，请重试或手动输入模型 ID'
      : error.name === 'AbortError' ? '已取消获取模型列表' : String(error.message || error);
    if (settings.apiKey) message = message.split(settings.apiKey).join('[已隐藏密钥]');
    throw new Error(message.replace(/\s+/g, ' ').slice(0, 300));
  }
}

/** 兼容完整的 chat/completions 地址和常见的 /v1 基地址。 */
function completionUrl(baseUrl) {
  const url = new URL(baseUrl);
  if (!url.pathname.replace(/\/+$/, '').endsWith('/chat/completions')) {
    url.pathname = url.pathname.replace(/\/+$/, '') + '/chat/completions';
  }
  return url.href;
}

/** 从字符串或 DSH 文本块数组中提取纯文本。 */
function contentText(content) {
  if (typeof content === 'string') return content;
  if (!Array.isArray(content)) return '';
  return content
    .filter(block => block && typeof block === 'object' && block.type === 'text' && typeof block.text === 'string')
    .map(block => block.text)
    .join('\n');
}

/** 把宿主消息转换为 OpenAI 兼容的消息数组。 */
export function apiMessages(system, messages = []) {
  const output = [];
  if (typeof system === 'string' && system.trim()) output.push({ role: 'system', content: system.trim() });
  for (const message of messages) {
    if (!message || !['user', 'assistant'].includes(message.role)) continue;
    const text = contentText(message.content);
    if (text) output.push({ role: message.role, content: text });
  }
  return output;
}

/** 仅接受最近六轮完整问答，系统提示词始终由宿主提供。 */
export function assistantMessages(history = [], text) {
  if (!Array.isArray(history) || history.length > 12 || history.length % 2) throw new Error('对话历史必须是最近六轮完整问答');
  const messages = history.map((message, index) => {
    const role = index % 2 ? 'assistant' : 'user';
    if (!message || message.role !== role || typeof message.content !== 'string' || !message.content.trim() || message.content.length > 8000) throw new Error('对话历史的角色或正文无效');
    return { role, content: message.content };
  });
  if (Buffer.byteLength(JSON.stringify(messages)) > 60000) throw new Error('对话历史过长，请减少上下文');
  return [...messages, { role: 'user', content: text }];
}

/** 读取兼容接口的文本正文，并给出可操作的错误信息。 */
function responseText(data) {
  const content = data?.choices?.[0]?.message?.content ?? data?.choices?.[0]?.text;
  const text = contentText(content).trim();
  if (!text) throw new Error('接口没有返回正文，请检查模型名称和接口兼容性');
  return text;
}

/** 共用请求参数；仅在接口明确拒绝 stream 时回退一次普通请求。 */
async function requestCompletion(settings, options, fetchImpl, timeoutMs, stream) {
  if (!settings.model) throw new Error('请先填写模型名称');
  const controllerSignal = options.signal
    ? AbortSignal.any([options.signal, AbortSignal.timeout(timeoutMs)])
    : AbortSignal.timeout(timeoutMs);
  const headers = { 'content-type': 'application/json', accept: stream ? 'text/event-stream' : 'application/json' };
  if (settings.apiKey) headers.authorization = `Bearer ${settings.apiKey}`;
  const response = await fetchImpl(completionUrl(settings.baseUrl), {
    method: 'POST',
    headers,
    body: JSON.stringify({
      model: settings.model,
      messages: apiMessages(options.system, options.messages),
      stream,
    }),
    signal: controllerSignal,
  });
  if (!response.ok) {
    const data = await response.json().catch(() => null);
    const reason = data?.error?.message || data?.message || `HTTP ${response.status}`;
    if (stream && [400, 422].includes(response.status) && /stream/i.test(reason)
      && /not support|unsupported|not allowed|must be false|不支持/i.test(reason)) {
      return requestCompletion(settings, options, fetchImpl, timeoutMs, false);
    }
    // 先隐藏完整密钥再截断，避免长密钥的前缀被当作普通错误内容回显。
    const safeReason = settings.apiKey ? String(reason).split(settings.apiKey).join('[已隐藏密钥]') : String(reason);
    throw new Error(safeReason.replace(/\s+/g, ' ').slice(0, 240));
  }
  return { response, signal: controllerSignal };
}

/** 非流式连接测试和只返回 JSON 的兼容服务共用正文解析。 */
async function jsonText(response) {
  let data;
  try { data = await response.json(); }
  catch (error) {
    if (['AbortError', 'TimeoutError'].includes(error.name)) throw error;
    throw new Error(`接口返回了非 JSON 内容（HTTP ${response.status}）`);
  }
  return responseText(data);
}

/** 连接测试保持最小的普通请求，不依赖服务商是否支持 SSE。 */
async function requestText(settings, options, fetchImpl, timeoutMs) {
  const { response } = await requestCompletion(settings, options, fetchImpl, timeoutMs, false);
  return jsonText(response);
}

/** 立即交付模型增量；完成标记缺失时不把被截断的回答记作成功。 */
async function* requestChunks(settings, options, fetchImpl, timeoutMs) {
  const { response, signal } = await requestCompletion(settings, options, fetchImpl, timeoutMs, true);
  if (!response.headers.get('content-type')?.toLowerCase().includes('text/event-stream')) {
    yield { type: 'text', text: await jsonText(response) };
    return;
  }
  let completed = false;
  let hasText = false;
  for await (const event of eventStream.readEvents(response.body, { signal })) {
    if (event.data.trim() === '[DONE]') { completed = true;break; }
    let data;
    try { data = JSON.parse(event.data); }
    catch { throw new Error('接口返回了无效的流式数据'); }
    if (!data || typeof data !== 'object') throw new Error('接口返回了无效的流式数据');
    if (data.error || event.event === 'error') throw new Error(data.error?.message || data.message || '流式接口返回错误');
    const choice = data.choices?.[0];
    const text = contentText(choice?.delta?.content ?? choice?.text);
    if (text) { hasText ||= Boolean(text.trim());yield { type: 'text', text }; }
    if (choice?.finish_reason != null) { completed = true;break; }
  }
  if (!completed) throw new Error('流式响应意外结束，请重新生成');
  if (!hasText) throw new Error('接口没有返回正文，请检查模型名称和接口兼容性');
}

/** 建立宿主期望的 AsyncIterable 模型服务，并记录最近一次真实调用状态。 */
export function createApiLlm({ loadSettings, fetchImpl = fetch, timeoutMs = 60000 } = {}) {
  const status = { backend: 'openai-compatible', busy: false, lastSuccessAt: null, lastError: null };
  if (typeof loadSettings !== 'function') throw new Error('缺少接口设置读取器');
  return {
    status,
    listProviders: () => [{ id: 'openai-compatible', name: 'OpenAI 兼容接口' }],
    listModels: async () => fetchApiModels(loadSettings(), { fetchImpl, timeoutMs: Math.min(timeoutMs, 15000) }),
    resolveModelInfo: async () => ({ reasoningEfforts: false }),
    /** 测试尚未保存的表单配置；测试失败不会覆盖正式生成状态。 */
    async test(settings) {
      const started = Date.now();
      const reply = await requestText(
        settings,
        { system: '只回复 OK。', messages: [{ role: 'user', content: '连接测试' }] },
        fetchImpl,
        Math.min(timeoutMs, 20000),
      );
      return { reply, latencyMs: Date.now() - started };
    },
    /** 逐段生成文本，继续兼容原项目的气泡、动画和记忆流程。 */
    async *stream(options) {
      if (status.busy) throw new Error('大肥鱼正在想上一句话，请稍后再试');
      status.busy = true;
      let settings;
      try {
        settings = loadSettings();
        for await (const chunk of requestChunks(settings, options, fetchImpl, timeoutMs)) yield chunk;
        status.lastSuccessAt = new Date().toISOString();
        status.lastError = null;
      } catch (error) {
        let message = error?.name === 'TimeoutError'
          ? '接口请求超时，请检查网络或接口地址'
          : error?.name === 'AbortError' ? '已取消生成' : String(error?.message || error).trim();
        if (settings?.apiKey) message = message.split(settings.apiKey).join('[已隐藏密钥]');
        status.lastError = error?.name === 'AbortError' ? null : message.slice(0, 240);
        throw new Error(message.slice(0, 240));
      } finally {
        status.busy = false;
      }
    },
  };
}
