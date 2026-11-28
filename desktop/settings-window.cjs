/** 大肥鱼设置窗口；与透明宠物窗口分开，配置重载时保持打开。 */
const { app, BrowserWindow, shell, nativeTheme } = require('electron');
const path = require('node:path');
const { setX11SkipTaskbar } = require('../runtime/electron-helper/x11-taskbar.js');
const icon = path.join(__dirname, '../assets/logo.png');
// 按平台设置应用身份，Windows 不提供 Linux 专用的 setDesktopName。
app.setName('大肥鱼');
if (process.platform === 'linux') app.setDesktopName('dafeiyu');
if (process.platform === 'win32') app.setAppUserModelId('dafeiyu.desktop');
app.setPath('userData', path.join(process.env.DAFEIYU_DATA_DIR || app.getPath('appData'), 'dafeiyu-settings'));
let allowClose = false;
app.on('before-quit', () => { allowClose = true; });
/** 只加载宿主传入的本机设置页面，外部说明链接交给默认浏览器。 */
app.whenReady().then(() => {
  const url = process.argv[2];
  if (!/^http:\/\/127\.0\.0\.1:\d+\/desktop$/.test(url || '')) return app.quit();
  // 原生窗口底色与系统主题一致，页面加载前不会在深色系统中闪出白色。
  const backgroundColor = nativeTheme.shouldUseDarkColors ? '#151a23' : '#f5f7fc';
  const window = new BrowserWindow({ width: 1060, height: 860, minWidth: 760, minHeight: 620, title: '大肥鱼 · 桌宠设置', icon, autoHideMenuBar: true, skipTaskbar: true, backgroundColor, webPreferences: { nodeIntegration: false, contextIsolation: true, sandbox: true } });
  window.setSkipTaskbar(true);
  /** 应用 X11 Dock 隐藏补丁；窗口重新显示后再次写入，防止窗口管理器重建状态。 */
  const applyX11Taskbar = () => {
    try { setX11SkipTaskbar(window); }
    catch (error) { console.error('[大肥鱼] 设置窗口隐藏 Dock 失败：', error.message); }
  };
  applyX11Taskbar();
  setTimeout(applyX11Taskbar, 150);
  setTimeout(applyX11Taskbar, 600);
  window.webContents.once('did-finish-load', applyX11Taskbar);
  window.on('focus', applyX11Taskbar);
  window.on('show', () => setTimeout(applyX11Taskbar, 50));
  const x11TaskbarTimer = setInterval(applyX11Taskbar, 1500);
  window.on('closed', () => clearInterval(x11TaskbarTimer));
  // 设置窗口最小化或关闭时隐藏到托盘，后台服务与桌宠继续运行。
  window.on('minimize', event => {
    event.preventDefault();
    // 最小化后直接结束设置窗口进程；托盘再次打开时创建干净的窗口，避免残留 Iconic 状态无法恢复。
    app.quit();
  });
  window.on('close', event => {
    if (allowClose) return;
    event.preventDefault();
    window.hide();
  });
  // 宿主复用同一个设置窗口，最小化或被遮挡后仍能从桌宠菜单唤回。
  process.on('message', message => {
    if (message !== 'focus-settings' || window.isDestroyed()) return;
    window.restore();
    window.show();
    window.focus();
  });
  window.webContents.setWindowOpenHandler(({ url: link }) => {
    if (/^https:\/\//.test(link)) void shell.openExternal(link);
    return { action: 'deny' };
  });
  // 仅在隔离图形自检时采集设置页；正常软件运行不会截图或自动操作。
  if (process.env.DAFEIYU_SETTINGS_CAPTURE) {
    window.webContents.once('did-finish-load', () => setTimeout(async () => {
      const fs = require('node:fs');
      try {
        // 成品验收模式只截图，不执行自检里的搜索、点播或保存操作。
        if (process.env.DAFEIYU_CAPTURE_ONLY === '1') {
          fs.writeFileSync(process.env.DAFEIYU_SETTINGS_CAPTURE,(await window.webContents.capturePage()).toPNG());
          return;
        }
        const result = await window.webContents.executeJavaScript(`(async () => {
          for(let i=0;i<30&&document.querySelectorAll('#actions button').length<106;i++) await new Promise(r=>setTimeout(r,100));
          const total=document.querySelectorAll('#actions button').length;
          const search=document.getElementById('search'); search.value='火锅'; search.dispatchEvent(new Event('input'));
          const matching=[...document.querySelectorAll('#actions button')].map(x=>x.textContent);
          document.querySelector('#actions button').click();
          await new Promise(r=>setTimeout(r,700));
          const state=await fetch('/dsh-pet-7340/state').then(x=>x.json());
          const video=document.getElementById('preview');
          const result={title:document.title,actions:total,matching,video:{width:video.videoWidth,height:video.videoHeight,readyState:video.readyState},requestedAnimation:state.pets.dafeiyu.anim.data};
          search.value='';search.dispatchEvent(new Event('input'));
          document.getElementById('period').value=60; document.getElementById('save').click();
          await new Promise(r=>setTimeout(r,1700));
          const cfg=await fetch('/dsh-pet-7340/config').then(x=>x.json());
          result.savedWhisperPeriod=cfg.main.eventsRefreshSec.whisper;
          return result;
        })()`);
        fs.writeFileSync(process.env.DAFEIYU_SETTINGS_CAPTURE+'.json',JSON.stringify(result,null,2));
        const image=await window.webContents.capturePage();
        fs.writeFileSync(process.env.DAFEIYU_SETTINGS_CAPTURE,image.toPNG());
      } catch(error) { fs.writeFileSync(process.env.DAFEIYU_SETTINGS_CAPTURE+'.error.txt',String(error.stack||error)); }
    },600));
  }
  void window.loadURL(url);
});
app.on('window-all-closed', () => app.quit());
