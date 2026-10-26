/** 仅暴露本窗口的固定、缩放、视图尺寸与关闭能力，不开放任意 IPC。 */
const { contextBridge, ipcRenderer } = require('electron');
contextBridge.exposeInMainWorld('assistantBridge', {
  /** 主进程是固定状态的唯一来源。 */
  getPinned: () => ipcRenderer.invoke('assistant:get-pinned'),
  setPinned: pinned => ipcRenderer.invoke('assistant:set-pinned', pinned === true),
  /** 主进程验证坐标与方向，并夹取最小尺寸和工作区。 */
  resize: input => ipcRenderer.send('assistant:resize', input),
  fitHeight: height => ipcRenderer.send('assistant:fit-height', height),
  close: () => ipcRenderer.send('assistant:close'),
  /** 失焦隐藏后唤起，输入框重新获得键盘焦点。 */
  onShown: callback => ipcRenderer.on('assistant:shown', () => callback()),
});
