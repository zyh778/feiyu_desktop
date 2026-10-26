/** 大肥鱼独立桌面入口：复用原项目的动画、物理、气泡、配置与桌面进程。 */
import { EventEmitter } from 'node:events';
import { createServer } from 'node:http';
import { spawn } from 'node:child_process';
import { chmodSync, existsSync, mkdirSync, readFileSync, renameSync, unlinkSync, writeFileSync } from 'node:fs';
import { readFile, readdir, unlink } from 'node:fs/promises';
import { homedir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { apply } from '../src/host/index.ts';
import { readAllConfig } from '../src/host/config.ts';
import { createStandaloneContext, createStandaloneLogger } from '../src/standalone/context.ts';
import { createRequestListener } from '../src/standalone/server.ts';
import { createApiLlm, normalizeAiSettings, publicAiSettings } from './api-llm.mjs';
import {
  autostartDesktopEntry,
  DEFAULT_APP_SETTINGS,
  normalizeAppSettings,
} from './app-settings.mjs';

const ROOT = path.resolve(fileURLToPath(new URL('..', import.meta.url)));
const DATA = process.env.DAFEIYU_DATA_DIR || path.join(process.env.XDG_DATA_HOME || path.join(homedir(), '.local/share'), 'dafeiyu');
process.env.DSH_HOME = DATA;
process.env.DAFEIYU_DESKTOP = '1';
const USER = path.join(DATA, 'dsh-pet');
const INSTANCE = path.join(DATA, 'instance.json');
const AI_SETTINGS = path.join(DATA, 'ai-settings.json');
const APP_SETTINGS = path.join(DATA, 'preferences.json');
const AUTOSTART_FILE = path.join(process.env.XDG_CONFIG_HOME || path.join(homedir(), '.config'), 'autostart', 'dafeiyu.desktop');
const paths = { defaultFile: path.join(ROOT, 'assets/config.jsonc'), userFile: path.join(USER, 'main-config.jsonc'), petDir: path.join(USER, 'pet') };

/** 统一发送本机软件接口响应。 */
function json(res, status, value) {
  res.writeHead(status, { 'content-type': 'application/json; charset=utf-8', 'cache-control': 'no-store' });
  res.end(JSON.stringify(value));
}

/** 读取小型 JSON 请求；异常输入不会进入原配置或命令流程。 */
async function body(req) {
  let text = '';
  for await (const chunk of req) {
    text += chunk;
    if (Buffer.byteLength(text) > 65536) throw new Error('请求内容过大');
  }
  return JSON.parse(text || '{}');
}

/** 首次创建独立配置，保留原项目完整动画池。 */
function prepareConfig() {
  mkdirSync(USER, { recursive: true });
  mkdirSync(paths.petDir, { recursive: true });
  if (!existsSync(paths.userFile)) {
    const config = readAllConfig(paths).main;
    config.pets = [{ ...config.pets[0], id: 'dafeiyu', name: '大肥鱼', display: 'desktop', balanceEnabled: false, whisperEnabled: process.env.DAFEIYU_AUTOWHISPER !== '0', workStatusEnabled: false, position: { corner: 'bottom-right', marginX: 24, marginY: 36 } }];
    config.notificationsEnabled = false;
    config.whisperPrompt = '你叫大肥鱼，是主人桌面上的原版蓝发鲸鱼小女仆。自然、温柔、俏皮地用中文说一句日常碎碎念，20字以内。不要解释自己，不提AI，不编造主人的工作成果。';
    writeFileSync(paths.userFile, JSON.stringify(config, null, 2) + '\n');
  }
}

/** 读取用户自建接口设置；文件损坏时回退默认值，密钥始终只留在本机。 */
function readAiSettings() {
  try {
    return normalizeAiSettings(JSON.parse(readFileSync(AI_SETTINGS, 'utf8')));
  } catch {
    return { ...normalizeAiSettings({}), apiKey: '' };
  }
}

/** 原子保存接口设置，并把文件权限收紧到仅当前用户可读写。 */
function writeAiSettings(input) {
  const settings = normalizeAiSettings(input, readAiSettings());
  const temporary = AI_SETTINGS + '.tmp';
  writeFileSync(temporary, JSON.stringify(settings, null, 2) + '\n', { mode: 0o600 });
  chmodSync(temporary, 0o600);
  renameSync(temporary, AI_SETTINGS);
  return settings;
}

/** 读取桌面设置；旧版 preferences.json 中的未知字段会继续保留。 */
function readAppSettings() {
  try {
    return normalizeAppSettings(JSON.parse(readFileSync(APP_SETTINGS, 'utf8')));
  } catch {
    // 设置文件损坏时保留现有登录自启项，避免一次解析失败就把开机自启悄悄删掉。
    return {
      ...DEFAULT_APP_SETTINGS,
      autostartEnabled: process.platform === 'linux' && existsSync(AUTOSTART_FILE),
    };
  }
}

/** 原子保存桌面设置，同时保留旧字段。 */
function writeAppSettings(input) {
  let stored = {};
  try { stored = JSON.parse(readFileSync(APP_SETTINGS, 'utf8')); } catch {}
  const settings = normalizeAppSettings(input, stored);
  const temporary = APP_SETTINGS + '.tmp';
  writeFileSync(temporary, JSON.stringify({ ...stored, ...settings }, null, 2) + '\n', { mode: 0o600 });
  chmodSync(temporary, 0o600);
  renameSync(temporary, APP_SETTINGS);
  return settings;
}

/** 按设置创建或移除用户级 XDG 登录自启文件。 */
function applyAutostart(enabled) {
  if (process.platform !== 'linux') return false;
  if (!enabled) {
    if (existsSync(AUTOSTART_FILE)) {
      const current = readFileSync(AUTOSTART_FILE, 'utf8');
      if (current.includes('X-Dafeiyu-Autostart=true')) unlinkSync(AUTOSTART_FILE);
    }
    return false;
  }
  const executable = existsSync(path.join(homedir(), '.local/bin/dafeiyu'))
    ? path.join(homedir(), '.local/bin/dafeiyu')
    : path.join(ROOT, 'dafeiyu');
  mkdirSync(path.dirname(AUTOSTART_FILE), { recursive: true });
  writeFileSync(AUTOSTART_FILE, autostartDesktopEntry(executable), { mode: 0o644 });
  return true;
}

/** 启动软件并将用户自建模型服务接回原播放器。 */
async function main() {
  prepareConfig();
  const assets = (await readdir(path.join(ROOT, 'assets/webm'))).filter(name => name.endsWith('.webm'));
  if (process.argv.includes('--check')) {
    console.log(JSON.stringify({ name: '大肥鱼', actions: assets.length, config: paths.userFile, electron: process.env.DSH_PET_ELECTRON_PATH || null }));
    return;
  }
  // 多次点击应用图标时复用已经运行的实例。
  if (existsSync(INSTANCE)) {
    try {
      const previous = JSON.parse(readFileSync(INSTANCE, 'utf8'));
      const response = await fetch(`http://127.0.0.1:${previous.port}/health`, { signal: AbortSignal.timeout(800) });
      if ((await response.json()).name === 'dafeiyu-desktop') {
        await fetch(`http://127.0.0.1:${previous.port}/desktop/open-settings`, { method: 'POST' });
        console.log('大肥鱼已经在运行，已打开设置。');
        return;
      }
    } catch { /* 上次异常退出的记录可由新实例替换。 */ }
  }

  const logger = createStandaloneLogger();
  const routes = [];
  const bus = new EventEmitter();
  let port = 0;
  const context = createStandaloneContext({ port: () => port, routes, logger });
  context.ctx.on = (name, listener) => { bus.on(name, listener); return () => bus.off(name, listener); };
  context.ctx.connection.authenticatedUrl = () => `http://127.0.0.1:${port}/desktop`;
  const llm = createApiLlm({ loadSettings: readAiSettings });
  context.ctx.llm = llm;
  context.ctx.agentDefaultModel.currentSelection = () => ({
    provider: 'openai-compatible',
    model: readAiSettings().model || '未配置',
  });
  let settingsProcess;
  let closing = false;
  let server;
  let appSettings = readAppSettings();

  try { applyAutostart(appSettings.autostartEnabled); }
  catch (error) { logger.warn(`应用开机自启设置失败：${error.message}`); }

  /** 设置页单独使用普通窗口，保存配置重启宠物时不会关闭设置。 */
  function openSettings() {
    if (process.env.DAFEIYU_HEADLESS === '1') return;
    // 已有窗口时通过进程消息恢复并聚焦，不能只因进程还在就忽略菜单点击。
    if (settingsProcess?.connected && settingsProcess.exitCode === null) {
      settingsProcess.send('focus-settings', error => { if (error) logger.error(`设置窗口无法聚焦：${error.message}`); });
      return;
    }
    const env = { ...process.env };
    delete env.ELECTRON_RUN_AS_NODE;
    const child = spawn(process.env.DSH_PET_ELECTRON_PATH, [path.join(ROOT, 'desktop/settings-window.cjs'), `http://127.0.0.1:${port}/desktop`], { env, stdio: ['ignore', 'ignore', 'ignore', 'ipc'] });
    settingsProcess = child;
    child.on('error', error => logger.error(`设置窗口无法启动：${error.message}`));
    // 关闭后清除进程记录，下次点击能重新创建；旧进程退出不能覆盖新实例。
    child.on('exit', () => { if (settingsProcess === child) settingsProcess = null; });
  }

  /** 关闭定时器、独立窗口与服务，清理本实例的运行记录。 */
  async function shutdown() {
    if (closing) return;
    closing = true;
    settingsProcess?.kill();
    await context.dispose();
    server.closeAllConnections();
    await new Promise(resolve => server.close(resolve));
    await unlink(INSTANCE).catch(() => {});
    process.exit(0);
  }

  const status = () => {
    const ai = publicAiSettings(readAiSettings());
    return {
      name: 'dafeiyu-desktop',
      version: '1.3.1',
      port,
      actions: assets.length,
      ai: { ...llm.status, ...ai },
      app: {
        ...appSettings,
        autostartAvailable: process.platform === 'linux',
        autostartEnabled: process.platform === 'linux' && existsSync(AUTOSTART_FILE),
      },
      config: paths.userFile,
      initializationFailures: context.failures,
    };
  };
  const nativeHandler = createRequestListener({ routes, logger, status, onShutdown: () => void shutdown() });
  server = createServer(async (req, res) => {
    try {
      // 设置页仅使用同源本机接口；外部网页不能触发模型调用或修改软件配置。
      const origin = req.headers.origin;
      if (origin && origin !== `http://127.0.0.1:${port}`) { json(res, 403, { error: '只接受本软件的设置页请求' }); return; }
      const url = new URL(req.url, `http://127.0.0.1:${port}`);
      if (url.pathname === '/desktop' && req.method === 'GET') {
        res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
        res.end(await readFile(path.join(ROOT, 'desktop/settings.html')));
      } else if (url.pathname === '/desktop/status' && req.method === 'GET') {
        json(res, 200, status());
      } else if (url.pathname === '/desktop/actions' && req.method === 'GET') {
        json(res, 200, assets.map(file => file.slice(0, -5)).sort((a, b) => a.localeCompare(b, 'zh-CN')));
      } else if (url.pathname === '/desktop/icon.png' && req.method === 'GET') {
        res.writeHead(200, { 'content-type': 'image/png', 'cache-control': 'public, max-age=3600' });
        res.end(await readFile(path.join(ROOT, 'assets/logo.png')));
      } else if (url.pathname === '/desktop/ai' && req.method === 'GET') {
        json(res, 200, publicAiSettings(readAiSettings()));
      } else if (url.pathname === '/desktop/ai' && req.method === 'POST') {
        const input = await body(req);
        // 先验证再落盘，模型为空时不能吞掉用户原有配置。
        const normalized = normalizeAiSettings(input, readAiSettings());
        if (!normalized.model) { json(res, 400, { error: '请填写模型名称' }); return; }
        const settings = writeAiSettings(input);
        json(res, 200, publicAiSettings(settings));
      } else if (url.pathname === '/desktop/ai/test' && req.method === 'POST') {
        const input = await body(req);
        const settings = normalizeAiSettings(input, readAiSettings());
        if (!settings.model) { json(res, 400, { error: '请填写模型名称' }); return; }
        json(res, 200, await llm.test(settings));
      } else if (url.pathname === '/desktop/app-settings' && req.method === 'GET') {
        json(res, 200, status().app);
      } else if (url.pathname === '/desktop/app-settings' && req.method === 'POST') {
        const input = await body(req);
        appSettings = writeAppSettings(input);
        applyAutostart(appSettings.autostartEnabled);
        json(res, 200, status().app);
      } else if (url.pathname === '/desktop/open-settings' && req.method === 'POST') {
        openSettings(); json(res, 200, { ok: true });
      } else if (url.pathname === '/desktop/preferences' && req.method === 'POST') {
        const input = await body(req);
        if (!Number.isInteger(input.whisperSec) || input.whisperSec < 30 || input.whisperSec > 86400) {
          json(res, 400, { error: '碎碎念间隔必须是 30 至 86400 的整数秒' }); return;
        }
        const current = readAllConfig(paths).main;
        current.eventsRefreshSec = { ...current.eventsRefreshSec, whisper: input.whisperSec };
        writeFileSync(paths.userFile, JSON.stringify(current, null, 2) + '\n');
        json(res, 200, { whisperSec: input.whisperSec });
      } else {
        nativeHandler(req, res);
      }
    } catch (error) { json(res, 400, { error: error.message }); }
  });
  await new Promise((resolve, reject) => { server.once('error', reject); server.listen(0, '127.0.0.1', resolve); });
  port = server.address().port;
  writeFileSync(INSTANCE, JSON.stringify({ port, pid: process.pid }) + '\n');
  apply(context.ctx);
  for (const signal of ['SIGINT', 'SIGTERM']) process.on(signal, () => void shutdown());
  console.log(`大肥鱼已启动：${assets.length} 段原版动画；设置 http://127.0.0.1:${port}/desktop`);
  if (process.argv.includes('--settings')) openSettings();
}

main().catch(error => { console.error(`大肥鱼启动失败：${error.stack || error.message}`); process.exit(1); });
