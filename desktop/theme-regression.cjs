/** 在隔离 Electron 窗口中验证设置页主题切换、系统偏好和持久化。 */
const { app, BrowserWindow, nativeTheme } = require('electron');
const assert = require('node:assert/strict');
const { createServer } = require('node:http');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const root = path.resolve(__dirname, '..');
const reportPath = process.env.DAFEIYU_THEME_REPORT || path.join(os.tmpdir(), 'dafeiyu-theme-result.json');
const darkCapture = process.env.DAFEIYU_THEME_DARK_CAPTURE;
const lightCapture = process.env.DAFEIYU_THEME_LIGHT_CAPTURE;
app.setPath('userData', fs.mkdtempSync(path.join(os.tmpdir(), 'dafeiyu-theme-profile-')));

/** 读取真实渲染结果，避免只检查 HTML 中是否存在样式声明。 */
const snapshot = window => window.webContents.executeJavaScript(`(() => {
  const css = selector => getComputedStyle(document.querySelector(selector));
  return {
    theme: document.documentElement.dataset.theme,
    checked: document.getElementById('dark-theme').checked,
    page: css('html').backgroundColor,
    card: css('.sheet, .card').backgroundColor,
    input: css('input[type=text]').backgroundColor,
    text: css('body').color,
    stored: localStorage.getItem('dafeiyu-theme')
  };
})()`);

/** 计算 CSS rgb(...) 相对亮度，验证深浅主题真实明暗对比而不是绑定单一色号。 */
function luminance(rgb) {
  const m = String(rgb).match(/\d+/g);
  if (!m || m.length < 3) return -1;
  const [r, g, b] = m.slice(0, 3).map(Number).map(v => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** 等待页面完成一次渲染，保证截图和计算样式来自最终状态。 */
const settle = () => new Promise(resolve => setTimeout(resolve, 250));
/** 等下一次页面加载完成，防止持久化检查读到刷新前的 DOM。 */
const reload = window => new Promise(resolve => {
  window.webContents.once('did-finish-load', resolve);
  window.reload();
});

app.whenReady().then(async () => {
  const results = [];
  let window;
  // 设置页使用 ES Module 导入快捷录入模块，必须经同源本机 HTTP 提供，不能用 file:// 加载。
  const server = createServer((req, res) => {
    if (req.url === '/desktop') {
      res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
      return res.end(fs.readFileSync(path.join(root, 'desktop/settings.html')));
    }
    if (req.url === '/desktop/shortcut-capture.js') {
      res.writeHead(200, { 'content-type': 'text/javascript; charset=utf-8' });
      return res.end(fs.readFileSync(path.join(root, 'desktop/shortcut-capture.mjs')));
    }
    if (req.url === '/desktop/pet-weights.js') {
      res.writeHead(200, { 'content-type': 'text/javascript; charset=utf-8' });
      return res.end(fs.readFileSync(path.join(root, 'lib/pet-weights.js')));
    }
    if (req.url === '/desktop/icon.png') {
      res.writeHead(200, { 'content-type': 'image/png' });
      return res.end(fs.readFileSync(path.join(root, 'assets/logo.png')));
    }
    res.writeHead(200, { 'content-type': 'application/json; charset=utf-8' });
    if (req.url === '/desktop/actions') return res.end('[]');
    if (req.url === '/desktop/ai') return res.end(JSON.stringify({ baseUrl: 'https://api.openai.com/v1', model: '', hasApiKey: false, configured: false }));
    if (req.url === '/desktop/app-settings') return res.end(JSON.stringify({ autostartEnabled: false, autostartAvailable: true, assistantShortcut: 'Control+Alt+Space', shortcutStatus: { registered: false, activeShortcut: '', error: '' } }));
    if (req.url === '/desktop/status') return res.end(JSON.stringify({ ai: { baseUrl: 'https://api.openai.com/v1', model: '', hasApiKey: false, configured: false }, app: { autostartEnabled: false, autostartAvailable: true, assistantShortcut: 'Control+Alt+Space', shortcutStatus: { registered: false, activeShortcut: '', error: '' } } }));
    if (req.url === '/dsh-pet-7340/config') return res.end(JSON.stringify({ main: { pets: [{ id: 'dafeiyu', name: '大肥鱼', size: 306, sizePercent: 20, fixedEnabled: false, whisperEnabled: false, position: { corner: 'bottom-right' } }], eventsRefreshSec: { whisper: 300 }, animations: { idle: ['待机'] } } }));
    if (req.url === '/dsh-pet-7340/state') return res.end(JSON.stringify({ pets: { dafeiyu: { sleep: { data: { sleeping: false } } } } }));
    res.end('{}');
  });
  try {
    await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
    const url = `http://127.0.0.1:${server.address().port}/desktop`;
    nativeTheme.themeSource = 'light';
    window = new BrowserWindow({
      show: true,
      width: 1000,
      height: 820,
      webPreferences: { contextIsolation: true, sandbox: true },
    });
    await window.loadURL(url);
    await settle();
    const initial = await snapshot(window);
    assert.equal(initial.theme, 'light', '首次打开未跟随浅色系统');
    assert.equal(initial.checked, false, '浅色主题下开关状态错误');

    await window.webContents.executeJavaScript(`document.getElementById('dark-theme').click()`);
    await settle();
    const dark = await snapshot(window);
    assert.equal(dark.theme, 'dark', '点击开关未进入暗色模式');
    assert.equal(dark.checked, true, '暗色模式下开关状态错误');
    assert.ok(luminance(dark.page) < 0.08, '暗色页面底色不够深：' + dark.page);
    assert.ok(luminance(dark.card) < 0.12 && dark.card !== dark.page, '暗色卡片底色错误：' + dark.card);
    assert.ok(luminance(dark.text) > 0.7, '暗色正文对比度不足：' + dark.text);
    assert.equal(dark.stored, 'dark', '暗色选择未保存');
    if (darkCapture) {
      await window.webContents.executeJavaScript(`document.getElementById('notice').style.display='none'`);
      fs.writeFileSync(darkCapture, (await window.webContents.capturePage()).toPNG());
    }

    await reload(window);
    await settle();
    const restored = await snapshot(window);
    assert.equal(restored.theme, 'dark', '重新打开后未恢复暗色模式');

    await window.webContents.executeJavaScript(`localStorage.removeItem('dafeiyu-theme')`);
    nativeTheme.themeSource = 'dark';
    await reload(window);
    await settle();
    const systemDark = await snapshot(window);
    assert.equal(systemDark.theme, 'dark', '未保存选择时未跟随深色系统');

    await window.webContents.executeJavaScript(`document.getElementById('dark-theme').click()`);
    await settle();
    const light = await snapshot(window);
    assert.equal(light.theme, 'light', '无法从暗色切回浅色');
    assert.ok(luminance(light.page) > 0.8, '浅色页面底色不够明亮：' + light.page);
    assert.ok(luminance(light.text) < 0.2, '浅色正文对比度不足：' + light.text);
    if (lightCapture) {
      await window.webContents.executeJavaScript(`document.getElementById('notice').style.display='none'`);
      fs.writeFileSync(lightCapture, (await window.webContents.capturePage()).toPNG());
    }

    results.push({ name: '默认跟随系统', ok: true }, { name: '手动切换暗色', ok: true },
      { name: '暗色选择持久化', ok: true }, { name: '切回浅色', ok: true });
    fs.writeFileSync(reportPath, JSON.stringify({ passed: true, results, initial, dark, restored, systemDark, light }, null, 2));
    server.close();
    app.exit(0);
  } catch (error) {
    results.push({ name: '设置页暗色模式', ok: false, error: error.stack });
    fs.writeFileSync(reportPath, JSON.stringify({ passed: false, results }, null, 2));
    server.close();
    app.exit(1);
  }
});
