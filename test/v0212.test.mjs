// Offline unit & regression tests for v0.2.12:
// 1. android.preference.PreferenceManager.getDefaultSharedPreferences (all.mangadex zh-Hant latest).
// 2. zh.jinmantiantang (v1.6.66) popular / latest / search:
//    - Lokhttp3/HttpUrl$Builder;.<init>()V
//    - Ljava/util/concurrent/CancellationException;
//    - Ljavax/crypto/Cipher;::init(ILjava/security/Key;Ljava/security/spec/AlgorithmParameterSpec;)V with null params (AES/ECB)
// 3. DexvmError.javaStack populated on uncaught Java exceptions.
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { createDexvm, DexvmError } from '../dexvm-host.js';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const WASM = process.env.DEXVM_WASM || path.join(ROOT, 'dist', 'dexvm_bridge.wasm');
const FIXTURES = path.join(ROOT, 'test', 'fixtures');
const wasmBytes = fs.readFileSync(WASM);

function encryptJm(plainStr, secret) {
  const keyHex = crypto.createHash('md5').update(secret).digest('hex');
  const cipher = crypto.createCipheriv('aes-256-ecb', Buffer.from(keyHex, 'utf8'), null);
  return Buffer.concat([cipher.update(plainStr, 'utf8'), cipher.final()]).toString('base64');
}

function findHeader(headers, name) {
  const target = name.toLowerCase();
  const pairs = Array.isArray(headers) ? headers : Object.entries(headers || {});
  const hit = pairs.find(([k]) => k.toLowerCase() === target);
  return hit ? hit[1] : undefined;
}

test('MangaDex zh-Hant latest uses PreferenceManager.getDefaultSharedPreferences', async () => {
  const apkBase64 = fs.readFileSync(path.join(FIXTURES, 'tachiyomi-all.mangadex-v1.6.5.apk')).toString('base64');
  const urls = [];
  const vm = await createDexvm({
    wasmBytes,
    http: (reqJson) => {
      const req = JSON.parse(reqJson);
      urls.push(req.url);
      return JSON.stringify({
        status: 200,
        headers: { 'content-type': 'application/json' },
        bodyBase64: Buffer.from(JSON.stringify({ result: 'ok', response: 'collection', data: [], total: 0, limit: 20, offset: 0 })).toString('base64'),
        finalUrl: req.url,
      });
    },
  });
  const { handle } = vm.call('open', { apkBase64 });
  const srcs = vm.call('sources', { handle });
  const zhHant = srcs.find((s) => s.lang === 'zh-Hant');
  assert.ok(zhHant, 'expected zh-Hant MangaDex source');

  const res = vm.call('latest', { handle, sourceId: zhHant.id, page: 1 });
  assert.equal(Array.isArray(res.mangas), true);
  assert.ok(urls.some((u) => u.includes('api.mangadex.org/chapter') && (u.includes('translatedLanguage%5B%5D=zh-hk') || u.includes('translatedLanguage[]=zh-hk'))));
});

test('zh.jinmantiantang popular / latest / search with fallback servers', async () => {
  const apkBase64 = fs.readFileSync(path.join(FIXTURES, 'tachiyomi-zh.jinmantiantang-v1.6.66.apk')).toString('base64');
  let reqs = [];
  const vm = await createDexvm({
    wasmBytes,
    http: (reqJson) => {
      const req = JSON.parse(reqJson);
      reqs.push(req.url);
      if (req.url.includes('newsvr-2025.txt')) {
        return JSON.stringify({ status: 500, headers: {}, bodyBase64: '', finalUrl: req.url });
      }
      const body = JSON.stringify({
        code: 200,
        data: {
          content: [{ id: '123456', name: 'Test Manga', author: 'Author', category: { title: '同人' }, category_sub: { title: '' } }],
          total: 1,
        },
      });
      return JSON.stringify({
        status: 200,
        headers: { 'content-type': 'application/json' },
        bodyBase64: Buffer.from(body).toString('base64'),
        finalUrl: req.url,
      });
    },
  });

  const { handle } = vm.call('open', { apkBase64 });
  const srcs = vm.call('sources', { handle });
  assert.equal(srcs.length, 1);
  const sourceId = srcs[0].id;

  const pop = vm.call('popular', { handle, sourceId, page: 1 });
  assert.equal(pop.mangas.length, 1);
  assert.equal(pop.mangas[0].title, 'Test Manga');
  assert.equal(pop.mangas[0].url, '/album/123456/');
  assert.ok(reqs.some((u) => u.includes('/categories/filter') && u.includes('o=mv')));

  reqs = [];
  const lat = vm.call('latest', { handle, sourceId, page: 1 });
  assert.equal(lat.mangas.length, 1);
  assert.ok(reqs.some((u) => u.includes('/categories/filter') && u.includes('o=mr')));

  reqs = [];
  const srch = vm.call('search', { handle, sourceId, page: 1, query: 'test', filters: [] });
  assert.equal(srch.mangas.length, 1);
  assert.ok(reqs.some((u) => u.includes('/search') && u.includes('search_query=test')));
});

test('zh.jinmantiantang AES-256-ECB encrypted server list and API payload', async () => {
  const apkBase64 = fs.readFileSync(path.join(FIXTURES, 'tachiyomi-zh.jinmantiantang-v1.6.66.apk')).toString('base64');
  const reqs = [];
  const vm = await createDexvm({
    wasmBytes,
    http: (reqJson) => {
      const req = JSON.parse(reqJson);
      reqs.push(req.url);
      if (req.url.includes('newsvr-2025.txt')) {
        const enc = encryptJm(JSON.stringify({ Server: ['api.test-jm.example'] }), 'diosfjckwpqpdfjkvnqQjsik');
        return JSON.stringify({
          status: 200,
          headers: { 'content-type': 'text/plain' },
          bodyBase64: Buffer.from('\uFEFF' + enc).toString('base64'),
          finalUrl: req.url,
        });
      }
      const tp = findHeader(req.headers, 'Tokenparam') || '';
      const ts = tp.split(',')[0];
      assert.ok(ts.length > 0, 'expected Tokenparam timestamp header');
      const inner = JSON.stringify({
        content: [{ id: '999', name: 'Encrypted Manga', author: 'A', category: { title: '單本' }, category_sub: { title: '' } }],
        total: 1,
      });
      const body = JSON.stringify({ code: 200, data: encryptJm(inner, ts + '185Hcomic3PAPP7R') });
      return JSON.stringify({
        status: 200,
        headers: { 'content-type': 'application/json' },
        bodyBase64: Buffer.from(body).toString('base64'),
        finalUrl: req.url,
      });
    },
  });

  const { handle } = vm.call('open', { apkBase64 });
  const srcs = vm.call('sources', { handle });
  const res = vm.call('popular', { handle, sourceId: srcs[0].id, page: 1 });
  assert.equal(res.mangas.length, 1);
  assert.equal(res.mangas[0].title, 'Encrypted Manga');
  assert.ok(reqs.some((u) => u.startsWith('https://api.test-jm.example/categories/filter')));
});

test('DexvmError.javaStack is populated on uncaught Java exceptions', async () => {
  const apkBase64 = fs.readFileSync(path.join(FIXTURES, 'tachiyomi-zh.jinmantiantang-v1.6.66.apk')).toString('base64');
  const vm = await createDexvm({
    wasmBytes,
    http: (reqJson) => {
      const req = JSON.parse(reqJson);
      if (req.url.includes('newsvr-2025.txt')) {
        return JSON.stringify({ status: 500, headers: {}, bodyBase64: '', finalUrl: req.url });
      }
      // Return API code != 200 so the extension throws Exception("custom api error") in bytecode.
      const body = JSON.stringify({ code: 400, errorMsg: 'custom api error' });
      return JSON.stringify({
        status: 200,
        headers: { 'content-type': 'application/json' },
        bodyBase64: Buffer.from(body).toString('base64'),
        finalUrl: req.url,
      });
    },
  });

  const { handle } = vm.call('open', { apkBase64 });
  const srcs = vm.call('sources', { handle });

  let caught = null;
  try {
    vm.call('popular', { handle, sourceId: srcs[0].id, page: 1 });
  } catch (e) {
    caught = e;
  }
  assert.ok(caught instanceof DexvmError, 'expected DexvmError');
  assert.equal(caught.kind, 'java');
  assert.match(caught.message, /custom api error/);
  assert.equal(typeof caught.javaStack, 'string', 'expected javaStack string');
  assert.match(caught.javaStack, /at\s+\S+\.\S+:0x[0-9a-f]+/i, `unexpected javaStack:\n${caught.javaStack}`);
  assert.match(caught.javaStack, /getPopularManga:0x/, `expected getPopularManga frame in:\n${caught.javaStack}`);
});
