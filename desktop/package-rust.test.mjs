import assert from 'node:assert/strict';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { gunzipSync } from 'node:zlib';

import { buildRustDeb, buildRustWindows, readRustVersion } from '../scripts/package-rust.mjs';

function parseArMembers(buffer) {
  assert.equal(buffer.subarray(0, 8).toString('ascii'), '!<arch>\n');
  const members = new Map();
  let offset = 8;
  while (offset + 60 <= buffer.length) {
    const header = buffer.subarray(offset, offset + 60).toString('ascii');
    const name = header.slice(0, 16).trim();
    const size = parseInt(header.slice(48, 58).trim(), 10);
    const bodyStart = offset + 60;
    members.set(name, buffer.subarray(bodyStart, bodyStart + size));
    offset = bodyStart + size + (size % 2);
  }
  return members;
}

function listTarEntries(tarGzBuffer) {
  const tar = gunzipSync(tarGzBuffer);
  const entries = [];
  let offset = 0;
  while (offset + 512 <= tar.length) {
    const header = tar.subarray(offset, offset + 512);
    if (header.every(b => b === 0)) break;
    const name = header.subarray(0, 100).toString('utf8').replace(/\0.*$/, '');
    const prefix = header.subarray(345, 500).toString('utf8').replace(/\0.*$/, '');
    const fullName = prefix ? `${prefix}/${name}` : name;
    const mode = parseInt(header.subarray(100, 108).toString('utf8').replace(/\0.*$/, '').trim(), 8);
    const size = parseInt(header.subarray(124, 136).toString('utf8').replace(/\0.*$/, '').trim() || '0', 8);
    const type = String.fromCharCode(header[156]);
    const linkname = header.subarray(157, 257).toString('utf8').replace(/\0.*$/, '');
    const body = tar.subarray(offset + 512, offset + 512 + size);
    entries.push({ name: fullName, mode, size, type, linkname, body });
    offset += 512 + Math.ceil(size / 512) * 512;
  }
  return entries;
}

test('Rust 混合架构 Windows 便携包与 Linux .deb 布局不包含 Electron/koffi/Python', () => {
  const version = readRustVersion();
  assert.ok(version.length > 0);
  const scratch = mkdtempSync(path.join(tmpdir(), 'dafeiyu-rust-pkg-test-'));
  try {
    const fakeExe = path.join(scratch, 'dafeiyu.exe');
    const fakeDll = path.join(scratch, 'WebView2Loader.dll');
    const fakeElf = path.join(scratch, 'dafeiyu');
    writeFileSync(fakeExe, 'MZ-fake-exe');
    writeFileSync(fakeDll, 'MZ-fake-loader');
    writeFileSync(fakeElf, Buffer.from([0x7f, 0x45, 0x4c, 0x46, 0x02, 0x01, 0x01, 0x00]));

    const win = buildRustWindows({
      outDir: path.join(scratch, 'out-win'),
      binaryPath: fakeExe,
      loaderDllPath: fakeDll,
      version,
      createZip: false,
    });
    assert.ok(existsSync(path.join(win.dir, 'dafeiyu.exe')));
    assert.ok(existsSync(path.join(win.dir, 'WebView2Loader.dll')));
    assert.ok(existsSync(path.join(win.dir, 'assets', 'webm', '待机呼吸休闲.webm')));
    assert.ok(!existsSync(path.join(win.dir, 'resources', 'app.asar')));

    // MSVC 静态链接 WebView2LoaderStatic 时可不附带 WebView2Loader.dll
    const winStatic = buildRustWindows({
      outDir: path.join(scratch, 'out-win-static'),
      binaryPath: fakeExe,
      loaderDllPath: path.join(scratch, 'missing-WebView2Loader.dll'),
      version,
      createZip: false,
    });
    assert.ok(existsSync(path.join(winStatic.dir, 'dafeiyu.exe')));
    assert.ok(!existsSync(path.join(winStatic.dir, 'WebView2Loader.dll')));

    const deb = buildRustDeb({
      outDir: path.join(scratch, 'out-deb'),
      cacheDir: path.join(scratch, 'cache-deb'),
      binaryPath: fakeElf,
      version,
    });
    const members = parseArMembers(readFileSync(deb.deb));
    assert.equal(members.get('debian-binary').toString('ascii'), '2.0\n');

    const controlEntries = listTarEntries(members.get('control.tar.gz'));
    const control = controlEntries.find(e => e.name === 'control');
    const postinst = controlEntries.find(e => e.name === 'postinst');
    assert.ok(control);
    assert.equal(postinst.mode, 0o755);
    const controlText = control.body.toString('utf8');
    assert.match(controlText, /Depends:.*libwebkit2gtk-4\.1-0/);
    assert.match(controlText, /Depends:.*libayatana-appindicator3-1/);
    assert.doesNotMatch(controlText, /python3|koffi|electron/i);

    const dataEntries = listTarEntries(members.get('data.tar.gz'));
    const binEntry = dataEntries.find(e => e.name === 'usr/lib/dafeiyu-desktop/dafeiyu');
    const linkEntry = dataEntries.find(e => e.name === 'usr/bin/dafeiyu');
    const desktopEntry = dataEntries.find(e => e.name === 'usr/share/applications/dafeiyu.desktop');
    assert.equal(binEntry.mode, 0o755);
    assert.equal(linkEntry.type, '2');
    assert.equal(linkEntry.linkname, '../lib/dafeiyu-desktop/dafeiyu');
    assert.ok(desktopEntry.body.toString('utf8').includes('/usr/lib/dafeiyu-desktop/dafeiyu --settings'));
    assert.ok(!dataEntries.some(e => e.name.includes('koffi') || e.name.includes('app.asar') || e.name.includes('chrome-sandbox')));
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
});
