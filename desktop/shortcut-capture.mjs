/** 将浏览器按键事件转换成 Electron 全局快捷键文本，供设置页和单元测试共用。 */
const MODIFIER_KEYS = new Set(['Control', 'Alt', 'Shift', 'Meta']);

/** 将浏览器按键名称映射成现有快捷键规范支持的主键。 */
function keyName(event) {
  const key = String(event.key || '');
  if (/^[a-z]$/i.test(key) || /^\d$/.test(key)) return key.toUpperCase();
  if (/^F(?:[1-9]|1[0-9]|2[0-4])$/.test(key)) return key;
  return {
    ' ': 'Space',
    Spacebar: 'Space',
    Enter: 'Return',
    Return: 'Return',
    Escape: 'Escape',
    Esc: 'Escape',
    Tab: 'Tab',
    ArrowUp: 'Up',
    ArrowDown: 'Down',
    ArrowLeft: 'Left',
    ArrowRight: 'Right',
    Home: 'Home',
    End: 'End',
    PageUp: 'PageUp',
    PageDown: 'PageDown',
    Insert: 'Insert',
    Delete: 'Delete',
    '+': 'Plus',
  }[key] || '';
}

/** 读取一次按键并返回成功、等待主键或错误状态。 */
export function captureShortcut(event, platform = 'win32') {
  const key = String(event.key || '');
  if (event.repeat) return { state: 'ignored' };
  if (key === 'Backspace' || (key === 'Delete' && !event.ctrlKey && !event.altKey && !event.shiftKey && !event.metaKey)) return { state: 'captured', shortcut: '', cleared: true };
  if (MODIFIER_KEYS.has(key)) return { state: 'pending' };
  const main = keyName(event);
  if (!main) return { state: 'error', error: '这个按键暂不支持，请使用字母、数字、F1-F24 或方向键。' };
  const modifiers = [];
  if (event.ctrlKey) modifiers.push('Control');
  if (event.altKey) modifiers.push('Alt');
  if (event.shiftKey) modifiers.push('Shift');
  if (event.metaKey) modifiers.push(platform === 'darwin' ? 'Command' : 'Super');
  if (!/^F\d+$/.test(main) && !modifiers.some(modifier => modifier !== 'Shift')) {
    return { state: 'error', error: '字母、数字和常用键需要搭配 Ctrl、Alt 或 Win/Cmd（不能仅用 Shift），F1–F24 可单独使用。' };
  }
  return { state: 'captured', shortcut: [...modifiers, main].join('+') };
}

/** 把 Electron 规范文本显示成设置页更容易理解的平台标签。 */
export function displayShortcut(value, platform = 'win32') {
  return String(value || '')
    .replaceAll('Control', 'Ctrl')
    .replaceAll('Command', 'Cmd')
    .replaceAll('Super', platform === 'linux' ? 'Super' : 'Win')
    .replaceAll('Space', '空格')
    .replaceAll('Return', '回车')
    .replaceAll('Escape', 'Esc')
    .replaceAll('PageUp', '上翻页')
    .replaceAll('PageDown', '下翻页');
}
