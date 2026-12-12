/** 在隔离桌面中用真实鼠标和真实 preload 验证快捷问答，不调用用户模型。 */
const { app, BrowserWindow, nativeTheme, screen } = require('electron');
const assert = require('node:assert/strict');
const { createServer } = require('node:http');
const { execFileSync, spawn } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { nativeWindowId } = require('../runtime/electron-helper/x11-taskbar.js');
const { normalizeAssistantShortcut } = require('./assistant-shortcut.cjs');

if (!process.env.DISPLAY || process.env.DISPLAY === ':1') throw new Error('请通过 npm run test:assistant 启动隔离显示');
const scratch = fs.mkdtempSync(path.join(os.tmpdir(), 'dafeiyu-assistant-test-'));
app.setPath('appData', scratch);
app.setPath('userData', path.join(scratch, 'driver'));
const results = [];
const requests = [];
const replyText = '## 测试回答\n\n**重点**与 `**原样代码**`\n\n1. 第一项\n2. 第二项\n\n```js\nconst value = "<safe>";\n```\n\n<img src=x onerror=alert(1)>';
let assistant, other, settingsWindow, wm;
let selectedModel = 'Test Model';
let modelsUnavailable = false;
let modelsReads = 0;
let settingsOpenRequests = 0;
let savedShortcut = 'Control+Alt+Space';
/** 模拟后台对设置表单的确认；真正的系统注册另由完整交互回归覆盖。 */
const publicApp = () => ({ autostartEnabled: false, autostartAvailable: true, assistantShortcut: savedShortcut,
  shortcutStatus: { registered: Boolean(savedShortcut), activeShortcut: savedShortcut, error: '' } });
const modelCatalog = [{ id: 'model-b', name: 'Model B' }, { id: 'Test Model', name: 'Test Model' }];
/** 两个页面共享同一个已保存模型，用来验证真实选择操作与跨窗口同步。 */
const publicAi = () => ({ baseUrl: 'https://models.test/v1', model: selectedModel, configured: true, hasApiKey: true });
/** 等待真实窗口和异步渲染，超时明确报错。 */
const sleep = delay => new Promise(resolve => setTimeout(resolve, delay));
async function until(check, message) {
  for (let attempt = 0; attempt < 80; attempt++) {
    if (await check()) return;
    await sleep(50);
  }
  throw new Error(message);
}
/** 每项独立记录，失败时也继续覆盖剩余窗口行为。 */
async function check(name, run) {
  try { await run(); results.push({ name, ok: true }); }
  catch (error) { results.push({ name, ok: false, error: error.message }); }
  console.log(JSON.stringify(results.at(-1)));
}
/** X11 原生输入；点击保持 80ms，覆盖外部鼠标按钮监听。 */
const mouse = (...args) => execFileSync('xdotool', args.map(String), { encoding: 'utf8', timeout: 3000 }).trim();
const evaluate = code => assistant.webContents.executeJavaScript(code);
async function clickAt(point) {
  mouse('mousemove', point.x, point.y);
  mouse('mousedown', 1);
  await sleep(80);
  mouse('mouseup', 1);
  await sleep(120);
}
/** 从当前 DOM 量取中心坐标，不能硬编码 padding 或屏幕缩放。 */
async function pointFor(selector) {
  const rect = await evaluate(`document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect().toJSON()`);
  const bounds = assistant.getContentBounds();
  return { x: Math.round(bounds.x + rect.x + rect.width / 2), y: Math.round(bounds.y + rect.y + rect.height / 2) };
}
async function click(selector) { await clickAt(await pointFor(selector)); }
/** 真实拖动穿过多个采样点，覆盖 pointer capture 与主进程尺寸更新。 */
async function drag(selector, deltaX, deltaY) {
  const start = await pointFor(selector);
  mouse('mousemove', start.x, start.y);
  mouse('mousedown', 1);
  await sleep(120);
  for (let step = 1; step <= 8; step++) {
    mouse('mousemove', Math.round(start.x + deltaX * step / 8), Math.round(start.y + deltaY * step / 8));
    await sleep(50);
  }
  mouse('mouseup', 1);
  await sleep(200);
}
/** 复用宿主真正发送的唤起消息，而不是测试专用显示逻辑。 */
async function show() {
  process.emit('message', 'focus-assistant');
  await until(() => assistant.isVisible() && assistant.isFocused(), '助手没有显示并聚焦');
}
/** 本机假服务只提供真实页面与确定性答案，测试不读取任何用户凭据。 */
const server = createServer(async (req, res) => {
  if (req.url === '/desktop/assistant' || req.url === '/desktop') {
    res.setHeader('content-type', 'text/html; charset=utf-8');
    return res.end(fs.readFileSync(path.join(__dirname, req.url === '/desktop' ? 'settings.html' : 'assistant.html')));
  }
  if (req.url === '/desktop/icon.png') return res.end(fs.readFileSync(path.join(__dirname, '../assets/logo.png')));
  if (req.url === '/desktop/event-stream.js') {
    res.setHeader('content-type', 'text/javascript; charset=utf-8');
    return res.end(fs.readFileSync(path.join(__dirname, 'event-stream.cjs')));
  }
  if (req.url === '/desktop/shortcut-capture.js') {
    res.setHeader('content-type', 'text/javascript; charset=utf-8');
    return res.end(fs.readFileSync(path.join(__dirname, 'shortcut-capture.mjs')));
  }
  if (req.url === '/desktop/pet-weights.js') {
    res.setHeader('content-type', 'text/javascript; charset=utf-8');
    return res.end(fs.readFileSync(path.join(__dirname, '../lib/pet-weights.js')));
  }
  if (req.url.startsWith('/desktop/markdown/')) {
    const file = req.url.slice('/desktop/markdown/'.length);
    if (!/^(assistant-markdown\.(js|css)|markdown-fonts\/KaTeX_[\w.-]+\.(woff2?|ttf))$/.test(file)) { res.statusCode = 404;return res.end(); }
    const types = { '.js': 'text/javascript', '.css': 'text/css', '.woff2': 'font/woff2', '.woff': 'font/woff', '.ttf': 'font/ttf' };
    res.setHeader('content-type', types[path.extname(file)]);
    return res.end(fs.readFileSync(path.join(__dirname, '../lib', file)));
  }
  res.setHeader('content-type', 'application/json');
  if (req.url === '/desktop/open-settings') { settingsOpenRequests++;return res.end('{}'); }
  if (req.url === '/desktop/ai' && req.method === 'GET') return res.end(JSON.stringify(publicAi()));
  if (req.url === '/desktop/status') return res.end(JSON.stringify({ ai: publicAi(), app: publicApp() }));
  if (req.url === '/desktop/app-settings' && req.method === 'GET') return res.end(JSON.stringify(publicApp()));
  if (req.url === '/desktop/actions') return res.end('[]');
  if (req.url === '/dsh-pet-7340/config') return res.end(JSON.stringify({ main: { pets: [{ id: 'dafeiyu', name: '大肥鱼', size: 306, position: { corner: 'bottom-right' } }], eventsRefreshSec: { whisper: 300 }, animations: { idle: ['待机'] } } }));
  if (req.url === '/dsh-pet-7340/state') return res.end(JSON.stringify({ pets: { dafeiyu: { sleep: { data: { sleeping: false } } } } }));
  let raw = '';
  for await (const chunk of req) raw += chunk;
  const payload = raw ? JSON.parse(raw) : {};
  if (req.url === '/desktop/app-settings') {
    try {
      const shortcut = normalizeAssistantShortcut(payload.assistantShortcut);
      if (shortcut === 'Control+Alt+J') { res.statusCode = 409;return res.end(JSON.stringify({ error: '快捷键已被占用，旧键保持可用' })); }
      savedShortcut = shortcut;return res.end(JSON.stringify(publicApp()));
    } catch (error) { res.statusCode = 400;return res.end(JSON.stringify({ error: error.message })); }
  }
  if (req.url === '/desktop/ai/models') {
    modelsReads++;
    if (modelsUnavailable) { res.statusCode = 404;return res.end(JSON.stringify({ error: '服务不支持模型目录' })); }
    if (payload.baseUrl?.endsWith('/slow')) await sleep(500);
    const models = payload.baseUrl?.endsWith('/fresh') ? [{ id: 'fresh-model', name: 'Fresh' }] : modelCatalog;
    return res.end(JSON.stringify({ baseUrl: payload.baseUrl || publicAi().baseUrl, models }));
  }
  if (req.url === '/desktop/ai/model' || req.url === '/desktop/ai') {
    selectedModel = payload.model;
    return res.end(JSON.stringify(publicAi()));
  }
  if (req.url === '/desktop/assistant/ask') {
    requests.push({ ...payload, model: selectedModel });
    await sleep(payload.text === '旧问题' ? 600 : 200);
    if (payload.text === 'error-response') { res.statusCode = 400;return res.end(JSON.stringify({ error: '测试服务暂时不可用' })); }
    return res.end(JSON.stringify({ reply: payload.text === '旧问题' ? '# 旧回答' : payload.text === 'long-response' ? ('这是需要滚动的长回答。\n\n').repeat(120) : replyText }));
  }
  res.end('{}');
});

/** 建立窗口管理器后加载正式入口，所有截图来自实际窗口。 */
async function run() {
  const log = fs.openSync(path.join(scratch, 'mutter.log'), 'w');
  try {
    wm = spawn('mutter', ['--x11', '--replace', '--sm-disable'], {
      env: { ...process.env, LIBGL_ALWAYS_SOFTWARE: '1' }, stdio: ['ignore', log, log],
    });
    await until(() => {
      try { return execFileSync('xprop', ['-root', '_NET_SUPPORTING_WM_CHECK'], { encoding: 'utf8' }).includes('window id'); }
      catch { return false; }
    }, 'Mutter 启动超时');
    await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
    process.argv[2] = `http://127.0.0.1:${server.address().port}/desktop/assistant`;
    mouse('mousemove', 640, 180);
    require('./assistant-window.cjs');
    await app.whenReady();
    await until(() => {
      assistant = BrowserWindow.getAllWindows()[0];
      return assistant?.isVisible() && !assistant.webContents.isLoading();
    }, '助手窗口未加载');
    await sleep(200);

    await check('首屏仅输入区，没有四项动作列表，系统字体与浅深主题正常', async () => {
      assert.equal(await evaluate(`[...document.querySelectorAll('.action')].filter(item => item.getBoundingClientRect().height > 0).length`), 0);
      assert.equal(await evaluate(`document.activeElement.id`), 'ask-input');
      assert.match(await evaluate(`getComputedStyle(document.body).fontFamily`), /system-ui/);
      for (const theme of ['light', 'dark']) {
        nativeTheme.themeSource = theme;
        await sleep(150);
        fs.writeFileSync(path.join(scratch, `home-${theme}.png`), (await assistant.webContents.capturePage()).toPNG());
      }
    });
    await check('中文输入法确认回车不会误提交', async () => {
      await evaluate(`input.value='输入法测试';input.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',isComposing:true,bubbles:true,cancelable:true}));true`);
      await sleep(250);
      assert.equal(requests.length, 0);
    });
    await check('同屏不同鼠标位置都在工作区居中打开', async () => {
      for (const point of [{ x: 120, y: 100 }, { x: 1100, y: 650 }]) {
        mouse('mousemove', point.x, point.y);await show();await sleep(150);
        const bounds = assistant.getBounds(), area = screen.getDisplayNearestPoint(point).workArea;
        assert.ok(Math.abs(bounds.x + bounds.width / 2 - area.x - area.width / 2) <= 2);
        assert.ok(Math.abs(bounds.y + bounds.height / 2 - area.y - area.height / 2) <= 2);
        assert.ok(bounds.height <= Math.floor(area.height / 2));
      }
    });
    await check('设置图标居中且不与缩放把手重叠，点击只打开设置', async () => {
      const layout = await evaluate(`(() => {const button=document.getElementById('open-settings').getBoundingClientRect();const icon=document.querySelector('#open-settings svg').getBoundingClientRect();const grip=document.getElementById('grip').getBoundingClientRect();return {gap:grip.left-button.right,centerX:icon.x+icon.width/2-button.x-button.width/2,centerY:icon.y+icon.height/2-button.y-button.height/2};})()`);
      assert.ok(layout.gap >= 4 && Math.abs(layout.centerX) <= 1 && Math.abs(layout.centerY) <= 1);
      const before = assistant.getBounds();await click('#open-settings');
      await until(() => settingsOpenRequests === 1, '点击齿轮没有打开设置');
      assert.deepEqual(assistant.getBounds(), before, '点击设置时误触发缩放');
    });
    await check('模式菜单可真实打开和选择，不误触发窗口隐藏', async () => {
      await click('#mode');
      await sleep(100);
      mouse('key', '--clearmodifiers', 'Home', 'Down', 'Down', 'Return');
      await until(() => evaluate(`document.getElementById('mode').value === 'summary'`), '无法从模式菜单选择总结');
      assert.ok(assistant.isVisible(), '选择模式时窗口被自动隐藏');
    });
    await check('模型按钮随名称收缩，标题栏空白可拖动，窗口可放大缩小', async () => {
      await show();
      assistant.setBounds({ x: 320, y: 160, width: 600, height: 280 });
      await sleep(200);
      const layout = await evaluate(`(() => {const button=document.getElementById('model-name');const label=document.getElementById('model-label');const spacer=document.querySelector('.titlebar-spacer');const initial={button:button.getBoundingClientRect().width,text:label.getBoundingClientRect().width,space:spacer.getBoundingClientRect().width,region:getComputedStyle(spacer).webkitAppRegion};const saved=label.textContent;label.textContent='long-model-name-'.repeat(20);initial.longSpace=spacer.getBoundingClientRect().width;label.textContent=saved;return initial;})()`);
      assert.ok(layout.button <= layout.text + 36 && layout.space >= 100 && layout.longSpace >= 40, '模型按钮侵占了拖动区');
      assert.equal(layout.region, 'drag');
      const before = assistant.getBounds();
      await drag('.titlebar-spacer', -90, 55);
      const moved = assistant.getBounds();
      assert.ok(moved.x < before.x - 40 && moved.y > before.y + 20, '拖动没有移动窗口');
      await drag('#grip', 90, 70);
      const larger = assistant.getBounds();
      assert.ok(larger.width >= moved.width + 70 && larger.height >= moved.height + 50, '缩放把手没有放大窗口');
      await drag('#grip', -65, -45);
      const smaller = assistant.getBounds();
      assert.ok(smaller.width < larger.width && smaller.height < larger.height, '缩放把手没有缩小窗口');
    });
    await check('贴边缩放不超出工作区，左上角也可缩放', async () => {
      const area = screen.getPrimaryDisplay().workArea;
      assistant.setBounds({ x: area.x + area.width - 608, y: area.y + 100, width: 600, height: 300 });
      await sleep(200);
      await drag('#grip', 100, 30);
      const bounds = assistant.getBounds();
      assert.ok(bounds.x + bounds.width <= area.x + area.width, '右边缘被放大到屏幕外');
      const before = assistant.getBounds();
      await drag('[data-resize="nw"]', 30, 25);
      const after = assistant.getBounds();
      assert.ok(after.width < before.width && after.height < before.height, '左上角缩放没有生效：' + JSON.stringify({ before, after }));
      await drag('#grip', 0, 450);
      assert.ok(assistant.getBounds().height <= Math.floor(area.height / 2), '手动缩放超过半屏高度');
    });
    await check('Pin 真实点击后置顶常驻，取消固定后点击其他窗口隐藏', async () => {
      await show();
      await click('#pin');
      assert.equal(await evaluate(`document.getElementById('pin').getAttribute('aria-pressed')`), 'true');
      other = new BrowserWindow({ x: 20, y: 30, width: 180, height: 120 });
      await other.loadURL('data:text/html,<title>Other window</title>');
      mouse('windowactivate', nativeWindowId(other));
      await sleep(200);
      assert.ok(assistant.isVisible(), '固定窗口失焦后消失');
      assert.ok(assistant.isAlwaysOnTop(), '固定窗口没有置顶');
      await show();
      await click('#pin');
      mouse('windowactivate', nativeWindowId(other));
      await until(() => !assistant.isVisible(), '未固定时点击其他窗口没有隐藏');
      other.hide();
    });
    await check('点击桌面空白处自动隐藏，重新唤起仍居中', async () => {
      mouse('mousemove', 700, 180);
      await show();
      await clickAt({ x: 25, y: 700 });
      await until(() => !assistant.isVisible(), '点击桌面空白处未隐藏');
      mouse('mousemove', 350, 220);
      await show();
      await sleep(150);
      const bounds = assistant.getBounds(), area = screen.getDisplayNearestPoint({ x: 350, y: 220 }).workArea;
      assert.ok(Math.abs(bounds.x + bounds.width / 2 - area.x - area.width / 2) <= 2);
      assert.ok(Math.abs(bounds.y + bounds.height / 2 - area.y - area.height / 2) <= 2);
    });
    await check('模型目录自动获取，用户选择才切换且保留输入草稿', async () => {
      await until(() => modelsReads > 0, '没有自动获取模型目录');
      assert.equal(selectedModel, 'Test Model', '自动获取擅自选择了目录第一项');
      await click('#model-name');
      await evaluate(`document.getElementById('model-search').value='model-b';document.getElementById('model-search').dispatchEvent(new Event('input'));true`);
      await until(() => evaluate(`document.querySelectorAll('.model-option').length===1`), '模型搜索没有过滤结果');
      fs.writeFileSync(path.join(scratch, 'model-picker.png'), (await assistant.webContents.capturePage()).toPNG());
      await click('.model-option');
      await until(() => selectedModel === 'model-b', '选择的模型没有保存');
      assert.equal(await evaluate(`input.value`), '输入法测试');
      assert.equal(await evaluate(`document.getElementById('model-label').textContent`), 'model-b');
    });
    await check('模型目录不可用时保留当前模型并允许手动选择', async () => {
      modelsUnavailable = true;
      await click('#model-name');await click('#model-refresh');
      await until(() => evaluate(`document.getElementById('model-status').textContent.includes('不支持')`), '模型目录错误没有显示');
      assert.equal(selectedModel, 'model-b');
      await evaluate(`document.getElementById('model-search').value='manual-model';document.getElementById('model-search').dispatchEvent(new Event('input'));true`);
      await click('#model-use');
      assert.equal(selectedModel, 'manual-model');modelsUnavailable = false;
    });
    await check('回答后输入框保留，默认高度不变，Markdown 安全渲染，问题不重复', async () => {
      await show();
      await evaluate(`document.getElementById('clear-chat').click();input.value='唯一问题文本';document.getElementById('mode').value='summary';input.dispatchEvent(new Event('input'));true`);
      await sleep(150);
      await click('#send');
      await until(() => evaluate(`!busy && document.querySelector('.reply').textContent.includes('测试回答')`), '结果未返回');
      assert.equal(requests.at(-1).mode, 'summary');
      assert.equal(await evaluate(`document.querySelectorAll('.reply h2').length`), 1);
      assert.equal(await evaluate(`document.querySelectorAll('.reply ol li').length`), 2);
      assert.equal(await evaluate(`document.querySelector('.reply p code').textContent`), '**原样代码**');
      assert.equal(await evaluate(`document.querySelectorAll('.reply img, .reply script').length`), 0);
      assert.equal(await evaluate(`document.body.innerText.split('唯一问题文本').length-1`), 1);
      assert.ok(await evaluate(`input.getBoundingClientRect().height > 0 && !document.getElementById('new-question')`));
      fs.writeFileSync(path.join(scratch, 'answer.png'), (await assistant.webContents.capturePage()).toPNG());
      assistant.setSize(440, 260);
      await sleep(150);
      assert.equal(await evaluate(`document.documentElement.scrollWidth <= innerWidth`), true);
      fs.writeFileSync(path.join(scratch, 'answer-small.png'), (await assistant.webContents.capturePage()).toPNG());
    });
    await check('连续追问携带上轮问答，长回答保持当前窗口高度', async () => {
      const width = assistant.getSize()[0];
      const height = assistant.getSize()[1];
      await evaluate(`input.value='继续解释';input.dispatchEvent(new Event('input'));true`);
      await sleep(150);await click('#send');
      await until(() => evaluate(`!busy && turns.length===2`), '追问没有完成');
      assert.deepEqual(requests.at(-1).history, [{ role: 'user', content: '唯一问题文本' }, { role: 'assistant', content: replyText }]);
      await evaluate(`input.value='long-response';input.dispatchEvent(new Event('input'));true`);
      await sleep(150);await click('#send');
      await until(() => evaluate(`!busy && turns.length===3`), '长回答未完成');
      await sleep(250);
      const bounds = assistant.getBounds(), area = screen.getDisplayMatching(bounds).workArea;
      assert.equal(bounds.width, width, '回答改变了窗口宽度');
      assert.equal(bounds.height, height, '未手动调整时回答不应改变窗口高度');
      assert.ok(bounds.y >= area.y && bounds.y + bounds.height <= area.y + area.height);
      assert.ok(await evaluate(`conversation.scrollHeight>conversation.clientHeight && input.getBoundingClientRect().bottom<innerHeight`));
      fs.writeFileSync(path.join(scratch, 'conversation.png'), (await assistant.webContents.capturePage()).toPNG());
    });
    await check('失败和停止后能继续提问，旧响应不覆盖新回答', async () => {
      await evaluate(`input.value='error-response';input.dispatchEvent(new Event('input'));true`);
      await sleep(150);await click('#send');
      await until(() => evaluate(`!busy && turns.at(-1).status==='error'`), '错误没有展示');
      await evaluate(`input.value='旧问题';input.dispatchEvent(new Event('input'));true`);
      await sleep(150);
      await click('#send');
      await until(() => requests.some(item => item.text === '旧问题'), '旧请求没有发出');
      await click('#stop');
      await evaluate(`input.value='新问题';input.dispatchEvent(new Event('input'));true`);
      await sleep(150);
      await click('#send');
      await until(() => evaluate(`!busy && turns.at(-1).status==='done'`), '新请求没有完成');
      await sleep(650);
      assert.equal(await evaluate(`turns.at(-1).question`), '新问题');
      assert.equal(await evaluate(`document.getElementById('message-list').textContent.includes('旧回答')`), false);
      assert.ok(!requests.at(-1).history.some(message => message.content === 'error-response' || message.content === '旧问题'));
    });
    await check('长对话只发送有限上下文，不超过本机请求大小上限', async () => {
      const budget = await evaluate(`(() => {const saved=turns;try{turns=Array.from({length:20},()=>({status:'done',question:'问'.repeat(8000),answer:'答'.repeat(20000)}));const history=conversationHistory('新'.repeat(8000),'ask');return {length:history.length,bytes:new TextEncoder().encode(JSON.stringify({text:'新'.repeat(8000),mode:'ask',history})).length};}finally{turns=saved;}})()`);
      assert.ok(budget.length <= 12 && budget.length >= 2 && budget.bytes <= 60000);
    });
    await check('设置页自动提供模型下拉列表，保存后快捷问答同步且保留对话', async () => {
      settingsWindow = new BrowserWindow({ show: false, width: 1060, height: 860, webPreferences: { contextIsolation: true, sandbox: true } });
      await settingsWindow.loadURL(`http://127.0.0.1:${server.address().port}/desktop`);
      const settingsEval = code => settingsWindow.webContents.executeJavaScript(code);
      await until(() => settingsEval(`discoveredModels.length===2`), '设置页未自动获取模型');
      await settingsEval(`document.getElementById('api-model-select').value='model-b';document.getElementById('api-model-select').dispatchEvent(new Event('change'));document.getElementById('save-ai').click();true`);
      await until(() => selectedModel === 'model-b', '设置页未保存所选模型');
      const count = await evaluate('turns.length');
      await show();
      await until(() => evaluate(`document.getElementById('model-label').textContent==='model-b'`), '快捷问答未同步设置页的模型');
      assert.equal(await evaluate('turns.length'), count);
      fs.writeFileSync(path.join(scratch, 'settings-models.png'), (await settingsWindow.webContents.capturePage()).toPNG());
    });
    await check('设置页不会覆盖未保存输入，也不会采用迟到的旧目录', async () => {
      const settingsEval = code => settingsWindow.webContents.executeJavaScript(code);
      await settingsEval(`document.getElementById('api-model').value='unsaved-model';document.getElementById('api-model').dispatchEvent(new Event('input'));true`);
      selectedModel = 'external-model';
      await settingsEval(`refreshStatus()`);
      assert.equal(await settingsEval(`document.getElementById('api-model').value`), 'unsaved-model');
      await settingsEval(`document.getElementById('api-base').value='https://models.test/slow';document.getElementById('api-base').dispatchEvent(new Event('input'));void fetchModels();true`);
      await sleep(80);
      await settingsEval(`document.getElementById('api-base').value='https://models.test/fresh';document.getElementById('api-base').dispatchEvent(new Event('input'));void fetchModels();true`);
      await until(() => settingsEval(`discoveredModels[0]?.id==='fresh-model'`), '新接口目录没有返回');
      await sleep(600);
      assert.equal(await settingsEval(`discoveredModels[0].id`), 'fresh-model');
      assert.equal(selectedModel, 'external-model', '预览模型列表不应保存表单');
    });
    await check('设置页可按键录入、修改或禁用快捷键，冲突提示不会被状态刷新覆盖', async () => {
      const settingsEval = code => settingsWindow.webContents.executeJavaScript(code);
      const draft = await settingsEval(`document.getElementById('api-base').value`);
      await settingsEval(`(() => {const input=document.getElementById('assistant-shortcut');input.focus();input.dispatchEvent(new KeyboardEvent('keydown',{key:'k',ctrlKey:true,altKey:true,bubbles:true,cancelable:true}));document.getElementById('save-shortcut').click();return true;})()`);
      await until(() => settingsEval(`!shortcutSaving && document.getElementById('shortcut-state').textContent.includes('已启用')`), '快捷键设置没有生效');
      assert.equal(savedShortcut, 'Control+Alt+K');
      assert.equal(await settingsEval(`document.getElementById('api-base').value`), draft, '保存快捷键覆盖了 AI 草稿');
      settingsWindow.show();settingsWindow.focus();await sleep(200);
      await settingsEval(`document.getElementById('assistant-shortcut').scrollIntoView({block:'center'});true`);
      await sleep(150);
      assert.ok(await settingsEval(`(() => {const rect=document.getElementById('assistant-shortcut').getBoundingClientRect();return rect.top>=0 && rect.bottom<=innerHeight;})()`), '快捷键输入区无法滚动到可见位置');
      fs.writeFileSync(path.join(scratch, 'settings-shortcut.png'), (await settingsWindow.webContents.capturePage()).toPNG());
      await settingsEval(`(() => {const input=document.getElementById('assistant-shortcut');input.focus();input.dispatchEvent(new KeyboardEvent('keydown',{key:'j',ctrlKey:true,altKey:true,bubbles:true,cancelable:true}));document.getElementById('save-shortcut').click();return true;})()`);
      await until(() => settingsEval(`!shortcutSaving && document.getElementById('shortcut-state').textContent.includes('占用')`), '快捷键冲突没有提示');
      await settingsEval('refreshStatus()');
      assert.equal(savedShortcut, 'Control+Alt+K');
      assert.ok(await settingsEval(`document.getElementById('shortcut-state').textContent.includes('占用')`));
      await settingsEval(`document.getElementById('clear-shortcut').click();document.getElementById('save-shortcut').click();true`);
      await until(() => settingsEval(`!shortcutSaving && document.getElementById('shortcut-state').textContent.includes('已关闭')`), '无法关闭快捷键');
      assert.equal(savedShortcut, '');
    });
    await check('流式输出、离线 Markdown/公式渲染与两类复制按钮', async () => {
      await show();
      await evaluate(`document.getElementById('clear-chat').click();true`);
      assistant.setSize(600, 280);
      await sleep(150);
      process.env.DAFEIYU_UI_OUTPUT ||= path.join(scratch, 'assistant');
      const streamChecks = await require('./assistant-stream-ui.cjs')(assistant);
      assert.ok(streamChecks.length >= 9);
    });
    await check('ESC 正常关闭助手窗口', async () => {
      await show();
      mouse('key', '--clearmodifiers', 'Escape');
      await until(() => assistant.isDestroyed(), 'ESC 没有关闭窗口');
    });
  } catch (error) { results.push({ name: '测试启动', ok: false, error: error.stack }); }
  finally {
    try { mouse('mouseup', 1); } catch {}
    const passed = results.length === 20 && results.every(result => result.ok);
    fs.writeFileSync(path.join(scratch, 'result.json'), JSON.stringify({ passed, results }, null, 2));
    console.log(JSON.stringify({ passed, report: path.join(scratch, 'result.json') }));
    server.close();
    wm?.kill('SIGTERM');
    fs.closeSync(log);
    app.exit(passed ? 0 : 1);
  }
}
void run();
