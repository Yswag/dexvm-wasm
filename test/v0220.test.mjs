// Offline regression tests for v0.2.20.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { createDexvm } from '../dexvm-host.js';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const WASM = process.env.DEXVM_WASM || path.join(ROOT, 'dist', 'dexvm_bridge.wasm');
const FIXTURES = path.join(ROOT, 'test', 'fixtures');
const wasmBytes = fs.readFileSync(WASM);
const UA =
  'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36';

test('cookies op: detailed export/import preserves attributes and legacy format still works', async () => {
  const vm = await createDexvm({ wasmBytes, http: () => '{}' });
  vm.call('cookies', { clear: true });
  const now = Math.floor(Date.now() / 1000);
  vm.call('cookies', {
    import: [
      { name: 'a', value: '1', domain: 'example.com', hostOnly: false, path: '/a', secure: false, expires: now + 3600 },
      { name: 'a', value: '2', domain: 'example.com', hostOnly: true, path: '/', secure: true, expires: null },
      { name: 'old', value: 'x', domain: 'example.com', hostOnly: false, path: '/', secure: false, expires: now - 10 },
    ],
  });
  const detailed = vm.call('cookies', { detailed: true }).cookies;
  assert.equal(detailed.length, 2);
  const scoped = detailed.find((c) => c.path === '/a');
  assert.equal(scoped.hostOnly, false);
  assert.equal(scoped.secure, false);
  assert.equal(scoped.expires, now + 3600);
  const hostOnly = detailed.find((c) => c.path === '/');
  assert.equal(hostOnly.hostOnly, true);
  assert.equal(hostOnly.secure, true);
  assert.equal(hostOnly.expires, null);

  // Legacy export shape is unchanged.
  const legacy = vm.call('cookies', {}).cookies;
  assert.deepEqual(legacy, {
    '.example.com': { a: '1' },
    'example.com': { a: '2' },
  });

  // Detailed re-import restores path/secure/expiry exactly.
  vm.call('cookies', { clear: true });
  vm.call('cookies', { import: { cookies: detailed } });
  assert.equal(vm.call('cookies', { get: 'https://example.com/a/x' }).cookie, 'a=1; a=2');
  assert.equal(vm.call('cookies', { get: 'https://example.com/' }).cookie, 'a=2');
  assert.equal(vm.call('cookies', { get: 'http://example.com/a' }).cookie, 'a=1');

  // Legacy import still creates domain-scoped cookies from a leading dot.
  vm.call('cookies', { clear: true });
  vm.call('cookies', { import: { '.foo.com': { k: 'v' } } });
  assert.equal(vm.call('cookies', { get: 'https://sub.foo.com/' }).cookie, 'k=v');
});

test('wnacg filters: ArraysKt.plus keeps the Pair[] array type', async () => {
  const vm = await createDexvm({ wasmBytes, http: () => '{}' });
  const { handle } = vm.call('open', {
    apkBase64: fs.readFileSync(path.join(FIXTURES, 'tachiyomi-zh.wnacg-v1.6.9.apk')).toString('base64'),
    defaultUserAgent: UA,
  });
  const [source] = vm.call('sources', { handle });
  const filters = vm.call('filters', { handle, sourceId: source.id });
  assert.ok(Array.isArray(filters));
  assert.ok(filters.length > 0);
});
