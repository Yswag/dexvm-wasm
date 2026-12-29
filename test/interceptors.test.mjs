// Offline tests for the OkHttp interceptor chain (test/dex/src/test/ProbeSource.java).
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { createDexvm } from '../dexvm-host.js';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const WASM = process.env.DEXVM_WASM || path.join(ROOT, 'dist', 'dexvm_bridge.wasm');
const wasmBytes = fs.readFileSync(WASM);
const dex = fs.readFileSync(path.join(ROOT, 'test', 'dex', 'interceptors.dex')).toString('base64');

// Runs one scenario and returns the requests to each path, as header counts.
async function run(page) {
  const seen = [];
  const vm = await createDexvm({
    wasmBytes,
    http: (json) => {
      const { url, headers } = JSON.parse(json);
      const count = (name) => headers.filter(([k]) => k === name).length;
      const { pathname, searchParams } = new URL(url);
      seen.push({ path: pathname, query: Object.fromEntries(searchParams), app: count('X-App'), net: count('X-Net') });
      return JSON.stringify({ status: 200, headers: [], bodyBase64: '', finalUrl: url });
    },
  });
  const { handle } = vm.call('open', { apkBase64: dex });
  const [source] = vm.call('sources', { handle });
  vm.call('popular', { handle, sourceId: source.id, page });
  assert.equal(seen.pop().path, '/done');
  return seen;
}

test('proceeding twice runs the later interceptors each time without repeating headers', async () => {
  const seen = await run(1);
  assert.equal(seen.length, 2);
  for (const request of seen) assert.deepEqual([request.app, request.net], [1, 1]);
});

test('newBuilder() keeps application and network interceptors in their own lists', async () => {
  const [request, ...rest] = await run(2);
  assert.equal(rest.length, 0);
  assert.deepEqual(request.query, { app: 'truefalse', net: 'falsetrue', nets: '1' });
  assert.deepEqual([request.app, request.net], [1, 1]);
});

test('remove() on a copy leaves the original client alone', async () => {
  const [copy, original] = await run(3);
  assert.deepEqual([copy.path, copy.app, copy.net], ['/copy', 0, 0]);
  assert.deepEqual([original.path, original.app, original.net], ['/original', 1, 1]);
});
