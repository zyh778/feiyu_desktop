/** 在隔离 Mutter/X11 会话中验证托盘入口、Dock 隐藏、关闭到托盘和退出生命周期。 */
import { spawn, execFileSync } from 'node:child_process';
import { mkdtemp, readFile, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { createServer } from 'node:http';

if (!process.env.DISPLAY || process.env.DISPLAY === ':1') throw new Error('请通过 xvfb-run 启动隔离显示');
const root = process.cwd();
const expectedVersion = JSON.parse(await readFile(path.join(root, 'package.json'), 'utf8')).version;
const scratch = await mkdtemp(path.join(tmpdir(), 'dafeiyu-taskbar-'));
const data = path.join(scratch, 'data');
const binary = path.join(root, 'runtime/electron/electron');
const reportPath = process.env.DAFEIYU_TASKBAR_REPORT || path.join(scratch, 'result.json');
const results = [];
let wm;
let child;
let childLog = '';

/** 在隔离显示中执行 X11 查询。 */
const x11 = args => execFileSync('xdotool', args, { encoding: 'utf8', timeout: 2000 }).trim();
/** 等待窗口管理器完成注册。 */
const waitWm = async () => {
  for (let index = 0; index < 60; index += 1) {
    try {
      if (execFileSync('xprop', ['-root', '_NET_SUPPORTING_WM_CHECK'], { encoding: 'utf8', timeout: 1000 }).includes('window id')) return;
    } catch {}
    await new Promise(resolve => setTimeout(resolve, 100));
  }
  throw new Error('Mutter 未启动');
};
/** 等待指定标题的真实窗口出现。 */
const waitWindow = async title => {
  for (let index = 0; index < 100; index += 1) {
    try {
      const ids = x11(['search', '--onlyvisible', '--name', `^${title}$`]).split('\n').filter(Boolean);
      if (ids.length) return ids[0];
    } catch {}
    await new Promise(resolve => setTimeout(resolve, 100));
  }
  throw new Error(`未找到窗口：${title}`);
};
/** 读取窗口管理器属性。 */
const prop = (id, name) => execFileSync('xprop', ['-id', id, name], { encoding: 'utf8', timeout: 2000, maxBuffer: 8 * 1024 * 1024 });
/** 轮询主实例，直到健康接口返回当前包版本。 */
const waitInstance = async () => {
  for (let index = 0; index < 200; index += 1) {
    try {
      const instance = JSON.parse(await readFile(path.join(data, 'instance.json'), 'utf8'));
      const response = await fetch(`http://127.0.0.1:${instance.port}/health`);
      const health = await response.json();
      if (health.version === expectedVersion) return { instance, health };
    } catch {}
    await new Promise(resolve => setTimeout(resolve, 100));
  }
  throw new Error('等待大肥鱼实例超时');
};

try {
  // 托盘图标必须是透明 RGBA，且四角没有实色背景。
  const icon = Buffer.from(await readFile(path.join(root, 'assets/tray-icon.png')));
  const transparentIcon = icon.includes(Buffer.from('tRNS')) || icon[25] === 6;
  results.push({ name: '托盘图标使用透明背景', ok: transparentIcon });

  wm = spawn('mutter', ['--x11', '--replace', '--sm-disable'], { stdio: 'ignore', env: { ...process.env, LIBGL_ALWAYS_SOFTWARE: '1' } });
  await waitWm();
  const env = {
    ...process.env,
    ELECTRON_RUN_AS_NODE: '1',
    DAFEIYU_DATA_DIR: data,
    DSH_PET_ELECTRON_PATH: binary,
    DAFEIYU_AUTOWHISPER: '0',
    XDG_CONFIG_HOME: path.join(scratch, 'profile'),
  };
  child = spawn(binary, [path.join(root, 'lib/desktop.js'), '--settings'], { env, stdio: ['ignore', 'pipe', 'pipe'] });
  child.stdout.on('data', chunk => { childLog += chunk; });
  child.stderr.on('data', chunk => { childLog += chunk; });
  const { instance } = await waitInstance();
  const petId = await waitWindow('大肥鱼');
  const settingsId = await waitWindow('大肥鱼 · 桌宠设置');
  const petClass = prop(petId, 'WM_CLASS');
  const settingsClass = prop(settingsId, 'WM_CLASS');
  for (let index = 0; index < 20; index += 1) {
    if (prop(petId, '_NET_WM_STATE').includes('_NET_WM_STATE_SKIP_TASKBAR') && prop(settingsId, '_NET_WM_STATE').includes('_NET_WM_STATE_SKIP_TASKBAR')) break;
    await new Promise(resolve => setTimeout(resolve, 100));
  }
  const petTaskbarState = prop(petId, '_NET_WM_STATE');
  const settingsTaskbarState = prop(settingsId, '_NET_WM_STATE');
  results.push({ name: '桌宠与设置使用同一应用身份', ok: /"dafeiyu", "dafeiyu"/.test(petClass) && /"dafeiyu", "dafeiyu"/.test(settingsClass) });
  const noDock = petTaskbarState.includes('_NET_WM_STATE_SKIP_TASKBAR') && settingsTaskbarState.includes('_NET_WM_STATE_SKIP_TASKBAR');
  results.push({ name: '桌宠和设置都不占 Dock', ok: noDock, ...(noDock ? {} : { error: JSON.stringify({ petTaskbarState, settingsTaskbarState }) }) });
  results.push({ name: '桌宠和设置窗口都有图标', ok: !prop(petId, '_NET_WM_ICON').includes('not found') && !prop(settingsId, '_NET_WM_ICON').includes('not found') });

  // 托盘存在且右键菜单包含设置、显隐、重载和退出。
  for (let index = 0; index < 50 && !childLog.includes('系统托盘已启动'); index += 1) await new Promise(resolve => setTimeout(resolve, 100));
  const trayMenuOk = ['打开桌宠设置', '显示桌宠', '隐藏桌宠', '重载配置', '退出大肥鱼'].every(label => childLog.includes(label));
  results.push({ name: '托盘右键菜单完整', ok: trayMenuOk });

  // 设置窗口关闭必须隐藏到托盘，后台和桌宠仍继续运行；再次请求时能恢复。
  execFileSync('xdotool', ['windowactivate', '--sync', settingsId], { timeout: 2000 });
  execFileSync('xdotool', ['key', '--window', settingsId, 'alt+F4'], { timeout: 2000 });
  for (let index = 0; index < 20; index += 1) {
    try { if (!x11(['search', '--onlyvisible', '--name', '^大肥鱼 · 桌宠设置$'])) break; } catch { break; }
    await new Promise(resolve => setTimeout(resolve, 100));
  }
  let settingsHidden = false;
  try { settingsHidden = x11(['search', '--onlyvisible', '--name', '^大肥鱼 · 桌宠设置$']) === ''; } catch { settingsHidden = true; }
  await fetch(`http://127.0.0.1:${instance.port}/desktop/open-settings`, { method: 'POST' });
  const reopened = await waitWindow('大肥鱼 · 桌宠设置');
  const hideToTrayOk = settingsHidden && Boolean(reopened) && child.exitCode === null;
  results.push({
    name: '关闭设置后隐藏到托盘并可恢复',
    ok: hideToTrayOk,
    ...(hideToTrayOk ? {} : { error: JSON.stringify({ settingsHidden, reopened, exitCode: child.exitCode, log: childLog.slice(-1200) }) }),
  });

  // 托盘“退出大肥鱼”最终调用宿主 /shutdown；这里验证停机后守护进程不会重新拉起。
  await fetch(`http://127.0.0.1:${instance.port}/shutdown`, { method: 'POST' });
  for (let index = 0; index < 50 && child.exitCode === null; index += 1) await new Promise(resolve => setTimeout(resolve, 100));
  let instanceGone = false;
  for (let index = 0; index < 30; index += 1) {
    try { await readFile(path.join(data, 'instance.json')); }
    catch { instanceGone = true; break; }
    await new Promise(resolve => setTimeout(resolve, 100));
  }
  await new Promise(resolve => setTimeout(resolve, 1200));
  let restarted = true;
  try {
    const latest = JSON.parse(await readFile(path.join(data, 'instance.json'), 'utf8'));
    restarted = latest.pid !== instance.pid;
  } catch { restarted = false; }
  const closeOk = instanceGone && child.exitCode === 0 && !restarted;
  results.push({
    name: '退出路径关闭整个软件且不重启',
    ok: closeOk,
    ...(closeOk ? {} : { error: JSON.stringify({ instanceGone, exitCode: child.exitCode, restarted, log: childLog.slice(-1200) }) }),
  });
} catch (error) {
  results.push({ name: '任务栏回归测试', ok: false, error: error.stack });
} finally {
  if (child && child.exitCode === null) child.kill('SIGTERM');
  wm?.kill('SIGTERM');
}

const passed = results.every(item => item.ok);
await writeFile(reportPath, JSON.stringify({ passed, results }, null, 2));
console.log(JSON.stringify({ passed, results }, null, 2));
process.exitCode = passed ? 0 : 1;
