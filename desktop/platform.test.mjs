/** 平台路径及用户级登录项回归；所有写入均使用临时目录。 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createAutostart } from './autostart.mjs';
import { desktopDataDir, electronRelativePath } from './platform.mjs';

/** 临时目录按测试生命周期清理，不访问用户的启动文件夹。 */
function scratch(t) {
  const dir = mkdtempSync(path.join(tmpdir(), 'dafeiyu-platform-'));
  t.after(() => {
    assert.equal(path.dirname(path.resolve(dir)), path.resolve(tmpdir()));
    assert.ok(path.basename(dir).startsWith('dafeiyu-platform-'));
    rmSync(dir, { recursive: true, force: true });
  });
  return dir;
}

test('Windows 数据优先使用 AppData，并忽略 XDG 设置', () => {
  assert.equal(desktopDataDir({ platform: 'win32', home: 'C:\\Users\\test',
    env: { APPDATA: 'D:\\用户 目录\\Roaming', XDG_DATA_HOME: '/linux/data' } }), 'D:\\用户 目录\\Roaming\\dafeiyu');
  assert.equal(desktopDataDir({ platform: 'win32', home: 'C:\\Users\\test', env: {} }), 'C:\\Users\\test\\AppData\\Roaming\\dafeiyu');
});

test('显式数据目录和 Linux 的 XDG 路径保持兼容', () => {
  assert.equal(desktopDataDir({ platform: 'win32', env: { DAFEIYU_DATA_DIR: './custom-data' } }), path.resolve('custom-data'));
  assert.equal(desktopDataDir({ platform: 'linux', home: '/home/test', env: { XDG_DATA_HOME: '/custom/data' } }), '/custom/data/dafeiyu');
  assert.equal(desktopDataDir({ platform: 'linux', home: '/home/test', env: {} }), '/home/test/.local/share/dafeiyu');
});

test('Electron 可执行文件使用目标平台的官方目录布局', () => {
  assert.equal(electronRelativePath('win32'), 'electron.exe');
  assert.equal(electronRelativePath('linux'), 'electron');
  assert.equal(electronRelativePath('darwin'), 'Electron.app/Contents/MacOS/Electron');
});

test('Linux 登录项可以开启、识别并关闭', t => {
  const dir = scratch(t).replaceAll('\\', '/');
  const autostart = createAutostart({ root: dir, platform: 'linux', home: dir, env: { XDG_CONFIG_HOME: dir } });
  assert.equal(autostart.available, true);
  assert.equal(autostart.isEnabled(), false);
  autostart.apply(true);
  assert.equal(autostart.isEnabled(), true);
  assert.match(readFileSync(autostart.file, 'utf8'), /--autostart/);
  autostart.apply(false);
  assert.equal(existsSync(autostart.file), false);
});

test('Linux 打包版登录自启指向打包可执行文件而非 app.asar', t => {
  const dir = scratch(t).replaceAll('\\', '/');
  const autostart = createAutostart({
    root: '/usr/lib/dafeiyu-desktop/resources/app.asar',
    platform: 'linux',
    home: dir,
    env: { XDG_CONFIG_HOME: dir },
    packaged: true,
    execPath: '/usr/lib/dafeiyu-desktop/dafeiyu',
  });
  autostart.apply(true);
  const content = readFileSync(autostart.file, 'utf8');
  assert.match(content, /Exec="\/usr\/lib\/dafeiyu-desktop\/dafeiyu" --autostart/);
  assert.doesNotMatch(content, /app\.asar/);
  autostart.apply(false);
  assert.equal(existsSync(autostart.file), false);
});

test('Windows 打包版登录自启优先使用解包脚本并传入可执行文件路径', { skip: process.platform !== 'win32' }, t => {
  const dir = scratch(t);
  const resources = path.join(dir, 'resources');
  const asarRoot = path.join(resources, 'app.asar');
  const unpackedScript = path.join(resources, 'app.asar.unpacked', 'desktop', 'windows-shortcut.ps1');
  mkdirSync(path.dirname(unpackedScript), { recursive: true });
  writeFileSync(unpackedScript, '# unpacked stub\n');
  const exe = path.join(dir, 'dafeiyu.exe');
  let invocation;
  const autostart = createAutostart({
    root: asarRoot,
    platform: 'win32',
    env: { APPDATA: dir },
    packaged: true,
    execPath: exe,
    run(command, args, options) {
      invocation = { command, args, options };
      writeFileSync(autostart.file, Buffer.from('X-Dafeiyu-Autostart=true', 'utf16le'));
    },
  });
  autostart.apply(true);
  assert.equal(invocation.args[invocation.args.indexOf('-File') + 1], unpackedScript);
  assert.equal(invocation.args[invocation.args.indexOf('-ExecutablePath') + 1], exe);
  assert.equal(invocation.args.at(-1), '-Autostart');
  autostart.apply(false);
});

test('同名外部登录项不会被开启或关闭操作覆盖', t => {
  const dir = scratch(t).replaceAll('\\', '/');
  const autostart = createAutostart({ root: dir, platform: 'linux', home: dir, env: { XDG_CONFIG_HOME: dir } });
  mkdirSync(path.dirname(autostart.file), { recursive: true });
  writeFileSync(autostart.file, 'another application');
  assert.throws(() => autostart.apply(true), /同名登录项/);
  autostart.apply(false);
  assert.equal(readFileSync(autostart.file, 'utf8'), 'another application');
});

test('不支持的系统无法误报为已开启登录自启', () => {
  const autostart = createAutostart({ root: '/app', platform: 'darwin', home: '/home/test', env: {} });
  assert.equal(autostart.available, false);
  assert.equal(autostart.isEnabled(), false);
  assert.equal(autostart.apply(false), false);
  assert.throws(() => autostart.apply(true), /暂不支持/);
});

test('Windows 登录项以独立参数传递中文、空格和特殊字符路径', { skip: process.platform !== 'win32' }, t => {
  const dir = scratch(t);
  const root = 'D:\\中文 目录 & $test\\大肥鱼';
  let invocation;
  const autostart = createAutostart({ root, platform: 'win32', env: { APPDATA: dir },
    // 替身只创建带描述标记的文件，验证真实命令边界而不启动 PowerShell。
    run(command, args, options) {
      invocation = { command, args, options };
      writeFileSync(autostart.file, Buffer.from('X-Dafeiyu-Autostart=true', 'utf16le'));
    },
  });
  autostart.apply(true);
  assert.equal(autostart.isEnabled(), true);
  assert.equal(invocation.args[invocation.args.indexOf('-ProjectRoot') + 1], root);
  assert.equal(invocation.args.at(-1), '-Autostart');
  assert.equal(invocation.options.windowsHide, true);
  autostart.apply(false);
  assert.equal(existsSync(autostart.file), false);
});

test('Windows 原生快捷方式的描述与启动参数可以正确保存', { skip: process.platform !== 'win32' }, t => {
  const dir = scratch(t);
  const root = fileURLToPath(new URL('..', import.meta.url));
  const autostart = createAutostart({ root, platform: 'win32', env: { APPDATA: dir } });
  autostart.apply(true);
  assert.equal(autostart.isEnabled(), true);
  assert.ok(readFileSync(autostart.file).includes(Buffer.from('--autostart', 'utf16le')));
  autostart.apply(false);
  assert.equal(existsSync(autostart.file), false);
});
