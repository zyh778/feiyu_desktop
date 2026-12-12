/** 全局快捷键的规范化、冲突回退和退出清理。 */
import test from 'node:test';
import assert from 'node:assert/strict';
import shortcuts from './assistant-shortcut.cjs';
const { normalizeAssistantShortcut, createAssistantShortcut } = shortcuts;

test('快捷键兼容常见别名，按固定顺序输出并支持留空关闭', () => {
  assert.equal(normalizeAssistantShortcut(' shift + ctrl + alt + q '), 'Control+Alt+Shift+Q');
  assert.equal(normalizeAssistantShortcut('Ctrl+Alt+Space'), 'Control+Alt+Space');
  assert.equal(normalizeAssistantShortcut('Ctrl+Alt+空格'), 'Control+Alt+Space');
  assert.equal(normalizeAssistantShortcut('Win+Alt+Q', 'win32'), 'Alt+Super+Q');
  assert.equal(normalizeAssistantShortcut('Super+Alt+Q', 'linux'), 'Alt+Super+Q');
  assert.equal(normalizeAssistantShortcut('Ctrl+Alt+上翻页'), 'Control+Alt+PageUp');
  assert.equal(normalizeAssistantShortcut('Ctrl+Alt+下翻页'), 'Control+Alt+PageDown');
  assert.equal(normalizeAssistantShortcut('Ctrl+Alt+Delete'), 'Control+Alt+Delete');
  assert.equal(normalizeAssistantShortcut('Ctrl+Alt+Plus'), 'Control+Alt+Plus');
  assert.equal(normalizeAssistantShortcut('CommandOrControl+Space', 'darwin'), 'Command+Space');
  assert.equal(normalizeAssistantShortcut('F8'), 'F8');
  assert.equal(normalizeAssistantShortcut(''), '');
});

test('拒绝裸字符、仅修饰键、重复修饰键及无效快捷键', () => {
  for (const value of [null, 42, 'Q', 'Space', 'Shift+Q', 'Control', 'Ctrl+Control+Q', 'Ctrl+Alt+Q+R', 'Ctrl++', 'Ctrl+F99', 'Control+'.repeat(20)]) {
    assert.throws(() => normalizeAssistantShortcut(value), /快捷键/);
  }
});

/** 用独立占用的键模拟其他应用，记录真实注册和释放顺序。 */
function fakeShortcuts() {
  const bindings = new Map([['Control+Alt+J', () => {}]]);
  const operations = [];
  return {
    bindings, operations,
    register(key, callback) { operations.push(['register', key]);if (bindings.has(key)) return false;bindings.set(key, callback);return true; },
    unregister(key) { operations.push(['unregister', key]);bindings.delete(key); },
  };
}

test('后台快捷键调用打开助手，修改时先注册新键再释放旧键', async () => {
  const api = fakeShortcuts();let opened = 0;
  const controller = createAssistantShortcut(api, async () => { opened++; });
  assert.equal(controller.apply('Ctrl+Alt+Space').registered, true);
  await api.bindings.get('Control+Alt+Space')();
  assert.equal(opened, 1);
  assert.equal(controller.apply('Ctrl+Alt+Q').activeShortcut, 'Control+Alt+Q');
  assert.deepEqual(api.operations.slice(-2), [['register', 'Control+Alt+Q'], ['unregister', 'Control+Alt+Space']]);
  const count = api.operations.length;controller.apply('Control+Alt+Q');
  assert.equal(api.operations.length, count, '同一个快捷键不能重复注册');
  controller.dispose();assert.equal(api.bindings.has('Control+Alt+Q'), false);
  assert.equal(api.bindings.has('Control+Alt+J'), true, '不能注销不属于本功能的快捷键');
});

test('注册冲突保留旧键，禁用后释放，重新启用恢复', () => {
  const api = fakeShortcuts();const controller = createAssistantShortcut(api, () => {});
  controller.apply('Ctrl+Alt+Space');
  const failed = controller.apply('Ctrl+Alt+J');
  assert.equal(failed.ok, false);assert.equal(failed.activeShortcut, 'Control+Alt+Space');
  assert.equal(api.bindings.has('Control+Alt+Space'), true);
  const disabled = controller.apply('');
  assert.equal(disabled.ok, true);assert.equal(disabled.registered, false);
  assert.equal(api.bindings.has('Control+Alt+Space'), false);
  assert.equal(controller.apply('Ctrl+Alt+Space').ok, true);
});
