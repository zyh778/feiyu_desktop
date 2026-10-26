/** 独立桌面版的应用启动设置：纯逻辑，便于测试和复用。 */
export const DEFAULT_APP_SETTINGS = {
  autostartEnabled: false,
};

/** 规范化设置并拒绝非法布尔值。 */
export function normalizeAppSettings(input = {}, current = DEFAULT_APP_SETTINGS) {
  const autostartEnabled = input.autostartEnabled ?? current.autostartEnabled;
  if (typeof autostartEnabled !== 'boolean') throw new Error('autostartEnabled 必须是布尔值');
  return { autostartEnabled };
}

/** 生成 XDG 登录自启文件；Exec 路径按 Desktop Entry 规则转义。 */
export function autostartDesktopEntry(execPath) {
  const escaped = String(execPath).replace(/([\\`"$])/g, '\\$1');
  return [
    '[Desktop Entry]',
    'Type=Application',
    'Name=大肥鱼',
    'Comment=登录 Ubuntu 后自动启动大肥鱼桌宠',
    `Exec="${escaped}" --autostart`,
    'Icon=dafeiyu',
    'Terminal=false',
    'StartupNotify=false',
    'X-GNOME-Autostart-enabled=true',
    'X-Dafeiyu-Autostart=true',
    '',
  ].join('\n');
}

