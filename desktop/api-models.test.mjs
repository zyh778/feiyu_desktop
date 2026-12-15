/** 自动发现模型必须兼容常见地址、保留当前选择，并保护已保存的密钥。 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as api from './api-llm.mjs';

test('模型列表使用 GET /models，支持基地址与完整补全地址', async () => {
  assert.equal(typeof api.fetchApiModels, 'function');
  for (const baseUrl of ['https://example.test/v1', 'https://example.test/v1/', 'https://example.test/v1/chat/completions']) {
    let request;
    const models = await api.fetchApiModels({ baseUrl, apiKey: 'private-key', model: '' }, { fetchImpl: async (url, options) => {
      request = { url, ...options };
      return new Response(JSON.stringify({ data: [{ id: 'model-b' }, { id: 'model-a' }, { id: 'model-b' }, { id: '' }, { id: 42 }] }));
    } });
    assert.equal(request.url, 'https://example.test/v1/models');
    assert.equal(request.method, 'GET');
    assert.equal(request.headers.authorization, 'Bearer private-key');
    assert.equal(request.redirect, 'error');
    assert.deepEqual(models, [{ id: 'model-a', name: 'model-a' }, { id: 'model-b', name: 'model-b' }]);
  }
});

test('本地无密钥接口可发现模型，并兼容 models 数组', async () => {
  assert.equal(typeof api.fetchApiModels, 'function');
  const models = await api.fetchApiModels({ baseUrl: 'http://localhost:11434/v1', apiKey: '' }, { fetchImpl: async (_url, options) => {
    assert.equal(options.headers.authorization, undefined);
    return new Response(JSON.stringify({ models: [{ name: 'local-model' }, 'another-model'] }));
  } });
  assert.deepEqual(models.map(model => model.id), ['another-model', 'local-model']);
});

test('模型发现错误保留可操作原因，但绝不回显密钥', async () => {
  assert.equal(typeof api.fetchApiModels, 'function');
  const settings = { baseUrl: 'https://example.test/v1', apiKey: 'secret-test-key' };
  for (const status of [401, 404, 429]) {
    await assert.rejects(api.fetchApiModels(settings, { fetchImpl: async () => new Response(JSON.stringify({ error: { message: 'Invalid secret-test-key' } }), { status }) }), error => error.message.includes(String(status)) && !error.message.includes(settings.apiKey));
  }
  await assert.rejects(api.fetchApiModels(settings, { fetchImpl: async () => new Response('<html>not a models API</html>') }), /JSON/);
  await assert.rejects(api.fetchApiModels(settings, { fetchImpl: async () => new Response('{}') }), /模型列表/);
  await assert.rejects(api.fetchApiModels(settings, { fetchImpl: async () => new Response('{"data":[]}') }), /模型/);
});

test('模型发现支持取消、超时，不把请求信号丢给悬空连接', async () => {
  assert.equal(typeof api.fetchApiModels, 'function');
  const controller = new AbortController();
  controller.abort();
  await assert.rejects(api.fetchApiModels({ baseUrl: 'https://example.test/v1' }, { signal: controller.signal, fetchImpl: async (_url, options) => {
    options.signal.throwIfAborted();
  } }), /取消|abort/i);
  await assert.rejects(api.fetchApiModels({ baseUrl: 'https://example.test/v1' }, { fetchImpl: async () => { throw new DOMException('expired', 'TimeoutError'); } }), /超时/);
});

test('未保存接口的模型发现不会把旧密钥发送到不同服务商', () => {
  assert.equal(typeof api.modelDiscoverySettings, 'function');
  const current = { baseUrl: 'https://old.test/v1', model: 'keep-model', apiKey: 'stored-key' };
  assert.equal(api.modelDiscoverySettings({ baseUrl: 'https://old.test/v1/chat/completions', apiKey: '' }, current).apiKey, 'stored-key');
  assert.equal(api.modelDiscoverySettings({ baseUrl: 'https://new.test/v1', apiKey: '' }, current).apiKey, '');
  assert.equal(api.modelDiscoverySettings({ baseUrl: 'https://new.test/v1', apiKey: 'new-key' }, current).apiKey, 'new-key');
  assert.equal(current.model, 'keep-model');
  assert.equal(current.apiKey, 'stored-key');
});

test('多供应商配置支持迁移、新增、切换、删除与跨源密钥隔离', () => {
  const migrated = api.normalizeAiStore({ baseUrl: 'https://api.deepseek.com/v1', model: 'deepseek-chat', apiKey: 'sk-ds' });
  assert.equal(migrated.providers.length, 1);
  assert.equal(migrated.activeProviderId, 'default');
  assert.equal(migrated.providers[0].name, 'DeepSeek');

  const added = api.upsertAiProvider(migrated, {
    create: true,
    name: '我的中转',
    baseUrl: 'https://relay.example.com/v1',
    model: 'gpt-4o-mini',
    apiKey: 'sk-relay',
    activate: true,
  });
  assert.equal(added.providers.length, 2);
  assert.equal(added.baseUrl, 'https://relay.example.com/v1');
  assert.equal(added.apiKey, 'sk-relay');

  const pub = api.publicAiSettings(added);
  assert.equal(pub.providers.length, 2);
  assert.equal(pub.activeProviderName, '我的中转');
  assert.equal('apiKey' in pub, false);
  assert.equal(pub.providers.every(p => !('apiKey' in p)), true);

  const previewNew = api.providerPreviewSettings(added, { create: true, baseUrl: 'https://third.example.com/v1', apiKey: '' });
  assert.equal(previewNew.apiKey, '');

  const switched = api.selectAiProvider(added, 'default');
  assert.equal(switched.baseUrl, 'https://api.deepseek.com/v1');
  assert.equal(switched.apiKey, 'sk-ds');

  const relayId = added.providers[1].id;
  const deleted = api.deleteAiProvider(switched, relayId);
  assert.equal(deleted.providers.length, 1);
  assert.throws(() => api.deleteAiProvider(deleted, 'default'), /至少需要保留一个/);
});

