/** 用最小 Electron 替身验证平台初始化和真实的后台请求生命周期。 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';

/** 只加载入口，不创建窗口；平台专用 API 不在其他平台的替身中提供。 */
function loadEntry(relative, platform = 'win32') {
  const filename = fileURLToPath(new URL(relative, import.meta.url));
  const localRequire = createRequire(filename);
  const identities = [];
  const timers = new Map();
  const requests = [];
  let software = false;
  const app = {
    setName() {}, setPath() {}, on() {},
    disableHardwareAcceleration() { software = true; },
    getPath: () => path.dirname(filename),
    whenReady: () => ({ then() {} }),
    commandLine: { appendSwitch() {} },
  };
  if (platform === 'linux') app.setDesktopName = name => identities.push(name);
  if (platform === 'win32') app.setAppUserModelId = name => identities.push(name);
  const context = {
    require: name => name === 'electron' ? { app } : localRequire(name),
    __filename: filename, __dirname: path.dirname(filename), console,
    process: {
      platform, env: { DSH_PET_FORCE_DSF: '0' },
      stdout: { on() {}, write: line => requests.push(JSON.parse(line.slice('dsh-pet-bridge:'.length))) },
      stderr: { on() {}, write() {} },
    },
    setTimeout(callback) {
      const timer = { unref() {} };
      timers.set(timer, callback);
      return timer;
    },
    clearTimeout: timer => timers.delete(timer),
  };
  const bridge = relative.endsWith('/main.js')
    ? '\nthis.bridge = { request: bridgeRequest, resolve: bridgeResolve, pending: bridgePending };'
    : '';
  vm.runInNewContext(readFileSync(filename, 'utf8') + bridge, context, { filename });
  return { ...context, identities, timers, requests, software };
}

for (const entry of ['./settings-window.cjs', './assistant-window.cjs', '../runtime/electron-helper/main.js']) {
  test(`${entry} 在 Windows 和 macOS 不调用 Linux 专用 API`, () => {
    const windows = loadEntry(entry, 'win32');
    const mac = loadEntry(entry, 'darwin');
    const linux = loadEntry(entry, 'linux');
    assert.deepEqual(windows.identities, ['dafeiyu.desktop']);
    assert.deepEqual(mac.identities, []);
    assert.deepEqual(linux.identities, ['dafeiyu']);
    assert.equal(windows.software, entry.endsWith('/main.js'));
    assert.equal(mac.software, false);
    assert.equal(linux.software, false);
  });
}

test('后台连续完成一千次请求后不保留超时定时器', async () => {
  const { bridge, requests, timers } = loadEntry('../runtime/electron-helper/main.js', 'linux');
  for (let i = 0; i < 1000; i++) {
    const promise = bridge.request('GET', '/dsh-pet-7340/state');
    const request = requests.at(-1);
    bridge.resolve({ id: request.id, status: 200, body: '{}' });
    assert.equal((await promise).status, 200);
  }
  assert.equal(bridge.pending.size, 0);
  assert.equal(timers.size, 0);
});

test('后台未应答时仍会超时，并忽略迟到的应答', async () => {
  const { bridge, requests, timers } = loadEntry('../runtime/electron-helper/main.js', 'linux');
  const promise = bridge.request('GET', '/dsh-pet-7340/state');
  const rejected = assert.rejects(promise, /bridge request timeout/);
  const callback = timers.values().next().value;
  callback();
  await rejected;
  assert.equal(bridge.pending.size, 0);
  bridge.resolve({ id: requests[0].id, status: 200 });
  assert.equal(bridge.pending.size, 0);
});
