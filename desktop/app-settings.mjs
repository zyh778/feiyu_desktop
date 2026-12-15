/** 独立桌面版的应用启动设置：纯逻辑，便于测试和复用。 */
import shortcuts from './assistant-shortcut.cjs';
const { DEFAULT_ASSISTANT_SHORTCUT, normalizeAssistantShortcut } = shortcuts;
export const DEFAULT_ASSISTANT_HISTORY_LIMIT = 20;
export const MAX_ASSISTANT_HISTORY_LIMIT = 100;

export const DEFAULT_APP_SETTINGS = {
  autostartEnabled: false,
  assistantShortcut: DEFAULT_ASSISTANT_SHORTCUT,
  assistantHistoryLimit: DEFAULT_ASSISTANT_HISTORY_LIMIT,
};

/** 规范化设置并拒绝非法布尔值、快捷键或历史保留条数。 */
export function normalizeAppSettings(input = {}, current = DEFAULT_APP_SETTINGS) {
  const autostartEnabled = input.autostartEnabled ?? current.autostartEnabled ?? DEFAULT_APP_SETTINGS.autostartEnabled;
  if (typeof autostartEnabled !== 'boolean') throw new Error('autostartEnabled 必须是布尔值');
  const assistantShortcut = normalizeAssistantShortcut(Object.hasOwn(input, 'assistantShortcut') ? input.assistantShortcut : current.assistantShortcut ?? DEFAULT_ASSISTANT_SHORTCUT);
  const rawLimit = Object.hasOwn(input, 'assistantHistoryLimit')
    ? input.assistantHistoryLimit
    : current.assistantHistoryLimit ?? DEFAULT_ASSISTANT_HISTORY_LIMIT;
  if (typeof rawLimit !== 'number' || !Number.isInteger(rawLimit) || rawLimit < 0 || rawLimit > MAX_ASSISTANT_HISTORY_LIMIT) {
    throw new Error('快捷问答历史记录条数必须是 0 至 100 的整数');
  }
  return { autostartEnabled, assistantShortcut, assistantHistoryLimit: rawLimit };
}

/** 生成 XDG 登录自启文件；Exec 路径按 Desktop Entry 规则转义。 */
export function autostartDesktopEntry(execPath) {
  const escaped = String(execPath).replace(/([\\`"$])/g, '\\$1');
  return [
    '[Desktop Entry]',
    'Type=Application',
    'Name=大肥鱼',
    'Comment=登录桌面后自动启动大肥鱼桌宠',
    `Exec="${escaped}" --autostart`,
    'Icon=dafeiyu',
    'Terminal=false',
    'StartupNotify=false',
    'X-GNOME-Autostart-enabled=true',
    'X-Dafeiyu-Autostart=true',
    '',
  ].join('\n');
}

