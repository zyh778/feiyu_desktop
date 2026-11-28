/** 本机真实 HTTP 连接验证增量转发、旧客户端和取消传递。 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { sendAssistantResponse } from './assistant-response.mjs';
import eventStream from './event-stream.cjs';

/** 每个用例独立监听随机端口，结束时关闭测试连接。 */
async function serverFor(t, llm) {
  const server = createServer((req, res) => {
    void sendAssistantResponse(req, res, llm, { messages: [] }).catch(error => res.destroy(error));
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  t.after(() => { server.closeAllConnections();return new Promise(resolve => server.close(resolve)); });
  return `http://127.0.0.1:${server.address().port}`;
}

test('后台在模型完成前发送增量，并用独立完成事件结束', async t => {
  const gate = Promise.withResolvers();
  t.after(() => gate.resolve());
  let finished = false;
  const url = await serverFor(t, { async *stream() {
    yield { type: 'text', text: '第一段' };
    await gate.promise;
    yield { type: 'text', text: '第二段' };
    finished = true;
  } });
  const response = await fetch(url, { headers: { accept: 'text/event-stream' }, signal: AbortSignal.timeout(3000) });
  assert.match(response.headers.get('content-type'), /text\/event-stream/);
  const events = eventStream.readEvents(response.body);
  const first = (await events.next()).value;
  assert.equal(first.event, 'delta');
  assert.deepEqual(JSON.parse(first.data), { text: '第一段' });
  assert.equal(finished, false);
  gate.resolve();
  const rest = [];
  for await (const event of events) rest.push(event);
  assert.deepEqual(rest.map(event => event.event), ['delta', 'done']);
});

test('没有请求流式输出的旧客户端仍取得完整 JSON', async t => {
  const url = await serverFor(t, { async *stream() {
    yield { type: 'text', text: '你好' };
    yield { type: 'text', text: '，世界。' };
  } });
  const response = await fetch(url);
  assert.deepEqual(await response.json(), { reply: '你好，世界。' });
});

test('客户端停止读取时模型请求收到取消信号', async t => {
  const cancelled = Promise.withResolvers();
  const url = await serverFor(t, { async *stream({ signal }) {
    try {
      yield { type: 'text', text: '部分回答' };
      await new Promise(resolve => {
        if (signal.aborted) resolve();
        else signal.addEventListener('abort', resolve, { once: true });
      });
      signal.throwIfAborted();
    } finally { cancelled.resolve(signal.aborted); }
  } });
  const controller = new AbortController();
  const response = await fetch(url, { headers: { accept: 'text/event-stream' }, signal: controller.signal });
  const events = eventStream.readEvents(response.body, { signal: controller.signal });
  await events.next();
  controller.abort();
  await events.return();
  let timer;
  try {
    assert.equal(await Promise.race([cancelled.promise, new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Error('取消没有传递给模型')), 1500);
    })]), true);
  } finally { clearTimeout(timer); }
});

test('流中错误使用错误事件，不能伪装成已完成的回答', async t => {
  const url = await serverFor(t, { async *stream() {
    yield { type: 'text', text: '保留这部分' };
    throw new Error('接口连接中断');
  } });
  const response = await fetch(url, { headers: { accept: 'text/event-stream' } });
  const events = [];
  for await (const event of eventStream.readEvents(response.body)) events.push(event);
  assert.deepEqual(events.map(event => event.event), ['delta', 'error']);
  assert.equal(JSON.parse(events[1].data).error, '接口连接中断');
});
