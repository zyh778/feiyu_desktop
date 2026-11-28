/**
 * 构建独立发行包：Windows 便携 EXE 和 Linux amd64 Debian 包。
 *
 * 发行包不是普通网页目录：宿主和透明桌宠 Helper 都需要 Electron，
 * 因此每个平台都把对应的 Electron 运行时和应用资源放进同一个产物。
 */
import { execFileSync } from 'node:child_process';
import { chmodSync, cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { gzipSync } from 'node:zlib';
import { downloadArtifact } from '@electron/get';
import extract from '@electron-internal/extract-zip';

const ROOT = path.resolve(fileURLToPath(new URL('..', import.meta.url)));
const VERSION = JSON.parse(readFileSync(path.join(ROOT, 'package.json'), 'utf8')).version;
const ELECTRON_VERSION = process.env.DSH_PET_ELECTRON_VERSION || '43.3.0';
const MIRROR = process.env.DSH_PET_ELECTRON_MIRROR || 'https://npmmirror.com/mirrors/electron/';
const CACHE = path.join(ROOT, '.cache', 'packaging');
const DIST = path.join(ROOT, 'dist');
const APP_FILES = ['assets', 'desktop', 'lib', 'runtime/electron-helper', 'LICENSE', 'README.md'];
const PACKAGE_DEPENDENCIES = ['@electron-internal', '@electron', 'debug', 'env-paths', 'graceful-fs', 'progress', 'semver', 'sumchecker', 'undici', 'ms', 'koffi'];

/** 返回当前平台 Electron 压缩包解压后的可执行文件名。 */
function electronExecutable(platform) {
  return platform === 'win32' ? 'electron.exe' : 'electron';
}

/** 读取产物内应用根目录，确保不会把源码中的私密配置复制进去。 */
function copyApplication(appRoot, { includeKoffi }) {
  mkdirSync(appRoot, { recursive: true });
  for (const relative of APP_FILES) {
    const source = path.join(ROOT, relative);
    if (existsSync(source)) cpSync(source, path.join(appRoot, relative), { recursive: true });
  }
  const nodeModules = path.join(appRoot, 'node_modules');
  for (const name of PACKAGE_DEPENDENCIES) {
    // koffi 只服务 Linux/X11，原生二进制不能直接放进 asar；没有它时自动走 Electron 光标降级。
    if (name === 'koffi') continue;
    const source = path.join(ROOT, 'node_modules', name);
    if (existsSync(source)) cpSync(source, path.join(nodeModules, name), { recursive: true });
  }
  // Linux 包不携带 Windows 的 koffi 原生二进制；X11 辅助通道会在不可用时降级。
  if (!includeKoffi) rmSync(path.join(nodeModules, '@koromix'), { recursive: true, force: true });
  writeFileSync(path.join(appRoot, 'package.json'), JSON.stringify({
    name: 'dafeiyu-desktop', version: VERSION, private: true, type: 'module', main: 'main.cjs',
  }, null, 2) + '\n');
  // Electron 43 对 ESM 主入口的兼容性依赖启动方式；用 CJS 薄壳稳定加载打包后的 ESM 宿主。
  writeFileSync(path.join(appRoot, 'main.cjs'), [
    "// 打包后的 Electron 总是先加载本入口，按白名单分发桌宠和独立窗口子进程。",
    "const path = require('node:path');",
    "const entry = process.argv[1] ? path.resolve(process.argv[1]) : '';",
    "const windows = ['runtime/electron-helper/main.js', 'desktop/settings-window.cjs', 'desktop/assistant-window.cjs'];",
    "if (windows.some(file => path.resolve(__dirname, file) === entry)) require(entry);",
    "else import('./lib/desktop.js').catch(error => { console.error('大肥鱼启动失败：', error.stack || error); process.exit(1); });",
    '',
  ].join('\n'));
}

/** 使用 Electron 标准 app.asar 布局，避免发行版回退到 default_app.asar。 */
function packApplication(appRoot, output) {
  const asarCli = path.join(ROOT, 'node_modules', '@electron', 'asar', 'bin', 'asar.js');
  if (!existsSync(asarCli)) throw new Error('缺少 @electron/asar，请先执行 npm install');
  execFileSync(process.execPath, [asarCli, 'pack', appRoot, output], { stdio: 'inherit' });
  rmSync(appRoot, { recursive: true, force: true });
}

/** 下载并缓存指定目标平台的 Electron，支持在 Windows 上交叉准备 Linux 运行时。 */
async function ensureElectron(platform) {
  // setup 已准备当前开发平台运行时，直接复用，避免重复下载同一个压缩包。
  const localRuntime = path.join(ROOT, 'runtime', 'electron');
  if (platform === process.platform && process.arch === 'x64' && existsSync(path.join(localRuntime, electronExecutable(platform)))) return localRuntime;
  const cacheDir = path.join(CACHE, `electron-${platform}-x64`);
  const executable = path.join(cacheDir, electronExecutable(platform));
  if (existsSync(executable)) return cacheDir;
  rmSync(cacheDir, { recursive: true, force: true });
  mkdirSync(cacheDir, { recursive: true });
  console.log(`[package] downloading Electron ${ELECTRON_VERSION} (${platform}-x64)`);
  const zip = await downloadArtifact({
    version: `v${ELECTRON_VERSION}`,
    artifactName: 'electron',
    platform,
    arch: 'x64',
    mirrorOptions: { mirror: MIRROR.replace(/\/$/, '') + '/' },
    downloadOptions: { quiet: false },
  });
  await extract(zip, { dir: cacheDir });
  if (!existsSync(executable)) throw new Error(`Electron 解压后缺少 ${executable}`);
  return cacheDir;
}

/** 复制 Electron 运行时和应用目录；宿主自身会作为 Helper 的子进程入口。 */
function createRuntime(runtimeSource, packageRoot, targetPlatform) {
  cpSync(runtimeSource, packageRoot, { recursive: true });
  const executable = path.join(packageRoot, electronExecutable(targetPlatform));
  if (targetPlatform === 'win32') {
    const target = path.join(packageRoot, 'dafeiyu.exe');
    cpSync(path.join(packageRoot, 'electron.exe'), target);
    rmSync(path.join(packageRoot, 'electron.exe'), { force: true });
    return target;
  }
  const target = path.join(packageRoot, 'dafeiyu');
  cpSync(executable, target);
  rmSync(executable, { force: true });
  chmodSync(target, 0o755);
  return target;
}

/** 在固定目录中写入便携包说明，避免用户误把内部 resources 当作源码目录。 */
function writePortableReadme(directory, platform) {
  writeFileSync(path.join(directory, 'README.txt'), [
    '大肥鱼独立桌宠',
    '',
    platform === 'win32' ? '双击 dafeiyu.exe 启动；首次使用可运行 dafeiyu.exe --settings。' : '此目录由 Debian 包安装脚本管理。',
    '用户数据不会写入此目录，Windows 使用 %APPDATA%\\dafeiyu，Linux 使用 ~/.local/share/dafeiyu。',
    `版本：${VERSION}`,
    '',
  ].join('\n'));
}

/** 为 Debian 控制文件计算安装大小（KB），并生成最小可安装元数据。 */
function writeDebianControl(controlRoot, installedRoot) {
  const bytes = walkSize(installedRoot);
  mkdirSync(controlRoot, { recursive: true });
  writeFileSync(path.join(controlRoot, 'control'), [
    'Package: dafeiyu-desktop',
    `Version: ${VERSION}`,
    'Section: games',
    'Priority: optional',
    'Architecture: amd64',
    'Maintainer: PC2005-cloud <noreply@github.com>',
    `Installed-Size: ${Math.ceil(bytes / 1024)}`,
    'Depends: libgtk-3-0, libnss3, libasound2, libgbm1, libxss1, libxtst6, libdrm2, libnotify4, libx11-xcb1',
    'Description: Dafeiyu desktop pet',
    ' Independent transparent desktop pet with configurable AI assistant.',
    '',
  ].join('\n'));
}

/** 递归计算 Debian data.tar.gz 的安装体积。 */
function walkSize(directory) {
  let total = 0;
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const current = path.join(directory, entry.name);
    if (entry.isDirectory()) total += walkSize(current);
    else if (entry.isFile()) total += statSync(current).size;
  }
  return total;
}

/** 写入 POSIX tar 头，跨 Windows 生成 Debian 所需的 Unix 权限位。 */
function tarHeader(name, size, mode, type) {
  const header = Buffer.alloc(512);
  const text = (offset, length, value) => header.write(String(value).slice(0, length - 1), offset, length, 'utf8');
  text(0, 100, name);text(100, 8, mode.toString(8).padStart(7, '0'));text(108, 8, '0');text(116, 8, '0');
  text(124, 12, size.toString(8).padStart(11, '0'));text(136, 12, '0');
  header.fill(0x20, 148, 156);header[156] = type === 'directory' ? 53 : 48;
  text(257, 6, 'ustar');text(263, 2, '00');
  let checksum = 0;for (const byte of header) checksum += byte;
  text(148, 8, checksum.toString(8).padStart(6, '0') + ' ');
  return header;
}

/** 递归写入 gzip tar；mode=644 的 data 包由 Debian postinst 设置关键执行位。 */
function tarGzip(source, output, mode = '644', entries = readdirSync(source)) {
  const chunks = [];
  const append = (relative) => {
    const current = path.join(source, relative);
    const stat = statSync(current);
    const name = relative.replaceAll(path.sep, '/') + (stat.isDirectory() ? '/' : '');
    if (stat.isDirectory()) {
      chunks.push(tarHeader(name, 0, 0o755, 'directory'));
      for (const entry of readdirSync(current)) append(path.join(relative, entry));
      return;
    }
    const data = readFileSync(current);
    const fileMode = path.basename(current) === 'postinst' ? 0o755 : parseInt(mode, 8);
    chunks.push(tarHeader(name, data.length, fileMode, 'file'), data);
    const padding = (512 - (data.length % 512)) % 512;
    if (padding) chunks.push(Buffer.alloc(padding));
  };
  for (const entry of entries) append(entry);
  chunks.push(Buffer.alloc(1024));
  writeFileSync(output, gzipSync(Buffer.concat(chunks), { mtime: 0 }));
}

/** 写入 ar 归档，Debian 包格式只需要三个成员和固定的 60 字节头。 */
function writeAr(output, members) {
  const chunks = [Buffer.from('!<arch>\n')];
  for (const member of members) {
    const data = readFileSync(member.path);
    const name = `${member.name}/`.padEnd(16, ' ');
    const header = `${name}${String(Math.floor(Date.now() / 1000)).padEnd(12, ' ')}${'0'.padEnd(6, ' ')}${'0'.padEnd(6, ' ')}${'100644'.padEnd(8, ' ')}${String(data.length).padEnd(10, ' ')}\x60\n`;
    chunks.push(Buffer.from(header));
    chunks.push(data);
    if (data.length % 2) chunks.push(Buffer.from('\n'));
  }
  writeFileSync(output, Buffer.concat(chunks));
}

/** 组装标准 amd64 Debian 包和桌面菜单入口。 */
async function buildDeb() {
  const runtime = await ensureElectron('linux');
  const stage = path.join(CACHE, 'stage-deb');
  rmSync(stage, { recursive: true, force: true });
  const installRoot = path.join(stage, 'usr', 'lib', 'dafeiyu-desktop');
  const appRoot = path.join(installRoot, 'resources', 'app');
  createRuntime(runtime, installRoot, 'linux');
  copyApplication(appRoot, { includeKoffi: false });
  packApplication(appRoot, path.join(installRoot, 'resources', 'app.asar'));
  chmodSync(path.join(installRoot, 'dafeiyu'), 0o755);
  const desktopDir = path.join(stage, 'usr', 'share', 'applications');
  const iconDir = path.join(stage, 'usr', 'share', 'icons', 'hicolor', '256x256', 'apps');
  mkdirSync(desktopDir, { recursive: true });mkdirSync(iconDir, { recursive: true });
  writeFileSync(path.join(desktopDir, 'dafeiyu.desktop'), [
    '[Desktop Entry]', 'Type=Application', 'Name=大肥鱼', 'Comment=独立透明桌宠 · AI 陪伴',
    'Exec=/usr/lib/dafeiyu-desktop/dafeiyu --settings', 'Icon=dafeiyu', 'Terminal=false',
    'Categories=Game;Amusement;', 'StartupWMClass=dafeiyu', 'StartupNotify=false', '',
  ].join('\n'));
  cpSync(path.join(ROOT, 'assets', 'logo.png'), path.join(iconDir, 'dafeiyu.png'));
  const controlRoot = path.join(stage, 'control');
  const dataRoot = path.join(stage, 'data');
  writeDebianControl(controlRoot, path.join(stage, 'usr'));
  // Windows 生成 tar 时无法保留 Unix 执行位，安装后由 postinst 还原关键程序权限。
  writeFileSync(path.join(controlRoot, 'postinst'), [
    '#!/bin/sh', 'set -e',
    'chmod 0755 /usr/lib/dafeiyu-desktop/dafeiyu /usr/lib/dafeiyu-desktop/chrome_crashpad_handler',
    'chmod 4755 /usr/lib/dafeiyu-desktop/chrome-sandbox',
    'exit 0', '',
  ].join('\n'));
  mkdirSync(dataRoot, { recursive: true });
  const controlTar = path.join(CACHE, 'control.tar.gz');
  const dataTar = path.join(CACHE, 'data.tar.gz');
  tarGzip(controlRoot, controlTar, '755');
  // data 归档保留 usr/ 前缀，安装位置必须与菜单和 postinst 中的绝对路径一致。
  tarGzip(stage, dataTar, '644', ['usr']);
  mkdirSync(DIST, { recursive: true });
  const output = path.join(DIST, `dafeiyu-desktop_${VERSION}_amd64.deb`);
  writeAr(output, [
    { name: 'debian-binary', path: writeTemp('debian-binary', '2.0\n') },
    { name: 'control.tar.gz', path: controlTar },
    { name: 'data.tar.gz', path: dataTar },
  ]);
  return output;
}

/** 写入 Debian ar 的短小临时成员。 */
function writeTemp(name, content) {
  const file = path.join(CACHE, name);
  writeFileSync(file, content);
  return file;
}

/** 组装 Windows x64 便携目录和 ZIP；目录内的 dafeiyu.exe 是可直接运行的 Electron EXE。 */
async function buildWindows() {
  const runtime = await ensureElectron('win32');
  const stage = path.join(DIST, `dafeiyu-${VERSION}-win-x64`);
  rmSync(stage, { recursive: true, force: true });
  mkdirSync(stage, { recursive: true });
  createRuntime(runtime, stage, 'win32');
  const appRoot = path.join(stage, 'resources', 'app');
  copyApplication(appRoot, { includeKoffi: true });
  packApplication(appRoot, path.join(stage, 'resources', 'app.asar'));
  writePortableReadme(stage, 'win32');
  const zip = path.join(DIST, `dafeiyu-desktop_${VERSION}_win-x64-portable.zip`);
  rmSync(zip, { force: true });
  execFileSync('tar', ['-a', '-c', '-f', zip, '-C', DIST, path.basename(stage)], { stdio: 'inherit' });
  return { executable: path.join(stage, 'dafeiyu.exe'), zip };
}

/** 按命令行目标构建一个或两个发行格式。 */
async function main() {
  const target = process.argv[2] || 'all';
  if (!['win', 'deb', 'all'].includes(target)) throw new Error('用法：node scripts/package.mjs [win|deb|all]');
  mkdirSync(DIST, { recursive: true });
  const outputs = [];
  if (target === 'win' || target === 'all') outputs.push(await buildWindows());
  if (target === 'deb' || target === 'all') outputs.push(await buildDeb());
  console.log(JSON.stringify({ version: VERSION, outputs }, null, 2));
}

main().catch(error => { console.error(`[package] ${error.stack || error.message}`); process.exit(1); });
