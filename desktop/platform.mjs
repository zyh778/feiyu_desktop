/** 独立版的平台路径；保留 Linux 的 XDG 约定和显式目录覆盖。 */
import { homedir } from 'node:os';
import path from 'node:path';

/** Windows 使用用户的漫游数据目录，不受其他工具设置的 XDG 变量影响。 */
export function desktopDataDir({ platform = process.platform, env = process.env, home = homedir() } = {}) {
  if (env.DAFEIYU_DATA_DIR) return path.resolve(env.DAFEIYU_DATA_DIR);
  if (platform === 'win32') return path.win32.join(env.APPDATA || path.win32.join(home, 'AppData', 'Roaming'), 'dafeiyu');
  return path.posix.join(env.XDG_DATA_HOME || path.posix.join(home, '.local/share'), 'dafeiyu');
}

/** 官方 Electron 压缩包在各平台的可执行文件布局。 */
export function electronRelativePath(platform = process.platform) {
  if (platform === 'win32') return 'electron.exe';
  if (platform === 'darwin') return 'Electron.app/Contents/MacOS/Electron';
  return 'electron';
}
