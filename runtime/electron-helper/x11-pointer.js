/** X11 实时指针读取，避免 Electron 在点击穿透期间只返回旧的鼠标位置。 */
'use strict';

/** 独立 Xlib 连接只在 Linux/X11 使用，退出时由调用方关闭。 */
function createX11PointerReader() {
  if (process.platform !== 'linux' || !process.env.DISPLAY) return null;
  const koffi = require('koffi');
  const x11 = koffi.load('libX11.so.6');
  const open = x11.func('void *XOpenDisplay(const char *display_name)');
  const rootWindow = x11.func('unsigned long XDefaultRootWindow(void *display)');
  const close = x11.func('int XCloseDisplay(void *display)');
  const query = x11.func('int XQueryPointer(void *display, unsigned long window, _Out_ unsigned long *root, _Out_ unsigned long *child, _Out_ int *root_x, _Out_ int *root_y, _Out_ int *local_x, _Out_ int *local_y, _Out_ unsigned int *mask)');
  let display = open(null);
  if (!display) throw new Error('无法连接 X11 显示');
  const root = rootWindow(display);
  const rootOut = [0], child = [0], x = [0], y = [0], localX = [0], localY = [0], mask = [0];
  return {
    /** 每次向 X server 查询当前位置，不依赖窗口是否收到 mousemove。 */
    read() {
      if (!display || !query(display, root, rootOut, child, x, y, localX, localY, mask)) return null;
      return { x: x[0], y: y[0], buttons: mask[0] & 0x700 };
    },
    /** 重复清理安全，避免窗口重载或退出时泄漏 X11 连接。 */
    close() { if (display) { close(display); display = null; } },
  };
}

module.exports = { createX11PointerReader };
