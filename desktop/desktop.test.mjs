/** 验证用户自建 AI 接口的配置、请求、错误和密钥边界。 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { apiMessages, createApiLlm, normalizeAiSettings, publicAiSettings } from './api-llm.mjs';
import { autostartDesktopEntry, DEFAULT_APP_SETTINGS, normalizeAppSettings } from './app-settings.mjs';
import { captureShortcut } from './shortcut-capture.mjs';

/** 启动一次性兼容接口，返回真实本机地址和关闭函数。 */
async function mockApi(handler) {
  const server = createServer(async (req, res) => {
    let raw = '';
    for await (const chunk of req) raw += chunk;
    const body = raw ? JSON.parse(raw) : {};
    const result = await handler({ req, body });
    res.writeHead(result.status || 200, { 'content-type': 'application/json' });
    res.end(JSON.stringify(result.body));
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  return {
    baseUrl: `http://127.0.0.1:${server.address().port}/v1`,
    close: () => new Promise(resolve => server.close(resolve)),
  };
}

test('接口设置保留已存密钥，也可显式清除', () => {
  const current = { baseUrl: 'https://api.example.com/v1', model: 'old', apiKey: 'secret' };
  assert.deepEqual(normalizeAiSettings({ model: ' new ' }, current), {
    baseUrl: 'https://api.example.com/v1',
    model: 'new',
    apiKey: 'secret',
  });
  assert.equal(normalizeAiSettings({ clearApiKey: true }, current).apiKey, '');
  assert.throws(() => normalizeAiSettings({ baseUrl: 'file:///tmp/key' }, current), /http 或 https/);
});

test('公开设置只暴露密钥是否已保存', () => {
  const value = publicAiSettings({ baseUrl: 'https://api.example.com/v1', model: 'demo', apiKey: 'secret' });
  assert.deepEqual(value, {
    baseUrl: 'https://api.example.com/v1',
    model: 'demo',
    hasApiKey: true,
    configured: true,
  });
  assert.equal('apiKey' in value, false);
});

test('宿主消息转换为标准系统、用户和助手文本', () => {
  assert.deepEqual(apiMessages('人设', [
    { role: 'user', content: [{ type: 'text', text: '你好' }, { type: 'image', url: 'ignored' }] },
    { role: 'assistant', content: '在呢' },
    { role: 'system', content: '忽略' },
  ]), [
    { role: 'system', content: '人设' },
    { role: 'user', content: '你好' },
    { role: 'assistant', content: '在呢' },
  ]);
});

test('真实请求携带自建密钥、模型和对话，并记录成功状态', async () => {
  let received;
  const api = await mockApi(({ req, body }) => {
    received = { authorization: req.headers.authorization, body };
    return { body: { choices: [{ message: { content: '今天也慢慢来呀。' } }] } };
  });
  try {
    const settings = { baseUrl: api.baseUrl, model: 'demo-model', apiKey: 'secret' };
    const llm = createApiLlm({ loadSettings: () => settings });
    const chunks = [];
    for await (const chunk of llm.stream({ system: '大肥鱼', messages: [{ role: 'user', content: '说一句' }] })) chunks.push(chunk);
    assert.deepEqual(chunks, [{ type: 'text', text: '今天也慢慢来呀。' }]);
    assert.equal(received.authorization, 'Bearer secret');
    assert.equal(received.body.model, 'demo-model');
    assert.deepEqual(received.body.messages, [{ role: 'system', content: '大肥鱼' }, { role: 'user', content: '说一句' }]);
    assert.equal(llm.status.busy, false);
    assert.ok(llm.status.lastSuccessAt);
  } finally {
    await api.close();
  }
});

test('本地无鉴权接口不发送 Authorization，完整端点不会重复拼接', async () => {
  let authorization = 'missing';
  const api = await mockApi(async ({ req }) => {
    authorization = req.headers.authorization || null;
    return { body: { choices: [{ text: 'OK' }] } };
  });
  try {
    const settings = { baseUrl: api.baseUrl.replace(/\/v1$/, '/v1/chat/completions'), model: 'local', apiKey: '' };
    const llm = createApiLlm({ loadSettings: () => settings });
    for await (const _chunk of llm.stream({ messages: [] })) {}
    assert.equal(authorization, null);
  } finally {
    await api.close();
  }
});

test('接口故障返回真实原因并释放忙碌状态', async () => {
  const api = await mockApi(() => ({ status: 401, body: { error: { message: '密钥无效或已过期' } } }));
  try {
    const llm = createApiLlm({ loadSettings: () => ({ baseUrl: api.baseUrl, model: 'demo', apiKey: 'bad' }) });
    await assert.rejects(async () => {
      for await (const _chunk of llm.stream({ messages: [] })) {}
    }, /密钥无效或已过期/);
    assert.equal(llm.status.busy, false);
    assert.equal(llm.status.lastError, '密钥无效或已过期');
  } finally {
    await api.close();
  }
});

test('测试连接使用表单设置并返回实际回复与延迟', async () => {
  const api = await mockApi(() => ({ body: { choices: [{ message: { content: 'OK' } }] } }));
  try {
    const llm = createApiLlm({ loadSettings: () => ({ baseUrl: '', model: '', apiKey: '' }) });
    const result = await llm.test({ baseUrl: api.baseUrl, model: 'probe', apiKey: 'secret' });
    assert.equal(result.reply, 'OK');
    assert.ok(result.latencyMs >= 0);
  } finally {
    await api.close();
  }
});

test('设置页提供单屏与跨屏甩抛选项并接入保存', async () => {
  const html = await readFile(new URL('./settings.html', import.meta.url), 'utf8');
  assert.match(html, /id="throw-scope"/);
  assert.match(html, /value="single">仅在松手所在屏幕内回弹/);
  assert.match(html, /value="cross">允许跨屏幕甩抛/);
  assert.match(html, /confineToScreen:element\('throw-scope'\)\.value==='single'/);
  assert.match(html, /element\('throw-scope'\)\.value=config\.confineToScreen===true\?'single':'cross'/);
  assert.match(html, /id="autostart"/);
  assert.match(html, /id="assistant-history-limit"/);
  assert.match(html, /id="clear-assistant-history"/);
  assert.match(html, /assistantHistoryLimit:historyLimit/);
  assert.match(html, /id="drag-spring"/);
  assert.match(html, /dragSpring:draftDragSpring/);
  assert.doesNotMatch(html, /id="event-rotation"/);
  assert.doesNotMatch(html, /id="save-app"/);
  const assistantHtml = await readFile(new URL('./assistant.html', import.meta.url), 'utf8');
  assert.match(assistantHtml, /id="history-btn"/);
  assert.match(assistantHtml, /id="history-panel"/);
  assert.match(assistantHtml, /\/desktop\/assistant\/history/);
});

test('设置页快捷键控件使用键盘录入模块', () => {
  assert.deepEqual(captureShortcut({ key: 'q', ctrlKey: true, altKey: true, shiftKey: false, metaKey: false, repeat: false }), { state: 'captured', shortcut: 'Control+Alt+Q' });
});

test('启动设置校验并保留默认值', () => {
  assert.deepEqual(normalizeAppSettings({}), {
    ...DEFAULT_APP_SETTINGS,
  });
  assert.deepEqual(normalizeAppSettings({ autostartEnabled: true }), {
    ...DEFAULT_APP_SETTINGS, autostartEnabled: true,
  });
  assert.equal(normalizeAppSettings({ autostartEnabled: false }, { autostartEnabled: true, assistantShortcut: 'Ctrl+Alt+Q' }).assistantShortcut, 'Control+Alt+Q');
  assert.equal(normalizeAppSettings({ assistantShortcut: '' }, { whisperSec: 300 }).assistantShortcut, '');
  assert.throws(() => normalizeAppSettings({ assistantShortcut: 'A' }), /快捷键/);
  assert.equal(normalizeAppSettings({ assistantHistoryLimit: 0 }).assistantHistoryLimit, 0);
  assert.equal(normalizeAppSettings({ assistantHistoryLimit: 50 }).assistantHistoryLimit, 50);
  assert.equal(normalizeAppSettings({ autostartEnabled: true }, { assistantHistoryLimit: 12 }).assistantHistoryLimit, 12);
  for (const invalid of [-1, 101, 2.5, '10', null]) {
    assert.throws(() => normalizeAppSettings({ assistantHistoryLimit: invalid }), /历史记录条数/);
  }
});

test('登录自启文件包含安全的 Exec 和标记', () => {
  const entry = autostartDesktopEntry('/home/test/A B/dafeiyu');
  assert.match(entry, /^\[Desktop Entry\]/);
  assert.match(entry, /Exec="\/home\/test\/A B\/dafeiyu" --autostart/);
  assert.match(entry, /X-Dafeiyu-Autostart=true/);
});

