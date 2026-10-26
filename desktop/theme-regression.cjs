/** 在隔离 Electron 窗口中验证设置页主题切换、系统偏好和持久化。 */
const { app, BrowserWindow, nativeTheme } = require('electron');
const assert = require('node:assert/strict');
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
    card: css('.card').backgroundColor,
    input: css('input[type=text]').backgroundColor,
    text: css('body').color,
    stored: localStorage.getItem('dafeiyu-theme')
  };
})()`);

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
  try {
    nativeTheme.themeSource = 'light';
    window = new BrowserWindow({
      show: true,
      width: 1000,
      height: 820,
      webPreferences: { contextIsolation: true, sandbox: true },
    });
    await window.loadFile(path.join(root, 'desktop/settings.html'));
    await settle();
    const initial = await snapshot(window);
    assert.equal(initial.theme, 'light', '首次打开未跟随浅色系统');
    assert.equal(initial.checked, false, '浅色主题下开关状态错误');

    await window.webContents.executeJavaScript(`document.getElementById('dark-theme').click()`);
    await settle();
    const dark = await snapshot(window);
    assert.equal(dark.theme, 'dark', '点击开关未进入暗色模式');
    assert.equal(dark.checked, true, '暗色模式下开关状态错误');
    assert.equal(dark.page, 'rgb(17, 23, 34)', '暗色页面底色错误');
    assert.equal(dark.card, 'rgb(26, 34, 48)', '暗色卡片底色错误');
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
    assert.equal(light.page, 'rgb(244, 247, 251)', '浅色页面底色错误');
    if (lightCapture) {
      await window.webContents.executeJavaScript(`document.getElementById('notice').style.display='none'`);
      fs.writeFileSync(lightCapture, (await window.webContents.capturePage()).toPNG());
    }

    results.push({ name: '默认跟随系统', ok: true }, { name: '手动切换暗色', ok: true },
      { name: '暗色选择持久化', ok: true }, { name: '切回浅色', ok: true });
    fs.writeFileSync(reportPath, JSON.stringify({ passed: true, results, initial, dark, restored, systemDark, light }, null, 2));
    app.exit(0);
  } catch (error) {
    results.push({ name: '设置页暗色模式', ok: false, error: error.stack });
    fs.writeFileSync(reportPath, JSON.stringify({ passed: false, results }, null, 2));
    app.exit(1);
  }
});
