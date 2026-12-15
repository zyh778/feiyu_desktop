/** 验证 Linux 打包归档结构、koffi/托盘解包规则、install.sh 与版本号一致性。 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';
import { gunzipSync } from 'node:zlib';
import {
  ASAR_UNPACK_PATTERN,
  copyKoffiJs,
  extractTarEntry,
  tarGzip,
  tarHeader,
  writeAr,
  writeDebianControl,
} from '../scripts/package.mjs';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const require = createRequire(import.meta.url);

function scratch(t) {
  const dir = mkdtempSync(path.join(tmpdir(), 'dafeiyu-package-test-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

/** 解析 USTAR tar 中全部条目的名称、类型、权限和软链目标。 */
function listTarEntries(tgzPath) {
  const tar = gunzipSync(readFileSync(tgzPath));
  const entries = [];
  let offset = 0;
  while (offset + 512 <= tar.length) {
    const header = tar.subarray(offset, offset + 512);
    if (header.every(byte => byte === 0)) break;
    const name = header.subarray(0, 100).toString('utf8').replace(/\0.*$/, '');
    const mode = parseInt(header.subarray(100, 108).toString('utf8').replace(/\0.*$/, '').trim(), 8);
    const size = parseInt(header.subarray(124, 136).toString('utf8').replace(/\0.*$/, '').trim() || '0', 8);
    const type = String.fromCharCode(header[156]);
    const linkname = header.subarray(157, 257).toString('utf8').replace(/\0.*$/, '');
    const prefix = header.subarray(345, 500).toString('utf8').replace(/\0.*$/, '');
    entries.push({ name: prefix ? `${prefix}/${name}` : name, mode, size, type, linkname });
    offset += 512 + Math.ceil(size / 512) * 512;
  }
  return entries;
}

test('Debian control 使用当前 package.json 版本并声明 Ayatana 托盘推荐依赖', t => {
  const dir = scratch(t);
  const installed = path.join(dir, 'usr');
  mkdirSync(installed, { recursive: true });
  writeFileSync(path.join(installed, 'dummy.bin'), Buffer.alloc(4096));
  const controlRoot = path.join(dir, 'control');
  writeDebianControl(controlRoot, installed);
  const pkg = JSON.parse(readFileSync(path.join(ROOT, 'package.json'), 'utf8'));
  const control = readFileSync(path.join(controlRoot, 'control'), 'utf8');
  assert.match(control, new RegExp(`^Version: ${pkg.version.replaceAll('.', '\\.')}$`, 'm'));
  assert.match(control, /^Recommends: .*gir1\.2-ayatanaappindicator3-0\.1/m);
});

test('tarHeader 支持 USTAR 长路径拆分、权限位与软链接条目', () => {
  const longPath = 'usr/lib/dafeiyu-desktop/resources/app.asar.unpacked/runtime/electron-helper/subdir/very-long-linux-helper-script.py';
  const header = tarHeader(longPath, 12, 0o755, 'file');
  const name = header.subarray(0, 100).toString('utf8').replace(/\0.*$/, '');
  const prefix = header.subarray(345, 500).toString('utf8').replace(/\0.*$/, '');
  assert.equal(`${prefix}/${name}`, longPath);
  const symlink = tarHeader('usr/bin/dafeiyu', 0, 0o777, 'symlink', '../lib/dafeiyu-desktop/dafeiyu');
  assert.equal(String.fromCharCode(symlink[156]), '2');
  assert.equal(symlink.subarray(157, 257).toString('utf8').replace(/\0.*$/, ''), '../lib/dafeiyu-desktop/dafeiyu');
});

test('tarGzip、extractTarEntry 与 writeAr 输出符合 Debian deb(5) 规范', t => {
  const dir = scratch(t);
  const stage = path.join(dir, 'stage');
  mkdirSync(path.join(stage, 'usr', 'lib', 'dafeiyu-desktop'), { recursive: true });
  mkdirSync(path.join(stage, 'usr', 'bin'), { recursive: true });
  writeFileSync(path.join(stage, 'usr', 'lib', 'dafeiyu-desktop', 'dafeiyu'), 'ELF');
  writeFileSync(path.join(stage, 'usr', 'lib', 'dafeiyu-desktop', 'README.txt'), 'hello');
  const dataTar = path.join(dir, 'data.tar.gz');
  tarGzip(stage, dataTar, {
    entries: ['usr'],
    modeFor: name => name.endsWith('/dafeiyu') ? 0o755 : 0o644,
    symlinks: [{ name: 'usr/bin/dafeiyu', target: '../lib/dafeiyu-desktop/dafeiyu' }],
  });
  const entries = listTarEntries(dataTar);
  assert.equal(entries.find(e => e.name === 'usr/lib/dafeiyu-desktop/dafeiyu')?.mode, 0o755);
  assert.equal(entries.find(e => e.name === 'usr/lib/dafeiyu-desktop/README.txt')?.mode, 0o644);
  assert.deepEqual(
    entries.find(e => e.name === 'usr/bin/dafeiyu'),
    { name: 'usr/bin/dafeiyu', mode: 0o777, size: 0, type: '2', linkname: '../lib/dafeiyu-desktop/dafeiyu' },
  );
  assert.equal(extractTarEntry(readFileSync(dataTar), 'dafeiyu-desktop/dafeiyu')?.toString('utf8'), 'ELF');

  const debBinary = path.join(dir, 'debian-binary');
  writeFileSync(debBinary, '2.0\n');
  const debOut = path.join(dir, 'test.deb');
  writeAr(debOut, [{ name: 'debian-binary', path: debBinary }, { name: 'data.tar.gz', path: dataTar }]);
  const arText = readFileSync(debOut, 'latin1');
  assert.ok(arText.startsWith('!<arch>\ndebian-binary   '));
  assert.ok(!arText.includes('debian-binary/'));
});

test('copyKoffiJs 仅打包运行期 JS 且 ASAR 解包规则覆盖外部脚本和托盘图标', t => {
  const dir = scratch(t);
  const dest = path.join(dir, 'koffi');
  assert.equal(copyKoffiJs(ROOT, dest), true);
  assert.equal(existsSync(path.join(dest, 'index.cjs')), true);
  assert.equal(existsSync(path.join(dest, 'src', 'koffi', 'src', 'static.cjs')), true);
  assert.equal(existsSync(path.join(dest, 'lib')), false);

  const asarRequire = createRequire(path.join(ROOT, 'node_modules/@electron/asar/package.json'));
  const minimatch = asarRequire('minimatch');
  const samples = [
    '/stage/runtime/electron-helper/tray-appindicator.py',
    '/stage/assets/tray-icon.png',
    '/stage/desktop/windows-shortcut.ps1',
    ...(process.platform === 'win32'
      ? [
          'C:\\stage\\runtime\\electron-helper\\tray-appindicator.py',
          'C:\\stage\\assets\\tray-icon.png',
          'C:\\stage\\desktop\\windows-shortcut.ps1',
        ]
      : []),
  ];
  for (const sample of samples) {
    assert.equal(minimatch(sample, ASAR_UNPACK_PATTERN, { matchBase: true }), true, `未命中解包规则：${sample}`);
  }
  assert.equal(minimatch('/stage/lib/desktop.js', ASAR_UNPACK_PATTERN, { matchBase: true }), false);
});

test('electron-helper 外部进程路径在 app.asar 下优先解析到 app.asar.unpacked', t => {
  const dir = scratch(t);
  const unpacked = path.join(dir, 'resources', 'app.asar.unpacked', 'runtime', 'electron-helper', 'tray-appindicator.py');
  mkdirSync(path.dirname(unpacked), { recursive: true });
  writeFileSync(unpacked, '# tray\n');
  const packed = path.join(dir, 'resources', 'app.asar', 'runtime', 'electron-helper', 'tray-appindicator.py');
  const mainFile = path.join(ROOT, 'runtime/electron-helper/main.js');
  const localRequire = createRequire(mainFile);
  const app = {
    setName() {}, setDesktopName() {}, setPath() {}, on() {},
    disableHardwareAcceleration() {}, getPath: () => dir,
    whenReady: () => ({ then() {} }), commandLine: { appendSwitch() {} },
  };
  const context = {
    require: name => name === 'electron' ? { app } : localRequire(name),
    __filename: mainFile, __dirname: path.dirname(mainFile), console,
    process: { platform: 'linux', env: { DSH_PET_FORCE_DSF: '0' }, stdout: { on() {}, write() {} }, stderr: { on() {}, write() {} } },
    setTimeout, clearTimeout,
  };
  vm.runInNewContext(readFileSync(mainFile, 'utf8') + '\nthis.unpackedAssetPath = unpackedAssetPath;', context, { filename: mainFile });
  assert.equal(context.unpackedAssetPath(packed), unpacked);
  assert.equal(context.unpackedAssetPath('/plain/path/tray-appindicator.py'), '/plain/path/tray-appindicator.py');
});

test('install.sh 检查运行时且不整目录复制开发垃圾', () => {
  const script = readFileSync(path.join(ROOT, 'install.sh'), 'utf8');
  assert.match(script, /runtime\/electron\/electron/);
  assert.match(script, /lib\/desktop\.js/);
  assert.doesNotMatch(script, /cp -a "\$DAFEIYU_SOURCE\/\."/);
});

test('各处静态版本号与 package.json 保持一致', () => {
  const pkg = JSON.parse(readFileSync(path.join(ROOT, 'package.json'), 'utf8'));
  const lock = JSON.parse(readFileSync(path.join(ROOT, 'package-lock.json'), 'utf8'));
  const settingsHtml = readFileSync(path.join(ROOT, 'desktop/settings.html'), 'utf8');
  assert.equal(lock.version, pkg.version);
  assert.equal(lock.packages[''].version, pkg.version);
  assert.match(settingsHtml, new RegExp(`id="app-version">${pkg.version.replaceAll('.', '\\.')}<`));
  assert.match(settingsHtml, new RegExp(`id="footer-version">${pkg.version.replaceAll('.', '\\.')}<`));
});
