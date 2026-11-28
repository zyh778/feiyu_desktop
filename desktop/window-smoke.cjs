/** 使用真实 Electron 加载现有窗口入口，只采集本软件的页面和截图。 */
const { app } = require('electron');
const assert = require('node:assert/strict');
const { writeFileSync } = require('node:fs');
const path = require('node:path');

const kind = process.env.DAFEIYU_UI_ENTRY;
const output = process.env.DAFEIYU_UI_OUTPUT;
assert.ok(['settings', 'assistant'].includes(kind));
assert.ok(output);

/** 测试异常直接返回失败，避免 Electron 的默认异常对话框阻塞自动检查。 */
function fail(error) {
  writeFileSync(output + '.error.txt', String(error.stack || error));
  app.exit(1);
}
process.on('uncaughtException', fail);
process.on('unhandledRejection', fail);
setTimeout(() => fail(new Error('窗口加载超时')), 20000).unref();

// 提前监听真实窗口创建事件，不修改被验证入口的初始化和加载过程。
app.on('browser-window-created', (_event, window) => {
  // 自动验收期间保持绘制，避免测试被其他应用遮挡时暂停首帧和视频。
  window.webContents.setBackgroundThrottling(false);
  window.webContents.once('did-finish-load', async () => {
    try {
      window.setAlwaysOnTop(true);
      window.show();
      window.focus();
      const result = await window.webContents.executeJavaScript(`(async () => {
        for (let i = 0; i < 80; i++) {
          const ready = ${JSON.stringify(kind)} === 'settings'
            ? document.querySelectorAll('#actions button').length === 106 && document.querySelector('#preview').readyState >= 2
            : document.querySelectorAll('textarea').length > 0;
          if (ready) return {
            title: document.title, hidden: document.hidden,
            actions: document.querySelectorAll('#actions button').length,
            inputs: document.querySelectorAll('textarea').length,
            autostartLabel: document.querySelector('#autostart')?.parentElement.textContent.trim(),
            autostartAvailable: !document.querySelector('#autostart')?.disabled,
          };
          await new Promise(resolve => setTimeout(resolve, 100));
        }
        throw new Error('页面未完成初始化');
      })()`);
      if (kind === 'settings') {
        assert.equal(result.actions, 106);
        assert.equal(result.autostartLabel, '登录系统后自动启动');
        assert.equal(result.autostartAvailable, true);
        result.upstreamChecks = await require('./settings-features-ui.cjs')(window);
      } else {
        assert.ok(result.inputs > 0);
        result.streamingChecks = await require('./assistant-stream-ui.cjs')(window);
      }
      result.visible = window.isVisible();
      assert.equal(result.visible, true);
      writeFileSync(output + '.json', JSON.stringify(result, null, 2));
      // 等待合成器完成首帧，再捕获窗口，避免页面刚加载时截图还没有可用表面。
      await window.webContents.executeJavaScript('new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))');
      const image = await window.webContents.capturePage();
      assert.equal(image.isEmpty(), false);
      writeFileSync(output + '.png', image.toPNG());
      app.quit();
    } catch (error) { fail(error); }
  });
});
require(path.join(__dirname, kind === 'settings' ? 'settings-window.cjs' : 'assistant-window.cjs'));
