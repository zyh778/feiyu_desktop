/** 键盘录入快捷键的边界与显示文本测试。 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { captureShortcut, displayShortcut } from './shortcut-capture.mjs';
import shortcuts from './assistant-shortcut.cjs';
const { normalizeAssistantShortcut } = shortcuts;

/** 构造最小 KeyboardEvent 形状，避免单测依赖浏览器窗口。 */
const key = (value, modifiers = {}) => ({ key: value, repeat: false, ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, ...modifiers });

test('按键录入输出 Electron 规范并按平台映射 Meta', () => {
  assert.deepEqual(captureShortcut(key('q', { ctrlKey: true, altKey: true })), { state: 'captured', shortcut: 'Control+Alt+Q' });
  assert.deepEqual(captureShortcut(key(' ', { ctrlKey: true, altKey: true })), { state: 'captured', shortcut: 'Control+Alt+Space' });
  assert.deepEqual(captureShortcut(key('q', { metaKey: true }), 'darwin'), { state: 'captured', shortcut: 'Command+Q' });
  assert.deepEqual(captureShortcut(key('F8')), { state: 'captured', shortcut: 'F8' });
});

test('修饰键等待主键，退格清空，普通裸字母与仅 Shift 组合拒绝', () => {
  assert.deepEqual(captureShortcut(key('Control')), { state: 'pending' });
  assert.deepEqual(captureShortcut(key('Backspace')), { state: 'captured', shortcut: '', cleared: true });
  assert.deepEqual(captureShortcut(key('Delete', { ctrlKey: true, altKey: true })), { state: 'captured', shortcut: 'Control+Alt+Delete' });
  assert.equal(captureShortcut(key('a')).state, 'error');
  assert.equal(captureShortcut(key('Q', { shiftKey: true })).state, 'error');
  assert.equal(captureShortcut(key(' ', { shiftKey: true })).state, 'error');
  assert.deepEqual(captureShortcut(key('Q', { ctrlKey: true, shiftKey: true })), { state: 'captured', shortcut: 'Control+Shift+Q' });
  assert.deepEqual(captureShortcut(key('F8', { shiftKey: true })), { state: 'captured', shortcut: 'Shift+F8' });
  assert.equal(captureShortcut(key('Unidentified', { ctrlKey: true })).state, 'error');
});

test('显示文本按平台适配且都能无损回传给快捷键校验', () => {
  assert.equal(displayShortcut('Control+Alt+Super+Space'), 'Ctrl+Alt+Win+空格');
  assert.equal(displayShortcut('Control+Alt+Super+Space', 'linux'), 'Ctrl+Alt+Super+空格');
  for (const [platform, raw] of [
    ['win32', 'Control+Alt+Super+Space'],
    ['linux', 'Control+Alt+Super+PageUp'],
    ['win32', 'Control+Alt+PageDown'],
    ['darwin', 'Alt+Command+Return'],
    ['linux', 'F8'],
  ]) {
    assert.equal(normalizeAssistantShortcut(displayShortcut(raw, platform), platform), raw);
  }
});
