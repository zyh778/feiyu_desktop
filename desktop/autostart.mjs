/** 仅管理本软件创建的用户级登录项，不需要管理员权限。 */
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, unlinkSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import path from 'node:path';
import { autostartDesktopEntry } from './app-settings.mjs';

const MARKER = 'X-Dafeiyu-Autostart=true';

/** Windows 使用启动文件夹快捷方式，Linux 继续使用 XDG desktop 文件。 */
export function createAutostart({ root, platform = process.platform, env = process.env, home = homedir(), run = execFileSync }) {
  const available = platform === 'win32' || platform === 'linux';
  const file = platform === 'win32'
    ? path.win32.join(env.APPDATA || path.win32.join(home, 'AppData', 'Roaming'), 'Microsoft/Windows/Start Menu/Programs/Startup/dafeiyu.lnk')
    : path.posix.join(env.XDG_CONFIG_HOME || path.posix.join(home, '.config'), 'autostart/dafeiyu.desktop');

  /** 快捷方式描述为 UTF-16；通过标记避免覆盖或删除用户的同名文件。 */
  function isEnabled() {
    return available && existsSync(file) && readFileSync(file).includes(Buffer.from(MARKER, platform === 'win32' ? 'utf16le' : 'utf8'));
  }

  /** 开启时同步实际安装路径；关闭时只删除带本软件标记的登录项。 */
  function apply(enabled) {
    if (!available) {
      if (enabled) throw new Error('当前系统暂不支持自动启动');
      return false;
    }
    if (existsSync(file) && !isEnabled()) {
      if (enabled) throw new Error(`同名登录项已存在，请先检查：${file}`);
      return false;
    }
    if (!enabled) {
      if (isEnabled()) unlinkSync(file);
      return false;
    }
    mkdirSync(path.dirname(file), { recursive: true });
    if (platform === 'win32') {
      const powershell = path.win32.join(env.SystemRoot || 'C:\\Windows', 'System32/WindowsPowerShell/v1.0/powershell.exe');
      run(powershell, ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File',
        path.join(root, 'desktop/windows-shortcut.ps1'), '-ShortcutPath', file, '-ProjectRoot', root, '-Autostart'],
      { windowsHide: true, timeout: 10000, stdio: 'pipe' });
    } else {
      const installed = path.posix.join(home, '.local/bin/dafeiyu');
      writeFileSync(file, autostartDesktopEntry(existsSync(installed) ? installed : path.join(root, 'dafeiyu')), { mode: 0o644 });
    }
    return true;
  }

  return { available, file, isEnabled, apply };
}
