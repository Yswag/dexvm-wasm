// Offline test for resources embedded in the APK (test/dex/src/test/ProbeSource.java).
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { crc32 } from 'node:zlib';
import { fileURLToPath } from 'node:url';
import { createDexvm } from '../dexvm-host.js';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const WASM = process.env.DEXVM_WASM || path.join(ROOT, 'dist', 'dexvm_bridge.wasm');
const wasmBytes = fs.readFileSync(WASM);
const dex = fs.readFileSync(path.join(ROOT, 'test', 'dex', 'interceptors.dex'));

// Minimal zip with uncompressed entries.
function zip(entries) {
  const files = [];
  const directory = [];
  let offset = 0;
  for (const [entry, content] of Object.entries(entries)) {
    const name = Buffer.from(entry);
    const data = Buffer.from(content);
    const common = Buffer.alloc(26);
    common.writeUInt16LE(20, 0);
    common.writeUInt32LE(crc32(data), 10);
    common.writeUInt32LE(data.length, 14);
    common.writeUInt32LE(data.length, 18);
    common.writeUInt16LE(name.length, 22);
    const file = Buffer.concat([Buffer.from('PK\x03\x04'), common, name, data]);
    const tail = Buffer.alloc(14);
    tail.writeUInt32LE(offset, 10);
    directory.push(Buffer.concat([Buffer.from('PK\x01\x02\x14\x00'), common, tail, name]));
    files.push(file);
    offset += file.length;
  }
  const central = Buffer.concat(directory);
  const end = Buffer.alloc(18);
  end.writeUInt16LE(files.length, 4);
  end.writeUInt16LE(files.length, 6);
  end.writeUInt32LE(central.length, 8);
  end.writeUInt32LE(offset, 12);
  return Buffer.concat([...files, central, Buffer.from('PK\x05\x06'), end]);
}

test('Class.getResource and getResourceAsStream read files embedded in the APK', async () => {
  const requests = [];
  const vm = await createDexvm({
    wasmBytes,
    http: (json) => {
      const { url } = JSON.parse(json);
      requests.push(new URL(url));
      return JSON.stringify({ status: 200, headers: [], bodyBase64: '', finalUrl: url });
    },
  });
  const apk = zip({ 'classes.dex': dex, 'assets/a.txt': 'asset', 'test/b.txt': 'beside' });
  const { handle } = vm.call('open', { apkBase64: apk.toString('base64') });
  const [source] = vm.call('sources', { handle });
  vm.call('popular', { handle, sourceId: source.id, page: 4 });

  // `URL.openStream` on an http(s) URL must not reach the network either.
  assert.equal(requests.length, 1);
  assert.deepEqual(Object.fromEntries(requests[0].searchParams), {
    path: '/assets/a.txt',
    host: '0',
    absolute: 'asset',
    relative: 'beside',
    stream: 'asset',
    relativeStream: 'beside',
    missing: 'true',
    missingStream: 'null',
    network: 'IOException',
  });
});
