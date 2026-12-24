/** 大肥鱼独立桌面入口：复用原项目的动画、物理、气泡、配置与桌面进程。 */
import { EventEmitter } from 'node:events';
import { createServer } from 'node:http';
import { spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { chmodSync, existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { readFile, readdir, unlink } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createAutostart } from './autostart.mjs';
import { desktopDataDir, electronRelativePath } from './platform.mjs';
import { sendAssistantResponse } from './assistant-response.mjs';
import { apply } from '../src/host/index.ts';
import { readAllConfig } from '../src/host/config.ts';
import { createStandaloneContext, createStandaloneLogger } from '../src/standalone/context.ts';
import { createRequestListener } from '../src/standalone/server.ts';
import {
  assistantMessages,
  createApiLlm,
  deleteAiProvider,
  fetchApiModels,
  normalizeAiStore,
  providerPreviewSettings,
  publicAiSettings,
  selectAiProvider,
  upsertAiProvider,
} from './api-llm.mjs';
import {
  DEFAULT_APP_SETTINGS,
  normalizeAppSettings,
} from './app-settings.mjs';
import {
  clearAssistantHistory,
  deleteAssistantHistorySession,
  isValidSessionId,
  readAssistantHistory,
  recordAssistantHistoryTurn,
  trimAssistantHistory,
} from './assistant-history.mjs';

const ROOT = path.resolve(fileURLToPath(new URL('..', import.meta.url)));
const VERSION = JSON.parse(readFileSync(path.join(ROOT, 'package.json'), 'utf8')).version;
const DATA = desktopDataDir();
// 打包后的宿主直接复用自身 Electron；源码启动仍使用项目内的独立运行时。
const PACKAGED_ELECTRON = Boolean(process.versions.electron && process.env.ELECTRON_RUN_AS_NODE !== '1');
process.env.DSH_PET_ELECTRON_PATH ||= PACKAGED_ELECTRON
  ? process.execPath
  : path.join(ROOT, 'runtime/electron', electronRelativePath());
process.env.DSH_HOME = DATA;
process.env.DAFEIYU_DESKTOP = '1';
const USER = path.join(DATA, 'dsh-pet');
const INSTANCE = path.join(DATA, 'instance.json');
const AI_SETTINGS = path.join(DATA, 'ai-settings.json');
const APP_SETTINGS = path.join(DATA, 'preferences.json');
const ASSISTANT_HISTORY = path.join(DATA, 'assistant-history.json');
const autostart = createAutostart({ root: ROOT, packaged: PACKAGED_ELECTRON, execPath: process.execPath });

/** 快捷问答四种模式的系统提示词（预设参考 cherry-studio 快捷助手的翻译/总结/解释）。 */
const ASSISTANT_PROMPTS = {
  ask: '你是桌面快捷问答助手，请直接、准确地回答用户的问题，保持简洁。',
  translate: '你是翻译助手：把用户提供的文本翻译成中文；若原文本身是中文，则翻译成英文。只输出译文，不附加说明。',
  summary: '你是总结助手：用简洁的中文分点总结用户提供的文本，保留关键信息，不添加原文没有的内容。',
  explain: '你是解释助手：用通俗易懂的中文解释用户提供的概念或文本，必要时举例说明。',
  pet: '你是大肥鱼，是主人桌面上的Q版蓝发小女仆。自然、温柔、俏皮地回复主人。',
};
const PET_MEMORY_FILE = path.join(USER, 'memory.json');

/** 读取桌宠聊天记忆（兼容 Electron 双层 { main: { dafeiyu: { messages } } } 及旧扁平格式）。 */
function readPetMemory(petId = 'dafeiyu') {
  try {
    const parsed = JSON.parse(readFileSync(PET_MEMORY_FILE, 'utf8'));
    if (Array.isArray(parsed?.main?.[petId]?.messages)) return parsed.main[petId].messages;
    if (Array.isArray(parsed?.[petId])) return parsed[petId];
    if (Array.isArray(parsed)) return parsed;
    return [];
  } catch {
    return [];
  }
}

/** 原子追加一轮桌宠对话记忆（保持与 src/host/index.ts 相同的双层结构）。 */
function appendPetMemoryRound(petId, userText, assistantText) {
  let root = {};
  try {
    const parsed = JSON.parse(readFileSync(PET_MEMORY_FILE, 'utf8'));
    if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) root = parsed;
  } catch {}
  const list = readPetMemory(petId).slice();
  const ts = Date.now();
  list.push({ role: 'user', content: userText, ts }, { role: 'assistant', content: assistantText, ts });
  if (!root.main || typeof root.main !== 'object' || Array.isArray(root.main)) root.main = {};
  if (!root.main[petId] || typeof root.main[petId] !== 'object' || Array.isArray(root.main[petId])) root.main[petId] = {};
  root.main[petId].messages = list;
  delete root[petId];
  mkdirSync(USER, { recursive: true });
  const temp = PET_MEMORY_FILE + '.tmp';
  writeFileSync(temp, JSON.stringify(root, null, 2) + '\n', { mode: 0o600 });
  renameSync(temp, PET_MEMORY_FILE);
}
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

/** 读取用户多供应商配置仓库；文件损坏时回退默认值，密钥始终只留在本机。 */
function readAiStore() {
  try {
    return normalizeAiStore(JSON.parse(readFileSync(AI_SETTINGS, 'utf8')));
  } catch {
    return normalizeAiStore({});
  }
}

function readAiSettings() {
  return readAiStore();
}

/** 原子保存多供应商仓库，并把文件权限收紧到仅当前用户可读写。 */
function writeAiStore(store) {
  const normalized = normalizeAiStore(store);
  const temporary = AI_SETTINGS + '.tmp';
  writeFileSync(temporary, JSON.stringify(normalized, null, 2) + '\n', { mode: 0o600 });
  chmodSync(temporary, 0o600);
  renameSync(temporary, AI_SETTINGS);
  return normalized;
}

function writeAiSettings(input, options) {
  return writeAiStore(upsertAiProvider(readAiStore(), input, options));
}

/** 读取桌面设置；旧版 preferences.json 中的未知字段会继续保留。 */
function readAppSettings() {
  try {
    return normalizeAppSettings(JSON.parse(readFileSync(APP_SETTINGS, 'utf8')));
  } catch {
    // 设置文件损坏时保留现有登录自启项，避免一次解析失败就把开机自启悄悄删掉。
    return {
      ...DEFAULT_APP_SETTINGS,
      autostartEnabled: autostart.isEnabled(),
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

/** 启动软件并将用户自建模型服务接回原播放器。 */
async function main() {
  prepareConfig();
  const assets = (await readdir(path.join(ROOT, 'assets/webm'))).filter(name => name.endsWith('.webm'));
  if (process.argv.includes('--check')) {
    console.log(JSON.stringify({ name: '大肥鱼', actions: assets.length, config: paths.userFile, electron: process.env.DSH_PET_ELECTRON_PATH || null }));
    // Electron 正常主进程不会因 async main 返回而自动退出，检查模式必须显式结束。
    if (PACKAGED_ELECTRON) process.exit(0);
    return;
  }
  // 桌面模式启动前明确检查随包运行时，避免后台静默下载到另一目录。
  if (process.env.DAFEIYU_HEADLESS !== '1' && !existsSync(process.env.DSH_PET_ELECTRON_PATH)) {
    throw new Error('未找到 Electron 运行时，请先执行 npm run setup');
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
  let assistantProcess;
  let closing = false;
  let server;
  let appSettings = readAppSettings();
  let assistantSession = { id: null, mode: 'ask', turns: [] };
  const helperToken = randomBytes(24).toString('hex');
  process.env.DAFEIYU_HELPER_TOKEN = helperToken;
  let shortcutControl = null;
  let shortcutState = { activeShortcut: '', registered: false, error: '' };
  let updatingAppSettings = false;

  /** 只连接持有启动令牌的本机 Helper；控制地址与令牌不返回给页面。 */
  async function applyAssistantShortcut(shortcut) {
    if (!shortcutControl) throw new Error('全局快捷键服务尚未就绪，请稍后重试');
    const response = await fetch(`http://127.0.0.1:${shortcutControl.port}/assistant-shortcut`, {
      method: 'POST', headers: { authorization: `Bearer ${helperToken}`, 'content-type': 'application/json' },
      body: JSON.stringify({ shortcut }), signal: AbortSignal.timeout(2500),
    });
    const result = await response.json();
    if (!response.ok) throw new Error(result.error || '无法更新全局快捷键');
    shortcutState = { activeShortcut: result.activeShortcut, registered: result.registered === true, error: result.error || '' };
    return result;
  }

  /** Helper 重载或退出期间不把旧的注册状态误报为可用。 */
  function assistantShortcutStatus() {
    if (shortcutControl) {
      try { process.kill(shortcutControl.pid, 0);return shortcutState; } catch {}
    }
    return { activeShortcut: '', registered: false, error: appSettings.assistantShortcut ? '等待桌宠后台注册快捷键' : '' };
  }

  try { autostart.apply(appSettings.autostartEnabled); }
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

  /** 快捷问答使用独立进程，在鼠标所在屏幕中央唤起可拖动、可缩放的小窗。 */
  function openAssistant(mode) {
    if (process.env.DAFEIYU_HEADLESS === '1') return;
    const validMode = typeof mode === 'string' && Object.hasOwn(ASSISTANT_PROMPTS, mode) ? mode : '';
    // 已有窗口时通过进程消息恢复并聚焦（与设置窗口同一复用语义）。
    if (assistantProcess?.connected && assistantProcess.exitCode === null) {
      const payload = validMode ? { type: 'focus-assistant', mode: validMode } : 'focus-assistant';
      assistantProcess.send(payload, error => { if (error) logger.error(`问答助手无法聚焦：${error.message}`); });
      return;
    }
    const env = { ...process.env };
    delete env.ELECTRON_RUN_AS_NODE;
    const assistantUrl = `http://127.0.0.1:${port}/desktop/assistant${validMode ? `?mode=${validMode}` : ''}`;
    const child = spawn(process.env.DSH_PET_ELECTRON_PATH, [path.join(ROOT, 'desktop/assistant-window.cjs'), assistantUrl], { env, stdio: ['ignore', 'ignore', 'ignore', 'ipc'] });
    assistantProcess = child;
    child.on('error', error => logger.error(`问答助手窗口无法启动：${error.message}`));
    child.on('exit', () => { if (assistantProcess === child) assistantProcess = null; });
  }

  /** 关闭定时器、独立窗口与服务，清理本实例的运行记录。 */
  async function shutdown() {
    if (closing) return;
    closing = true;
    settingsProcess?.kill();
    assistantProcess?.kill();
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
      version: VERSION,
      port,
      actions: assets.length,
      ai: { ...llm.status, ...ai },
      app: {
        ...appSettings,
        autostartAvailable: autostart.available,
        autostartEnabled: autostart.isEnabled(),
        shortcutStatus: assistantShortcutStatus(),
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
      } else if (url.pathname === '/desktop/event-stream.js' && req.method === 'GET') {
        // 浏览器与模型适配器共用同一个事件解析器。
        res.writeHead(200, { 'content-type': 'text/javascript; charset=utf-8', 'cache-control': 'no-cache' });
        res.end(await readFile(path.join(ROOT, 'desktop/event-stream.cjs')));
      } else if (url.pathname === '/desktop/shortcut-capture.js' && req.method === 'GET') {
        // 设置页用同一份按键映射逻辑，避免浏览器显示与 Electron 规范不一致。
        res.writeHead(200, { 'content-type': 'text/javascript; charset=utf-8', 'cache-control': 'no-cache' });
        res.end(await readFile(path.join(ROOT, 'desktop/shortcut-capture.mjs')));
      } else if (url.pathname.startsWith('/desktop/markdown/') && req.method === 'GET') {
        // 只提供已打包的渲染器、样式和 KaTeX 字体，禁止任意路径读取。
        const file = url.pathname.slice('/desktop/markdown/'.length);
        if (!/^(assistant-markdown\.(js|css)|markdown-fonts\/KaTeX_[\w.-]+\.(woff2?|ttf))$/.test(file)) {
          json(res, 404, { error: '没有此排版资源' });return;
        }
        const contents = await readFile(path.join(ROOT, 'lib', file));
        const mime = { '.js': 'text/javascript; charset=utf-8', '.css': 'text/css; charset=utf-8', '.woff2': 'font/woff2', '.woff': 'font/woff', '.ttf': 'font/ttf' };
        res.writeHead(200, { 'content-type': mime[path.extname(file)], 'cache-control': 'no-cache' });
        res.end(contents);
      } else if (url.pathname === '/desktop/pet-weights.js' && req.method === 'GET') {
        res.writeHead(200, { 'content-type': 'text/javascript; charset=utf-8', 'cache-control': 'no-cache' });
        res.end(await readFile(path.join(ROOT, 'lib/pet-weights.js')));
      } else if (url.pathname === '/desktop/status' && req.method === 'GET') {
        json(res, 200, status());
      } else if (url.pathname === '/desktop/actions' && req.method === 'GET') {
        json(res, 200, assets.map(file => file.slice(0, -5)).sort((a, b) => a.localeCompare(b, 'zh-CN')));
      } else if (url.pathname === '/desktop/icon.png' && req.method === 'GET') {
        res.writeHead(200, { 'content-type': 'image/png', 'cache-control': 'public, max-age=3600' });
        res.end(await readFile(path.join(ROOT, 'assets/logo.png')));
      } else if (url.pathname === '/desktop/ai' && req.method === 'GET') {
        json(res, 200, publicAiSettings(readAiStore()));
      } else if (url.pathname === '/desktop/ai/providers/select' && req.method === 'POST') {
        const input = await body(req);
        const store = writeAiStore(selectAiProvider(readAiStore(), input.providerId));
        json(res, 200, publicAiSettings(store));
      } else if (url.pathname === '/desktop/ai/providers/delete' && req.method === 'POST') {
        const input = await body(req);
        const store = writeAiStore(deleteAiProvider(readAiStore(), input.providerId));
        json(res, 200, publicAiSettings(store));
      } else if (url.pathname === '/desktop/ai/models' && ['GET', 'POST'].includes(req.method)) {
        // GET 使用已保存接口（可传 ?providerId）；POST 只预览表单配置，不保存模型或密钥。
        const store = readAiStore();
        let settings;
        let providerId = store.activeProviderId;
        if (req.method === 'POST') {
          const input = await body(req);
          settings = providerPreviewSettings(store, input);
          if (typeof input.providerId === 'string' && input.providerId.trim()) providerId = input.providerId.trim();
        } else {
          const pid = url.searchParams.get('providerId')?.trim();
          const target = pid ? store.providers.find(p => p.id === pid) : store;
          if (!target) { json(res, 404, { error: '找不到指定的供应商配置' }); return; }
          settings = target;
          if (pid) providerId = pid;
        }
        const controller = new AbortController();
        const cancel = () => controller.abort();
        res.once('close', cancel);
        try {
          const models = await fetchApiModels(settings, { signal: controller.signal });
          json(res, 200, { models, baseUrl: settings.baseUrl, providerId });
        } catch (error) {
          if (!res.destroyed) json(res, 400, { error: error.message });
        } finally { res.off('close', cancel); }
      } else if (url.pathname === '/desktop/ai/model' && req.method === 'POST') {
        // 只改模型（可选同时切换供应商）；旧接口的迟到选择不能覆盖用户刚保存的新接口。
        const input = await body(req);
        const store = readAiStore();
        const pid = typeof input.providerId === 'string' && input.providerId.trim() ? input.providerId.trim() : store.activeProviderId;
        const target = store.providers.find(p => p.id === pid);
        if (!target || input.baseUrl !== target.baseUrl) { json(res, 409, { error: '接口配置已变化，请重新获取模型列表' }); return; }
        if (typeof input.model !== 'string' || !input.model.trim()) { json(res, 400, { error: '请选择或输入模型 ID' }); return; }
        const updated = writeAiSettings({ providerId: target.id, model: input.model, activate: true });
        json(res, 200, publicAiSettings(updated));
      } else if (url.pathname === '/desktop/ai' && req.method === 'POST') {
        const input = await body(req);
        const updated = writeAiSettings(input, { requireModel: input.clearApiKey !== true });
        json(res, 200, publicAiSettings(updated));
      } else if (url.pathname === '/desktop/ai/test' && req.method === 'POST') {
        const input = await body(req);
        const settings = providerPreviewSettings(readAiStore(), input);
        if (!settings.model) { json(res, 400, { error: '请填写模型名称' }); return; }
        json(res, 200, await llm.test(settings));
      } else if (url.pathname === '/desktop/app-settings' && req.method === 'GET') {
        json(res, 200, status().app);
      } else if (url.pathname === '/desktop/shortcut/connect' && req.method === 'POST') {
        if (req.headers.authorization !== `Bearer ${helperToken}`) { json(res, 403, { error: '不允许注册后台控制通道' });return; }
        const input = await body(req);
        if (!Number.isInteger(input.port) || input.port < 1 || input.port > 65535 || !Number.isInteger(input.pid) || input.pid < 1) throw new Error('后台控制通道无效');
        if (updatingAppSettings) { json(res, 503, { error: '正在更新快捷键，请稍后连接' });return; }
        updatingAppSettings = true;
        try {
          shortcutControl = { port: input.port, pid: input.pid };
          const result = await applyAssistantShortcut(appSettings.assistantShortcut);
          json(res, 200, result);
        } finally { updatingAppSettings = false; }
      } else if (url.pathname === '/desktop/app-settings' && req.method === 'POST') {
        const input = await body(req);
        if (updatingAppSettings) { json(res, 409, { error: '应用设置正在更新，请稍后重试' });return; }
        const next = normalizeAppSettings(input, appSettings);
        updatingAppSettings = true;
        let applied = false;
        try {
          if (Object.hasOwn(input, 'assistantShortcut')) {
            const result = await applyAssistantShortcut(next.assistantShortcut);
            if (!result.ok) { json(res, 409, { error: result.error, activeShortcut: result.activeShortcut });return; }
            applied = true;
          }
          const previousAutostart = autostart.isEnabled();
          const changingAutostart = Object.hasOwn(input, 'autostartEnabled');
          try {
            // 系统登录项成功应用后再保存设置；失败时保留原配置和快捷键。
            if (changingAutostart) autostart.apply(next.autostartEnabled);
            const prevHistoryLimit = appSettings.assistantHistoryLimit;
            appSettings = writeAppSettings(next);
            if (appSettings.assistantHistoryLimit !== prevHistoryLimit) {
              trimAssistantHistory(ASSISTANT_HISTORY, appSettings.assistantHistoryLimit);
            }
          } catch (error) {
            if (changingAutostart && autostart.isEnabled() !== previousAutostart) {
              try { autostart.apply(previousAutostart); }
              catch (rollback) { logger.warn(`恢复登录自启设置失败：${rollback.message}`); }
            }
            if (applied) await applyAssistantShortcut(appSettings.assistantShortcut);
            throw error;
          }
          json(res, 200, status().app);
        } finally { updatingAppSettings = false; }
      } else if (url.pathname === '/desktop/open-settings' && req.method === 'POST') {
        openSettings(); json(res, 200, { ok: true });
      } else if (url.pathname === '/desktop/assistant' && req.method === 'GET') {
        // 快捷问答助手页面（本机同源页面，与设置页同一服务方式）
        res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
        res.end(await readFile(path.join(ROOT, 'desktop/assistant.html')));
      } else if (url.pathname === '/desktop/open-assistant' && req.method === 'POST') {
        let reqMode;
        try { const input = await body(req); reqMode = input?.mode; } catch {}
        openAssistant(reqMode); json(res, 200, { ok: true });
      } else if (url.pathname === '/desktop/assistant/session' && req.method === 'GET') {
        json(res, 200, assistantSession);
      } else if (url.pathname === '/desktop/assistant/session/clear' && req.method === 'POST') {
        assistantSession = { id: null, mode: assistantSession.mode, turns: [] };
        json(res, 200, { ok: true });
      } else if (url.pathname === '/desktop/assistant/history' && req.method === 'GET') {
        const limit = appSettings.assistantHistoryLimit;
        const store = readAssistantHistory(ASSISTANT_HISTORY, limit);
        json(res, 200, { limit, sessions: store.sessions });
      } else if (url.pathname === '/desktop/assistant/history/select' && req.method === 'POST') {
        const input = await body(req);
        const id = typeof input.id === 'string' ? input.id.trim() : '';
        if (!isValidSessionId(id)) { json(res, 400, { error: '历史会话 ID 无效' }); return; }
        const store = readAssistantHistory(ASSISTANT_HISTORY, appSettings.assistantHistoryLimit);
        const found = store.sessions.find(s => s.id === id);
        if (!found) { json(res, 404, { error: '找不到指定的历史对话' }); return; }
        assistantSession = {
          id: found.id,
          mode: found.mode,
          turns: found.turns.map(t => ({ question: t.question, model: t.model, mode: t.mode, status: 'done', answer: t.answer })),
        };
        json(res, 200, { session: found });
      } else if (url.pathname === '/desktop/assistant/history/delete' && req.method === 'POST') {
        const input = await body(req);
        const id = typeof input.id === 'string' ? input.id.trim() : '';
        if (!isValidSessionId(id)) { json(res, 400, { error: '历史会话 ID 无效' }); return; }
        const limit = appSettings.assistantHistoryLimit;
        const store = deleteAssistantHistorySession(ASSISTANT_HISTORY, id, limit);
        if (assistantSession.id === id) assistantSession.id = null;
        json(res, 200, { limit, sessions: store.sessions });
      } else if (url.pathname === '/desktop/assistant/history/clear' && req.method === 'POST') {
        clearAssistantHistory(ASSISTANT_HISTORY);
        assistantSession.id = null;
        json(res, 200, { limit: appSettings.assistantHistoryLimit, sessions: [] });
      } else if (url.pathname === '/desktop/assistant/ask' && req.method === 'POST') {
        const input = await body(req);
        const text = typeof input.text === 'string' ? input.text.trim().slice(0, 8000) : '';
        // 模式白名单校验（Object.hasOwn 防 constructor 这类原型键）：未知值回落到普通问答
        const mode = typeof input.mode === 'string' && Object.hasOwn(ASSISTANT_PROMPTS, input.mode) ? input.mode : 'ask';
        if (!text) { json(res, 400, { error: '请输入内容后再提问' }); return; }
        const petCfg = readAllConfig(paths).main;
        const messages = mode === 'pet'
          ? (() => {
            const rounds = Number.isInteger(petCfg.chatMemoryRounds) && petCfg.chatMemoryRounds >= 0 ? petCfg.chatMemoryRounds : 5;
            const mem = rounds > 0 ? readPetMemory('dafeiyu').slice(-rounds * 2) : [];
            const valid = mem.filter(m => m && (m.role === 'user' || m.role === 'assistant') && typeof m.content === 'string' && m.content.trim());
            return [...valid.map(m => ({ role: m.role, content: m.content })), { role: 'user', content: text }];
          })()
          : assistantMessages(input.history, text);
        const currentModel = readAiSettings().model;
        if (!currentModel) { json(res, 400, { error: '请先在桌宠设置中配置 AI 模型' }); return; }
        const requestedSessionId = typeof input.sessionId === 'string' && isValidSessionId(input.sessionId.trim()) ? input.sessionId.trim() : null;
        // 提示模型使用可渲染的 Markdown，避免公式和代码被包成普通文字。
        const system = mode === 'pet'
          ? `${petCfg.whisperPrompt || ASSISTANT_PROMPTS.pet}\n当前在与主人进行有记忆对话，回复自然简洁。`
          : ASSISTANT_PROMPTS[mode] + '\n请使用 Markdown 排版；数学公式用 $...$ 或 $$...$$，代码使用注明语言的围栏代码块。不要把整条回答包进一个代码块。';
        await sendAssistantResponse(req, res, llm, {
          system,
          messages,
          stream: input.stream === true,
          onComplete: async reply => {
            if (mode === 'pet') {
              try { appendPetMemoryRound('dafeiyu', text, reply); } catch (e) { logger.warn(`写入桌宠记忆失败：${e.message}`); }
              try {
                await fetch(`http://127.0.0.1:${port}/dsh-pet-7340/broadcast?pet=dafeiyu`, {
                  method: 'POST', headers: { 'content-type': 'application/json' },
                  body: JSON.stringify({ text: reply }), signal: AbortSignal.timeout(1500),
                });
              } catch {}
            }
            const sid = recordAssistantHistoryTurn(ASSISTANT_HISTORY, appSettings.assistantHistoryLimit, {
              sessionId: requestedSessionId || assistantSession.id,
              mode,
              model: currentModel,
              question: text,
              answer: reply,
            });
            assistantSession.id = sid;
            assistantSession.mode = mode;
            assistantSession.turns.push({ question: text, model: currentModel, mode, status: 'done', answer: reply });
            if (assistantSession.turns.length > 50) assistantSession.turns.splice(0, assistantSession.turns.length - 50);
            return { sessionId: sid };
          },
        });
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
