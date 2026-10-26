/** Linux/X11 的 Dock 隐藏补丁：Electron 20 起不再支持 Linux skipTaskbar。 */
'use strict';

/** 从 Electron 原生句柄提取 X11 Window ID。 */
function nativeWindowId(window) {
  const handle = window.getNativeWindowHandle();
  if (!Buffer.isBuffer(handle) || handle.length === 0) throw new Error('窗口没有可用的 X11 句柄');
  return handle.length >= 8 ? Number(handle.readBigUInt64LE(0)) : handle.readUInt32LE(0);
}

/** 写入 EWMH 状态，让 GNOME/X11 不在 Dock、任务栏或分页器中显示窗口。 */
function setX11SkipTaskbar(window, { above = false } = {}) {
  if (process.platform !== 'linux' || !process.env.DISPLAY) return false;
  const koffi = require('koffi');
  const x11 = koffi.load('libX11.so.6');
  const open = x11.func('void *XOpenDisplay(const char *display_name)');
  const close = x11.func('int XCloseDisplay(void *display)');
  const intern = x11.func('unsigned long XInternAtom(void *display, const char *atom_name, int only_if_exists)');
  const change = x11.func('int XChangeProperty(void *display, unsigned long window, unsigned long property, unsigned long type, int format, int mode, const unsigned long *data, int count)');
  const sync = x11.func('int XSync(void *display, int discard)');
  const display = open(null);
  if (!display) throw new Error('无法连接 X11 显示');
  try {
    const state = intern(display, '_NET_WM_STATE', 0);
    const atom = intern(display, 'ATOM', 0);
    const states = [
      intern(display, '_NET_WM_STATE_SKIP_TASKBAR', 0),
      intern(display, '_NET_WM_STATE_SKIP_PAGER', 0),
    ];
    // 透明宠物仍保持置顶；设置窗口只移除 Dock 入口。
    if (above) states.push(intern(display, '_NET_WM_STATE_ABOVE', 0));
    change(display, nativeWindowId(window), state, atom, 32, 0, states, states.length);
    sync(display, 0);
    return true;
  } finally {
    close(display);
  }
}

module.exports = { nativeWindowId, setX11SkipTaskbar };
