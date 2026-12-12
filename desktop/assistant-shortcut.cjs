/** 宿主和 Electron 共用的快捷键规则，不依赖窗口或渲染器。 */
const DEFAULT_ASSISTANT_SHORTCUT = process.platform === 'darwin' ? 'Command+Alt+Space' : 'Control+Alt+Space';

/** 将常见别名转成 Electron accelerator，避免普通打字被全局快捷键拦截。 */
function normalizeAssistantShortcut(value, platform = process.platform) {
  if (typeof value !== 'string' || value.length > 100) throw new Error('快捷键必须是有效的组合键文本');
  if (!value.trim()) return '';
  const aliases = { ctrl: 'Control', control: 'Control', alt: 'Alt', option: 'Alt', shift: 'Shift',
    win: platform === 'darwin' ? 'Command' : 'Super',
    cmd: platform === 'darwin' ? 'Command' : 'Super', command: platform === 'darwin' ? 'Command' : 'Super',
    meta: platform === 'darwin' ? 'Command' : 'Super', super: platform === 'darwin' ? 'Command' : 'Super',
    commandorcontrol: platform === 'darwin' ? 'Command' : 'Control', cmdorctrl: platform === 'darwin' ? 'Command' : 'Control' };
  const keys = { space: 'Space', '空格': 'Space', enter: 'Return', return: 'Return', '回车': 'Return', tab: 'Tab', escape: 'Escape', esc: 'Escape',
    up: 'Up', down: 'Down', left: 'Left', right: 'Right', home: 'Home', end: 'End', pageup: 'PageUp', '上翻页': 'PageUp', pagedown: 'PageDown', '下翻页': 'PageDown', insert: 'Insert', delete: 'Delete', plus: 'Plus', '+': 'Plus' };
  const parts = value.split('+').map(part => part.trim().toLowerCase());
  const rawKey = parts.pop();
  const key = keys[rawKey] || (/^[a-z0-9]$|^f(?:[1-9]|1[0-9]|2[0-4])$/.test(rawKey || '') ? rawKey.toUpperCase() : '');
  const modifiers = parts.map(part => aliases[part]);
  if (!key || modifiers.some(modifier => !modifier) || new Set(modifiers).size !== modifiers.length ||
      (!/^F\d+$/.test(key) && !modifiers.some(modifier => modifier !== 'Shift'))) {
    throw new Error('快捷键格式无效，请使用 Ctrl+Alt+Space、Ctrl+Alt+Q 或 F8 等组合');
  }
  return [...['Control', 'Alt', 'Shift', 'Command', 'Super'].filter(modifier => modifiers.includes(modifier)), key].join('+');
}

/** 先注册新键再释放旧键；冲突时旧键保持可用，不影响其他功能的注册。 */
function createAssistantShortcut(globalShortcut, openAssistant, onError = console.error) {
  let activeShortcut = '';
  let opening = false;
  const state = (ok = true, error = '') => ({ ok, activeShortcut, registered: Boolean(activeShortcut), error });
  /** 全局事件只负责唤起助手，避免长按时并发打开请求。 */
  const activate = async () => {
    if (opening) return;
    opening = true;
    try { await openAssistant(); }
    catch (error) { onError('[大肥鱼] 快捷问答唤起失败：' + error.message); }
    finally { opening = false; }
  };
  return {
    /** 成功后才替换旧注册；留空表示关闭快捷键。 */
    apply(value) {
      const shortcut = normalizeAssistantShortcut(value);
      if (shortcut === activeShortcut) return state();
      if (shortcut) {
        let registered = false;
        try { registered = globalShortcut.register(shortcut, activate); } catch {}
        if (!registered) return state(false, '快捷键 ' + shortcut + ' 已被占用或不受系统支持，请换一个组合。');
      }
      const previous = activeShortcut;activeShortcut = shortcut;
      if (previous) globalShortcut.unregister(previous);
      return state();
    },
    /** 退出时只释放本功能持有的快捷键。 */
    dispose() { if (activeShortcut) globalShortcut.unregister(activeShortcut);activeShortcut = ''; },
  };
}

module.exports = { DEFAULT_ASSISTANT_SHORTCUT, normalizeAssistantShortcut, createAssistantShortcut };
