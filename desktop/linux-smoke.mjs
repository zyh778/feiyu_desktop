/** Linux 隔离 Xvfb 冒烟测试：与 windows-smoke 对齐，验证桌宠、设置、流式问答、Markdown 与全局快捷键。 */
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { appendFile, mkdir, mkdtemp, readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

if (process.platform !== 'linux') throw new Error('此图形冒烟测试仅支持 Linux（需通过 xvfb-run 启动）');
if (!process.env.DISPLAY || process.env.DISPLAY === ':1') throw new Error('请通过 npm run test:linux 启动隔离显示');
const root = fileURLToPath(new URL('..', import.meta.url));
const cache = path.join(root, '.cache');
await mkdir(cache, { recursive: true });
const scratch = await mkdtemp(path.join(cache, 'linux-smoke-'));
const data = path.join(scratch, 'data');
await mkdir(data);
// 使用罕见组合避免与桌面环境默认快捷键冲突，设置只写入临时隔离目录。
await writeFile(path.join(data, 'preferences.json'), JSON.stringify({ assistantShortcut: 'Control+Alt+Shift+F11', autostartEnabled: false }));
const binary = path.join(root, 'runtime/electron/electron');
const env = {
  ...process.env, ELECTRON_RUN_AS_NODE: '1', DSH_PET_ELECTRON_PATH: binary,
  DAFEIYU_DATA_DIR: data, DAFEIYU_HEADLESS: '0', DAFEIYU_AUTOWHISPER: '0',
  XDG_CONFIG_HOME: path.join(scratch, 'profile'),
  DSH_PET_SMOKE: '1', DAFEIYU_CAPTURE_ONLY: '1', DSH_PET_SMOKE_AFTER_MS: '4500',
  DAFEIYU_UPSTREAM_TEST: '1',
  DSH_PET_SMOKE_OUT: path.join(scratch, 'pet.png'),
};
let wm;
let host;
let port;
const results = [];

/** 等待窗口管理器就绪，避免无 WM 时焦点和窗口尺寸行为失真。 */
async function waitWm() {
  for (let i = 0; i < 60; i += 1) {
    try {
      if (execFileSync('xprop', ['-root', '_NET_SUPPORTING_WM_CHECK'], { encoding: 'utf8', timeout: 1000 }).includes('window id')) return;
    } catch {}
    await new Promise(resolve => setTimeout(resolve, 100));
  }
  throw new Error('Mutter 未启动');
}

/** 等待本次进程写出的完整 JSON，文件尚未落盘时短暂重试。 */
async function waitJson(file) {
  const deadline = Date.now() + 30000;
  while (Date.now() < deadline) {
    try { return JSON.parse(await readFile(file, 'utf8')); } catch {}
    if (host?.exitCode !== null) throw new Error(`后台提前退出：${host?.exitCode}`);
    await new Promise(resolve => setTimeout(resolve, 100));
  }
  throw new Error(`等待测试结果超时：${file}`);
}

/** 设置和问答各用一个真实进程，页面完成加载后运行全套 UI 检查并自行退出。 */
async function checkWindow(kind, url) {
  const windowEnv = { ...env, DAFEIYU_UI_ENTRY: kind, DAFEIYU_UI_OUTPUT: path.join(scratch, kind) };
  delete windowEnv.ELECTRON_RUN_AS_NODE;
  const child = spawn(binary, [path.join(root, 'desktop/window-smoke.cjs'), url, '--password-store=basic'], {
    env: windowEnv, stdio: 'ignore',
  });
  const timer = setTimeout(() => child.kill(), 25000);
  try {
    const [code] = await once(child, 'exit');
    assert.equal(code, 0, `${kind} 窗口检查失败，请查看 ${scratch}`);
    const report = JSON.parse(await readFile(path.join(scratch, kind + '.json'), 'utf8'));
    results.push({ name: kind, ok: true, ...report });
  } finally { clearTimeout(timer); }
}

try {
  wm = spawn('mutter', ['--x11', '--replace', '--sm-disable'], {
    stdio: 'ignore', env: { ...process.env, LIBGL_ALWAYS_SOFTWARE: '1' },
  });
  await waitWm();
  host = spawn(binary, [path.join(root, 'lib/desktop.js')], { env, stdio: ['ignore', 'pipe', 'pipe'] });
  host.stdout.on('data', chunk => void appendFile(path.join(scratch, 'host.log'), chunk));
  host.stderr.on('data', chunk => void appendFile(path.join(scratch, 'host.log'), chunk));
  host.on('error', error => void writeFile(path.join(scratch, 'host.error.txt'), error.stack));
  const instance = await waitJson(path.join(data, 'instance.json'));
  port = instance.port;
  const baseUrl = `http://127.0.0.1:${port}`;
  const health = await fetch(baseUrl + '/health').then(response => response.json());
  assert.equal(health.actions, 106);
  assert.deepEqual(health.initializationFailures, []);
  const pet = await waitJson(path.join(scratch, 'pet.png.json'));
  assert.equal(pet.hasBridge, true);
  assert.equal(pet.sprites, 1);
  assert.equal(pet.errorVisible, false);
  assert.ok(pet.videos.some(video => video.readyState >= 2 && video.width > 0 && video.time > 0 && !video.error));
  results.push({ name: 'pet', ok: true, ...pet });
  await checkWindow('settings', baseUrl + '/desktop');
  await checkWindow('assistant', baseUrl + '/desktop/assistant');
  const app = await fetch(baseUrl + '/desktop/app-settings').then(response => response.json());
  assert.equal(app.shortcutStatus.registered, true, app.shortcutStatus.error);
  results.push({ name: 'globalShortcut', ok: true });
} catch (error) {
  results.push({ name: 'Linux 图形窗口', ok: false, error: error.stack });
} finally {
  if (port && host?.exitCode === null) {
    const exited = once(host, 'exit');
    const timer = setTimeout(() => host.kill(), 7000);
    try {
      await fetch(`http://127.0.0.1:${port}/shutdown`, { method: 'POST', signal: AbortSignal.timeout(2500) });
      const [code] = await exited;
      results.push({ name: 'shutdown', ok: code === 0 });
    } finally { clearTimeout(timer); }
  } else if (host?.exitCode === null) host.kill();
  wm?.kill('SIGTERM');
}
const passed = results.every(result => result.ok);
const report = path.join(scratch, 'result.json');
await writeFile(report, JSON.stringify({ passed, results }, null, 2));
console.log(JSON.stringify({ passed, report, results }, null, 2));
process.exitCode = passed ? 0 : 1;
