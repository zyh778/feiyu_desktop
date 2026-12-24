/**
 * Rust 混合架构跨平台发行打包脚本：
 * - Windows x64 便携目录 + ZIP（dafeiyu.exe + 可选 WebView2Loader.dll + assets/，零 Electron）
 * - Linux amd64 Debian .deb（/usr/lib/dafeiyu-desktop/dafeiyu + assets/ + /usr/bin/dafeiyu 软链，零 Electron/koffi/Python）
 */
import { createHash } from 'node:crypto';
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import * as zlib from 'node:zlib';

import { tarGzip, writeAr } from './package.mjs';

const ALREADY_COMPRESSED_EXTS = new Set(['.webm', '.png', '.jpg', '.jpeg', '.webp', '.zip', '.gz']);

let crc32Table;
function computeCrc32(buf) {
  if (typeof zlib.crc32 === 'function') return zlib.crc32(buf) >>> 0;
  if (!crc32Table) {
    crc32Table = new Uint32Array(256);
    for (let i = 0; i < 256; i++) {
      let c = i;
      for (let k = 0; k < 8; k++) c = (c & 1) ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1);
      crc32Table[i] = c >>> 0;
    }
  }
  let crc = 0xffffffff;
  for (let i = 0; i < buf.length; i++) crc = crc32Table[(crc ^ buf[i]) & 0xff] ^ (crc >>> 8);
  return (crc ^ 0xffffffff) >>> 0;
}

/** 跨平台纯 Node UTF-8 ZIP 打包（置 UTF-8 标志位 0x0800，避免英文区域 Windows bsdtar 中文路径转码失败）。 */
export function writeZipDir(sourceDir, outputZip, rootEntryName = path.basename(sourceDir)) {
  const localParts = [];
  const centralParts = [];
  let offset = 0;
  let entryCount = 0;

  const appendDir = (dirPath, zipPrefix) => {
    const entries = readdirSync(dirPath, { withFileTypes: true })
      .sort((a, b) => a.name.localeCompare(b.name, 'en'));
    for (const entry of entries) {
      const fullPath = path.join(dirPath, entry.name);
      const entryName = `${zipPrefix}/${entry.name}`;
      if (entry.isDirectory()) {
        appendDir(fullPath, entryName);
      } else if (entry.isFile()) {
        const raw = readFileSync(fullPath);
        const crc = computeCrc32(raw);
        const ext = path.extname(entry.name).toLowerCase();
        let method = 0;
        let payload = raw;
        if (!ALREADY_COMPRESSED_EXTS.has(ext) && raw.length > 0) {
          const deflated = zlib.deflateRawSync(raw, { level: 6 });
          if (deflated.length < raw.length) {
            method = 8;
            payload = deflated;
          }
        }
        const nameBuf = Buffer.from(entryName, 'utf8');

        const local = Buffer.alloc(30);
        local.writeUInt32LE(0x04034b50, 0);
        local.writeUInt16LE(20, 4);
        local.writeUInt16LE(0x0800, 6);
        local.writeUInt16LE(method, 8);
        local.writeUInt16LE(0, 10);
        local.writeUInt16LE(0x0021, 12);
        local.writeUInt32LE(crc, 14);
        local.writeUInt32LE(payload.length, 18);
        local.writeUInt32LE(raw.length, 22);
        local.writeUInt16LE(nameBuf.length, 26);
        local.writeUInt16LE(0, 28);
        localParts.push(local, nameBuf, payload);

        const central = Buffer.alloc(46);
        central.writeUInt32LE(0x02014b50, 0);
        central.writeUInt16LE((3 << 8) | 20, 4);
        central.writeUInt16LE(20, 6);
        central.writeUInt16LE(0x0800, 8);
        central.writeUInt16LE(method, 10);
        central.writeUInt16LE(0, 12);
        central.writeUInt16LE(0x0021, 14);
        central.writeUInt32LE(crc, 16);
        central.writeUInt32LE(payload.length, 20);
        central.writeUInt32LE(raw.length, 24);
        central.writeUInt16LE(nameBuf.length, 28);
        central.writeUInt16LE(0, 30);
        central.writeUInt16LE(0, 32);
        central.writeUInt16LE(0, 34);
        central.writeUInt16LE(0, 36);
        central.writeUInt32LE(0, 38);
        central.writeUInt32LE(offset, 42);
        centralParts.push(central, nameBuf);

        offset += 30 + nameBuf.length + payload.length;
        entryCount += 1;
      }
    }
  };

  appendDir(sourceDir, rootEntryName.replaceAll('\\', '/'));
  const centralSize = centralParts.reduce((sum, b) => sum + b.length, 0);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0);
  eocd.writeUInt16LE(0, 4);
  eocd.writeUInt16LE(0, 6);
  eocd.writeUInt16LE(entryCount, 8);
  eocd.writeUInt16LE(entryCount, 10);
  eocd.writeUInt32LE(centralSize, 12);
  eocd.writeUInt32LE(offset, 16);
  eocd.writeUInt16LE(0, 20);

  mkdirSync(path.dirname(outputZip), { recursive: true });
  writeFileSync(outputZip, Buffer.concat([...localParts, ...centralParts, eocd]));
}

const ROOT = path.resolve(fileURLToPath(new URL('..', import.meta.url)));
const DIST = path.join(ROOT, 'dist');
const CACHE = path.join(ROOT, '.cache', 'packaging-rust');

/** 从 Cargo.toml 读取 Rust 工作区版本号。 */
export function readRustVersion(rootDir = ROOT) {
  const cargoToml = readFileSync(path.join(rootDir, 'Cargo.toml'), 'utf8');
  const match = cargoToml.match(/\[workspace\.package\][\s\S]*?version\s*=\s*"([^"]+)"/);
  if (!match) throw new Error('无法从 Cargo.toml 读取 workspace.package.version');
  return match[1];
}

function walkSize(directory) {
  let total = 0;
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const current = path.join(directory, entry.name);
    if (entry.isDirectory()) total += walkSize(current);
    else if (entry.isFile()) total += statSync(current).size;
  }
  return total;
}

export function sha256File(filePath) {
  return createHash('sha256').update(readFileSync(filePath)).digest('hex');
}

/** 生成 Rust 混合架构的 Debian control 元数据（零 Electron / koffi / Python 依赖）。 */
export function writeRustDebianControl(controlRoot, installedRoot, version) {
  const bytes = walkSize(installedRoot);
  mkdirSync(controlRoot, { recursive: true });
  writeFileSync(path.join(controlRoot, 'control'), [
    'Package: dafeiyu-desktop',
    `Version: ${version}`,
    'Section: games',
    'Priority: optional',
    'Architecture: amd64',
    'Maintainer: dafeiyu-desktop <noreply@github.com>',
    `Installed-Size: ${Math.ceil(bytes / 1024)}`,
    'Depends: libgtk-3-0, libwebkit2gtk-4.1-0, libayatana-appindicator3-1, libx11-6, libxext6',
    'Description: Dafeiyu desktop pet (Rust hybrid native)',
    ' Single-process native transparent desktop pet with on-demand WebView settings and AI assistant.',
    '',
  ].join('\n'));
}

/** 组装 Windows x64 Rust 便携包与 ZIP。 */
export function buildRustWindows({
  rootDir = ROOT,
  outDir = DIST,
  binaryPath = path.join(rootDir, 'target', 'release', 'dafeiyu.exe'),
  loaderDllPath = path.join(rootDir, 'target', 'release', 'WebView2Loader.dll'),
  version = readRustVersion(rootDir),
  createZip = true,
} = {}) {
  if (!existsSync(binaryPath)) throw new Error(`缺少 Windows Rust 可执行文件：${binaryPath}`);

  const stage = path.join(outDir, `dafeiyu-rust-${version}-win-x64`);
  rmSync(stage, { recursive: true, force: true });
  mkdirSync(stage, { recursive: true });

  cpSync(binaryPath, path.join(stage, 'dafeiyu.exe'));
  // MSVC 构建默认静态链接 WebView2LoaderStatic.lib，仅在 GNU/动态链接产物存在时随包附带 DLL
  const hasLoaderDll = Boolean(loaderDllPath && existsSync(loaderDllPath));
  if (hasLoaderDll) {
    cpSync(loaderDllPath, path.join(stage, 'WebView2Loader.dll'));
  }
  cpSync(path.join(rootDir, 'assets'), path.join(stage, 'assets'), { recursive: true });
  for (const doc of ['LICENSE', 'README.md']) {
    const src = path.join(rootDir, doc);
    if (existsSync(src)) cpSync(src, path.join(stage, doc));
  }
  writeFileSync(path.join(stage, 'README.txt'), [
    '大肥鱼独立桌宠（Rust 原生混合版）',
    '',
    '双击 dafeiyu.exe 启动；首次使用可运行 dafeiyu.exe --settings 打开设置页。',
    '用户数据写入 %APPDATA%\\dafeiyu（与 Electron 1.3.2 数据目录 100% 兼容）。',
    `版本：${version}`,
    '',
  ].join('\n'));

  const result = {
    dir: stage,
    executable: path.join(stage, 'dafeiyu.exe'),
    exeSizeBytes: statSync(path.join(stage, 'dafeiyu.exe')).size,
    totalBytes: walkSize(stage),
  };

  if (createZip) {
    const zip = path.join(outDir, `dafeiyu-desktop-rust_${version}_win-x64-portable.zip`);
    rmSync(zip, { force: true });
    writeZipDir(stage, zip, path.basename(stage));
    result.zip = zip;
    result.zipBytes = statSync(zip).size;
    result.zipSha256 = sha256File(zip);
  }
  return result;
}

/** 组装 Linux amd64 Rust Debian .deb 包（支持提供交叉编译或 Linux 原生构建好的 ELF 路径）。 */
export function buildRustDeb({
  rootDir = ROOT,
  outDir = DIST,
  cacheDir = CACHE,
  binaryPath = path.join(rootDir, 'target', 'release', 'dafeiyu'),
  version = readRustVersion(rootDir),
} = {}) {
  if (!existsSync(binaryPath)) {
    throw new Error(`缺少 Linux Rust 可执行文件：${binaryPath}（请在 Linux 宿主执行 cargo build --release --bin dafeiyu 或通过 --linux-bin 指定）`);
  }

  const stage = path.join(cacheDir, 'stage-deb');
  rmSync(stage, { recursive: true, force: true });
  const installRoot = path.join(stage, 'usr', 'lib', 'dafeiyu-desktop');
  const desktopDir = path.join(stage, 'usr', 'share', 'applications');
  const iconDir = path.join(stage, 'usr', 'share', 'icons', 'hicolor', '512x512', 'apps');
  mkdirSync(installRoot, { recursive: true });
  mkdirSync(path.join(stage, 'usr', 'bin'), { recursive: true });
  mkdirSync(desktopDir, { recursive: true });
  mkdirSync(iconDir, { recursive: true });

  cpSync(binaryPath, path.join(installRoot, 'dafeiyu'));
  cpSync(path.join(rootDir, 'assets'), path.join(installRoot, 'assets'), { recursive: true });
  for (const doc of ['LICENSE', 'README.md']) {
    const src = path.join(rootDir, doc);
    if (existsSync(src)) cpSync(src, path.join(installRoot, doc));
  }
  cpSync(path.join(rootDir, 'assets', 'logo.png'), path.join(iconDir, 'dafeiyu.png'));

  writeFileSync(path.join(desktopDir, 'dafeiyu.desktop'), [
    '[Desktop Entry]',
    'Type=Application',
    'Name=大肥鱼',
    'Comment=独立透明桌宠 · AI 陪伴（Rust 原生混合版）',
    'Exec=/usr/lib/dafeiyu-desktop/dafeiyu --settings',
    // 菜单直接使用随包图片，主题图标仍供桌面环境按应用名查找。
    'Icon=/usr/lib/dafeiyu-desktop/assets/logo.png',
    'Terminal=false',
    'Categories=Game;Amusement;',
    'StartupWMClass=Dafeiyu',
    'StartupNotify=false',
    '',
  ].join('\n'));

  const controlRoot = path.join(stage, 'control');
  writeRustDebianControl(controlRoot, path.join(stage, 'usr'), version);
  // 安装、升级和移除后刷新桌面缓存，精简系统没有相应命令时仍能安装。
  const refreshDesktop = [
    '#!/bin/sh',
    'command -v update-desktop-database >/dev/null && update-desktop-database -q /usr/share/applications',
    'command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -f -t /usr/share/icons/hicolor',
    'command -v xdg-desktop-menu >/dev/null && xdg-desktop-menu forceupdate --mode system',
    'exit 0',
    '',
  ].join('\n');
  writeFileSync(path.join(controlRoot, 'postinst'), refreshDesktop);
  writeFileSync(path.join(controlRoot, 'postrm'), refreshDesktop);

  mkdirSync(cacheDir, { recursive: true });
  const controlTar = path.join(cacheDir, 'control.tar.gz');
  const dataTar = path.join(cacheDir, 'data.tar.gz');
  const debianBinary = path.join(cacheDir, 'debian-binary');
  writeFileSync(debianBinary, '2.0\n');

  tarGzip(controlRoot, controlTar, {
    modeFor: name => name === 'postinst' || name === 'postrm' ? 0o755 : 0o644,
  });
  tarGzip(stage, dataTar, {
    entries: ['usr'],
    modeFor: name => name === 'usr/lib/dafeiyu-desktop/dafeiyu' ? 0o755 : 0o644,
    symlinks: [{ name: 'usr/bin/dafeiyu', target: '../lib/dafeiyu-desktop/dafeiyu' }],
  });

  mkdirSync(outDir, { recursive: true });
  const output = path.join(outDir, `dafeiyu-desktop-rust_${version}_amd64.deb`);
  writeAr(output, [
    { name: 'debian-binary', path: debianBinary },
    { name: 'control.tar.gz', path: controlTar },
    { name: 'data.tar.gz', path: dataTar },
  ]);

  return {
    deb: output,
    debBytes: statSync(output).size,
    debSha256: sha256File(output),
  };
}

function parseArg(flag) {
  const idx = process.argv.indexOf(flag);
  return idx >= 0 && idx + 1 < process.argv.length ? process.argv[idx + 1] : undefined;
}

async function main() {
  const target = process.argv[2] || 'win';
  if (!['win', 'deb', 'all'].includes(target)) {
    throw new Error('用法：node scripts/package-rust.mjs [win|deb|all] [--win-bin path] [--linux-bin path]');
  }
  const version = readRustVersion();
  const outputs = [];
  if (target === 'win' || target === 'all') {
    outputs.push(buildRustWindows({
      binaryPath: parseArg('--win-bin'),
      version,
    }));
  }
  if (target === 'deb' || target === 'all') {
    outputs.push(buildRustDeb({
      binaryPath: parseArg('--linux-bin'),
      version,
    }));
  }
  console.log(JSON.stringify({ version, runtime: 'rust-hybrid', outputs }, null, 2));
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch(error => {
    console.error(`[package-rust] ${error.stack || error.message}`);
    process.exit(1);
  });
}
