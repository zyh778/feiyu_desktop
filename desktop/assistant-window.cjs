/** 快捷问答独立窗口：在鼠标所在屏幕居中唤起、半屏高度上限、固定常驻和点击外部隐藏。 */
const { app, BrowserWindow, ipcMain, screen, shell } = require('electron');
const path = require('node:path');
const { setX11SkipTaskbar } = require('../runtime/electron-helper/x11-taskbar.js');
const { createX11PointerReader } = require('../runtime/electron-helper/x11-pointer.js');
const { DEFAULT_WIDTH, DEFAULT_HEIGHT, MIN_WIDTH, MIN_HEIGHT, heightLimit, centerInWorkArea, resizeBounds } = require('./assistant-geometry.cjs');
// 与桌宠和设置窗口使用相同的平台应用身份。
app.setName('大肥鱼');
if (process.platform === 'linux') app.setDesktopName('dafeiyu');
if (process.platform === 'win32') app.setAppUserModelId('dafeiyu.desktop');
app.setPath('userData', path.join(process.env.DAFEIYU_DATA_DIR || app.getPath('appData'), 'dafeiyu-assistant'));

/** 页面只允许加载本机宿主；所有窗口控制只接受本窗口的主 frame。 */
app.whenReady().then(() => {
  const url = process.argv[2];
  if (!/^http:\/\/127\.0\.0\.1:\d+\/desktop\/assistant(?:\?mode=(?:ask|translate|summary|explain|pet))?$/.test(url || '')) return app.quit();
  const window = new BrowserWindow({
    width: DEFAULT_WIDTH, height: DEFAULT_HEIGHT, minWidth: MIN_WIDTH, minHeight: MIN_HEIGHT,
    frame: false, transparent: true, resizable: true, maximizable: false, fullscreenable: false,
    skipTaskbar: true, alwaysOnTop: true, show: false,
    icon: path.join(__dirname, '../assets/logo.png'), backgroundColor: '#00000000',
    webPreferences: { nodeIntegration: false, contextIsolation: true, sandbox: true, preload: path.join(__dirname, 'assistant-preload.cjs') },
  });
  let pinned = false;
  let resize = null;
  let pointer = null;
  let lastButtons = 0;
  let sizeLimits = '';
  /** 原生窗口同样限制为半屏，拖往不同大小的屏幕时同步更新约束。 */
  const applySizeLimits = area => {
    const maximumWidth = area.width - 16;
    const maximumHeight = heightLimit(area);
    const signature = maximumWidth + ',' + maximumHeight;
    if (signature === sizeLimits) return;
    sizeLimits = signature;
    window.setMinimumSize(1, 1);
    window.setMaximumSize(maximumWidth, maximumHeight);
    window.setMinimumSize(Math.min(MIN_WIDTH, maximumWidth), Math.min(MIN_HEIGHT, maximumHeight));
  };
  window.on('move', () => { if (!window.isDestroyed()) applySizeLimits(screen.getDisplayMatching(window.getBounds()).workArea); });
  /** 只接受页面主 frame，阻止子页面或其他窗口控制助手。 */
  const trusted = event => event.sender === window.webContents && event.senderFrame === window.webContents.mainFrame;
  /** X11 补丁同时保留 ABOVE，不能在 focus 时意外抹掉置顶状态。 */
  const applyTaskbar = () => {
    if (window.isDestroyed()) return;
    try { setX11SkipTaskbar(window, { above: true }); }
    catch (error) { console.error('[大肥鱼] 问答窗口隐藏 Dock 失败：', error.message); }
  };
  /** 点击空白桌面不一定触发 blur；X11 仅观察按钮状态，不记录输入内容。 */
  try { pointer = createX11PointerReader(); }
  catch (error) { console.error('[大肥鱼] 桌面点击检测不可用：', error.message); }
  const clickTimer = setInterval(() => {
    if (!pointer) return;
    const sample = pointer.read();
    if (!sample) return;
    const pressed = sample.buttons & ~lastButtons;
    lastButtons = sample.buttons;
    if (!pressed || pinned || resize || !window.isVisible()) return;
    const point = screen.screenToDipPoint({ x: sample.x, y: sample.y });
    const bounds = window.getBounds();
    if (point.x < bounds.x || point.x >= bounds.x + bounds.width || point.y < bounds.y || point.y >= bounds.y + bounds.height) window.hide();
  }, 20);
  const taskbarTimer = setInterval(applyTaskbar, 1500);
  window.on('focus', applyTaskbar);
  window.on('show', applyTaskbar);
  window.on('hide', () => { resize = null; });
  window.on('closed', () => {
    clearInterval(clickTimer);
    clearInterval(taskbarTimer);
    pointer?.close();
  });
  window.on('blur', () => { if (!pinned && !resize) window.hide(); });
  /** 图钉状态由主进程确认，页面刷新后也能恢复一致状态。 */
  ipcMain.handle('assistant:get-pinned', event => trusted(event) && pinned);
  ipcMain.handle('assistant:set-pinned', (event, value) => {
    if (!trusted(event)) return false;
    pinned = value === true;
    window.setAlwaysOnTop(true);
    applyTaskbar();
    if (!pinned && !window.isFocused()) window.hide();
    return pinned;
  });
  /** 主进程保存起始矩形；只接受有限坐标与八个合法缩放方向。 */
  ipcMain.on('assistant:resize', (event, input) => {
    if (!trusted(event) || !input) return;
    if (input.phase === 'end') { resize = null; return; }
    if (![input.x, input.y].every(Number.isFinite)) return;
    if (input.phase === 'start') {
      if (!['n', 's', 'e', 'w', 'ne', 'nw', 'se', 'sw'].includes(input.direction)) return;
      const bounds = window.getBounds();
      resize = { bounds, direction: input.direction, x: input.x, y: input.y, area: screen.getDisplayMatching(bounds).workArea };
      applySizeLimits(resize.area);
    } else if (input.phase === 'move' && resize) {
      window.setBounds(resizeBounds(resize.bounds, resize.direction, input.x - resize.x, input.y - resize.y, resize.area), false);
    }
  });
  ipcMain.on('assistant:close', event => { if (trusted(event)) window.close(); });
  window.webContents.on('before-input-event', (event, input) => {
    if (input.type === 'keyDown' && input.key === 'Escape') {
      // 交由页面先关闭打开的面板或停止流式生成；空闲状态下由页面调用 bridge.close() 关闭窗口。
      event.preventDefault();
      void window.webContents.executeJavaScript('typeof window.__dafeiyuHandleEscape === "function" ? window.__dafeiyuHandleEscape() : false').then(handled => {
        if (!handled && !window.isDestroyed()) window.close();
      }).catch(() => { if (!window.isDestroyed()) window.close(); });
    }
  });
  // Markdown 文档链接交给系统浏览器，不在问答窗口内打开外部页面。
  window.webContents.setWindowOpenHandler(({ url: target }) => {
    if (/^https?:\/\//i.test(target)) void shell.openExternal(target).catch(() => {});
    return { action: 'deny' };
  });
  window.webContents.on('will-navigate', (event, target) => { if (target !== url) event.preventDefault(); });
  /** 每次唤起在鼠标所在屏幕工作区居中，保留默认或用户手动调整的尺寸和原有问答。 */
  const show = mode => {
    if (window.isDestroyed()) return;
    const sample = pointer?.read();
    const cursor = sample ? screen.screenToDipPoint({ x: sample.x, y: sample.y }) : screen.getCursorScreenPoint();
    const area = screen.getDisplayNearestPoint(cursor).workArea;
    applySizeLimits(area);
    window.setBounds(centerInWorkArea(window.getBounds(), area), false);
    window.show();
    window.focus();
    window.webContents.send('assistant:shown', mode);
  };
  process.on('message', message => {
    if (message === 'focus-assistant') show();
    else if (message && message.type === 'focus-assistant') show(message.mode);
  });
  window.once('ready-to-show', show);
  void window.loadURL(url);
});
app.on('window-all-closed', () => app.quit());
