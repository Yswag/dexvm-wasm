// Offline unit & regression tests for v0.2.14:
// 1. Lokhttp3/Response$Builder;.<init>()V and addHeader(...) shims, plus
//    ResponseBody MediaType tracking (ResponseBody.contentType() and
//    Response.Builder.body(...) propagating Content-Type to Response).
// 2. zh.hikarinagi v1.6.5 fetchImage: ImageInterceptor decrypts AES-256-GCM
//    response bodies and rebuilds Response via Response.Builder().request(...)
//    .code(200).message("OK").protocol(HTTP_2).body(page).build(), returning
//    the decrypted bytes with mime "image/webp" (both with and without
//    Content-Length header), and preserving javaStack on uncaught errors.
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { createDexvm } from '../dexvm-host.js';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const WASM = process.env.DEXVM_WASM || path.join(ROOT, 'dist', 'dexvm_bridge.wasm');
const FIXTURES = path.join(ROOT, 'test', 'fixtures');
const wasmBytes = fs.readFileSync(WASM);

function encryptHikariPage(reqBodyJson, mid, cid, pid, plaintext) {
  const { p } = JSON.parse(reqBodyJson);
  const token = Buffer.from(p, 'base64url');
  assert.equal(token.length, 64, 'expected 64-byte token in POST body');
  const key = Buffer.alloc(32);
  for (let i = 0; i < 32; i++) key[i] = token[i] ^ token[i + 32];
  const iv = crypto.randomBytes(12);
  const aad = Buffer.from(`manga:page:${mid}:${cid}:${pid}`, 'utf8');
  const cipher = crypto.createCipheriv('aes-256-gcm', key, iv);
  cipher.setAAD(aad);
  const enc = Buffer.concat([cipher.update(plaintext), cipher.final(), cipher.getAuthTag()]);
  return Buffer.concat([iv, enc]);
}

test('zh.hikarinagi v1.6.5 fetchImage decrypts AES-256-GCM page and returns image/webp', async () => {
  const apkBase64 = fs
    .readFileSync(path.join(FIXTURES, 'tachiyomi-zh.hikarinagi-v1.6.5.apk'))
    .toString('base64');
  const plaintext = Buffer.from('RIFF\x10\x00\x00\x00WEBPVP8 \x04\x00\x00\x00test', 'binary');

  for (const withHeaders of [true, false]) {
    const vm = await createDexvm({
      wasmBytes,
      http: (reqJson) => {
        const req = JSON.parse(reqJson);
        assert.equal(req.method, 'POST');
        const reqBody = Buffer.from(req.bodyBase64, 'base64').toString('utf8');
        const body = encryptHikariPage(reqBody, '228', '7892', '374562', plaintext);
        return JSON.stringify({
          status: 200,
          headers: withHeaders
            ? { 'content-type': 'application/octet-stream', 'content-length': String(body.length) }
            : {},
          bodyBase64: body.toString('base64'),
          finalUrl: req.url,
        });
      },
    });

    const { handle } = vm.call('open', { apkBase64 });
    const srcs = vm.call('sources', { handle });
    assert.equal(srcs.length, 1);

    const res = vm.call('fetchImage', {
      handle,
      sourceId: srcs[0].id,
      page: {
        index: 0,
        url: '',
        imageUrl:
          'https://www.hikarinagi.org/api/v3/reader/mangas/228/chapters/7892/pages/374562/content#image/webp',
      },
    });

    assert.equal(res.bytes, plaintext.length);
    assert.equal(res.mime, 'image/webp');
    assert.deepEqual(Buffer.from(res.base64, 'base64'), plaintext);
  }
});

test('zh.hikarinagi v1.6.5 fetchImage 404 surfaces IOException with javaStack', async () => {
  const apkBase64 = fs
    .readFileSync(path.join(FIXTURES, 'tachiyomi-zh.hikarinagi-v1.6.5.apk'))
    .toString('base64');

  const vm = await createDexvm({
    wasmBytes,
    http: (reqJson) => {
      const req = JSON.parse(reqJson);
      return JSON.stringify({
        status: 404,
        headers: {},
        bodyBase64: '',
        finalUrl: req.url,
      });
    },
  });

  const { handle } = vm.call('open', { apkBase64 });
  const srcs = vm.call('sources', { handle });

  assert.throws(
    () =>
      vm.call('fetchImage', {
        handle,
        sourceId: srcs[0].id,
        page: {
          index: 0,
          url: '',
          imageUrl:
            'https://www.hikarinagi.org/api/v3/reader/mangas/228/chapters/7892/pages/1/content#image/webp',
        },
      }),
    (err) => {
      assert.equal(err.kind, 'java');
      assert.match(err.message, /IOException.*404/);
      assert.ok(typeof err.javaStack === 'string' && err.javaStack.includes('intercept'), `expected javaStack, got: ${err.javaStack}`);
      return true;
    },
  );
});
