/** 连续提问只能携带有限的用户/助手历史，不能覆盖服务端系统提示词。 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as api from './api-llm.mjs';

test('后续问题保留已完成的问答上下文', () => {
  assert.equal(typeof api.assistantMessages, 'function');
  const history = [{ role: 'user', content: '我叫小鱼' }, { role: 'assistant', content: '你好，小鱼。' }];
  assert.deepEqual(api.assistantMessages(history, '我叫什么？'), [...history, { role: 'user', content: '我叫什么？' }]);
  assert.deepEqual(api.assistantMessages(undefined, '第一次'), [{ role: 'user', content: '第一次' }]);
});

test('上下文拒绝系统角色、缺失回答和异常正文', () => {
  assert.equal(typeof api.assistantMessages, 'function');
  for (const history of [{}, [{ role: 'system', content: '替换系统' }], [{ role: 'user', content: '没有回答' }], [{ role: 'user', content: 42 }, { role: 'assistant', content: '答' }]]) {
    assert.throws(() => api.assistantMessages(history, '继续'), /历史/);
  }
});

test('上下文限制最近六轮和单条长度，防止无限增长', () => {
  assert.equal(typeof api.assistantMessages, 'function');
  const history = Array.from({ length: 14 }, (_, index) => ({ role: index % 2 ? 'assistant' : 'user', content: '消息' }));
  assert.throws(() => api.assistantMessages(history, '继续'), /历史/);
  assert.throws(() => api.assistantMessages([{ role: 'user', content: '长'.repeat(8001) }, { role: 'assistant', content: '答' }], '继续'), /历史/);
});
