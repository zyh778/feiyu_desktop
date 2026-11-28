/** 验证真实增量交付、分包解析、中断和接口兼容，不使用用户的服务或密钥。 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { createApiLlm } from './api-llm.mjs';

const settings = { baseUrl: 'https://example.test/v1', model: 'stream-test', apiKey: 'test-key' };
/** 将模型文本编码成与服务商一致的 SSE 增量事件。 */
const delta = text => 'data: ' + JSON.stringify({ choices: [{ delta: { content: text } }] }) + '\n\n';

/** 用真实 ReadableStream 模拟可控的接口分包及连接取消。 */
function responseStream(text, { bytewise = false, open = false, cancel = () => {} } = {}) {
  let source;
  const bytes = new TextEncoder().encode(text);
  const body = new ReadableStream({
    start(controller) {
      source = controller;
      if (bytewise) for (const byte of bytes) controller.enqueue(Uint8Array.of(byte));
      else controller.enqueue(bytes);
      if (!open) controller.close();
    },
    cancel,
  });
  return { response: new Response(body, { headers: { 'content-type': 'text/event-stream' } }), source };
}

test('模型尚未结束时即可取得首段内容，并请求真正的流式响应', async () => {
  const fixture = responseStream(delta('第一段'), { open: true });
  let payload;
  const llm = createApiLlm({ loadSettings: () => settings, fetchImpl: async (_url, options) => {
    payload = JSON.parse(options.body);
    return fixture.response;
  } });
  const iterator = llm.stream({ messages: [] });
  const pending = iterator.next();
  let timer;
  try {
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(payload.stream, true);
    const first = await Promise.race([pending, new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Error('首段内容被缓冲到整个回答结束')), 1000);
    })]);
    assert.deepEqual(first.value, { type: 'text', text: '第一段' });
    assert.equal(llm.status.busy, true);
  } finally {
    clearTimeout(timer);
    fixture.source.enqueue(new TextEncoder().encode('data: [DONE]\n\n'));
    fixture.source.close();
    await pending.catch(() => {});
    await iterator.return();
  }
  assert.equal(llm.status.busy, false);
});

test('中文 UTF-8、CRLF、心跳和多行事件被拆到单字节时仍正确解析', async () => {
  const text = ': heartbeat\r\n\r\ndata: {"choices":\r\ndata: [{"delta":{"content":"你好🐟"}}]}\r\n\r\n'
    + delta('\n第二段').replaceAll('\n', '\r\n') + 'data: [DONE]\r\n\r\n';
  const llm = createApiLlm({ loadSettings: () => settings, fetchImpl: async () => responseStream(text, { bytewise: true }).response });
  const chunks = [];
  for await (const chunk of llm.stream({ messages: [] })) chunks.push(chunk.text);
  assert.deepEqual(chunks, ['你好🐟', '\n第二段']);
  assert.equal(llm.status.lastError, null);
});

test('流中错误保留已交付的内容、隐藏密钥并释放忙碌状态', async () => {
  const fixture = responseStream(delta('已经生成') + 'data: {"error":{"message":"upstream test-key failed"}}\n\n');
  const llm = createApiLlm({ loadSettings: () => settings, fetchImpl: async () => fixture.response });
  const chunks = [];
  await assert.rejects(async () => {
    for await (const chunk of llm.stream({ messages: [] })) chunks.push(chunk.text);
  }, /upstream/);
  assert.deepEqual(chunks, ['已经生成']);
  assert.equal(llm.status.busy, false);
  assert.ok(!llm.status.lastError.includes(settings.apiKey));
  assert.equal(llm.status.lastSuccessAt, null);
});

test('缺少完成标记的断流不能被记作成功', async () => {
  const llm = createApiLlm({ loadSettings: () => settings, fetchImpl: async () => responseStream(delta('未完成')).response });
  await assert.rejects(async () => { for await (const _chunk of llm.stream({ messages: [] })) {} }, /结束|中断/);
  assert.equal(llm.status.busy, false);
  assert.equal(llm.status.lastSuccessAt, null);
});

test('提前结束消费会取消底层响应，不留下打开的连接', async () => {
  let cancelled = false;
  const fixture = responseStream(delta('部分回答'), { open: true, cancel: () => { cancelled = true; } });
  const llm = createApiLlm({ loadSettings: () => settings, fetchImpl: async () => fixture.response });
  const iterator = llm.stream({ messages: [] });
  const first = iterator.next();
  const timer = setTimeout(() => fixture.source.close(), 1000);
  try {
    assert.equal((await first).value.text, '部分回答');
    await iterator.return();
    assert.equal(cancelled, true);
    assert.equal(llm.status.busy, false);
  } finally { clearTimeout(timer); }
});

test('接口明确拒绝流式参数时只回退一次普通 JSON 请求', async () => {
  const modes = [];
  const llm = createApiLlm({ loadSettings: () => settings, fetchImpl: async (_url, options) => {
    modes.push(JSON.parse(options.body).stream);
    if (modes.length === 1) return Response.json({ error: { message: 'stream is not supported' } }, { status: 400 });
    return Response.json({ choices: [{ message: { content: '兼容回复' } }] });
  } });
  const chunks = [];
  for await (const chunk of llm.stream({ messages: [] })) chunks.push(chunk.text);
  assert.deepEqual(modes, [true, false]);
  assert.deepEqual(chunks, ['兼容回复']);
});

test('等待后续增量时取消会立即释放连接和忙碌状态', async () => {
  let cancelled = false;
  const fixture = responseStream(delta('首段'), { open: true, cancel: () => { cancelled = true; } });
  const controller = new AbortController();
  const llm = createApiLlm({ loadSettings: () => settings, fetchImpl: async () => fixture.response });
  const iterator = llm.stream({ messages: [], signal: controller.signal });
  assert.equal((await iterator.next()).value.text, '首段');
  const pending = iterator.next();
  controller.abort();
  await assert.rejects(pending, /已取消生成/);
  assert.equal(cancelled, true);
  assert.equal(llm.status.busy, false);
  assert.equal(llm.status.lastError, null);
});

test('HTTP 错误中的长密钥在截断错误消息前完整隐藏', async () => {
  const apiKey = 'fixture-token-' + 'x'.repeat(512);
  const llm = createApiLlm({ loadSettings: () => ({ ...settings, apiKey }), fetchImpl: async () =>
    Response.json({ error: { message: 'denied ' + apiKey } }, { status: 401 }) });
  await assert.rejects(async () => { for await (const _chunk of llm.stream({ messages: [] })) {} },
    error => !error.message.includes('fixture-token-') && error.message.includes('[已隐藏密钥]'));
});

for (const [label, wire, reason] of [
  ['无效 JSON', 'data: {broken}\n\n', /无效/],
  ['空事件对象', 'data: null\n\n', /无效/],
  ['过大的事件', 'data: ' + 'x'.repeat(1048577) + '\n\n', /过大/],
]) {
  test(`异常流式输入被拒绝：${label}`, async () => {
    const llm = createApiLlm({ loadSettings: () => settings, fetchImpl: async () => responseStream(wire).response });
    await assert.rejects(async () => { for await (const _chunk of llm.stream({ messages: [] })) {} }, reason);
    assert.equal(llm.status.busy, false);
  });
}
