// Offline unit & regression tests for v0.2.13:
// 1. JsonNull is a JsonPrimitive: JsonElementKt.getJsonPrimitive accepts JsonNull,
//    JsonPrimitive.getContent() returns "null", getContentOrNull() returns null,
//    isString() returns false (fixes zh.hcomic v1.6.3 popular with SvelteKit null slots).
// 2. zh.jinmantiantang v1.6.66 pages:
//    - normal AES-256-ECB comic_read -> returns pages in 1 comic_read request
//    - empty images: [] on www.cdnutc.club -> falls back via url.newBuilder().host(...) (2 comic_read requests)
//    - removed chapter [] -> returns [] in 1 comic_read request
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

test('zh.hcomic popular succeeds when SvelteKit devalue data contains JSON null (JsonNull as JsonPrimitive)', async () => {
  const apkBase64 = fs.readFileSync(path.join(FIXTURES, 'tachiyomi-zh.hcomic-v1.6.3.apk')).toString('base64');
  // Minimal SvelteKit __data.json payload with JSON null at data[11] referenced by
  // tag.name_zh (the exact crash trigger on /random/__data.json).
  const devaluePayload = {
    type: 'data',
    nodes: [
      null,
      {
        type: 'data',
        data: [
          { q: 1, comics: 2 },
          '',
          [3],
          {
            _id: 4,
            id: 5,
            tags: 6,
            title: 7,
            upload_date: 9,
            num_pages: 10,
            media_id: 12,
            comic_source: 13,
          },
          'abc123',
          101,
          [14, 18],
          { japanese: 8, english: 8, pretty: 8, display: 8 },
          'Test H-Comic Title',
          1700000000000,
          24,
          null,
          '12345',
          'nh',
          { id: 15, type: 16, name: 17, name_zh: 11 },
          1,
          'tag',
          'raw-tag',
          { id: 19, type: 20, name: 17, name_zh: 11 },
          2,
          'category',
        ],
      },
    ],
  };

  const vm = await createDexvm({
    wasmBytes,
    http: (reqJson) => {
      const req = JSON.parse(reqJson);
      return JSON.stringify({
        status: 200,
        headers: { 'content-type': 'application/json' },
        bodyBase64: Buffer.from(JSON.stringify(devaluePayload)).toString('base64'),
        finalUrl: req.url,
      });
    },
  });

  const { handle } = vm.call('open', { apkBase64 });
  const srcs = vm.call('sources', { handle });
  assert.equal(srcs.length, 1);

  const res = vm.call('popular', { handle, sourceId: srcs[0].id, page: 1 });
  assert.equal(res.mangas.length, 1);
  assert.equal(res.mangas[0].title, 'Test H-Comic Title');
  // JsonNull.content must be "null" (stored in memo.category).
  assert.ok(res.mangas[0].memo.includes('"category":"null"'), `unexpected memo: ${res.mangas[0].memo}`);
});

test('zh.jinmantiantang v1.6.66 pages: normal response, empty images fallback (2 requests), and removed [] (1 request)', async () => {
  const apkBase64 = fs.readFileSync(path.join(FIXTURES, 'tachiyomi-zh.jinmantiantang-v1.6.66.apk')).toString('base64');

  async function runPagesScenario(firstPayload, secondPayload) {
    let comicReadCalls = 0;
    const comicReadUrls = [];
    const vm = await createDexvm({
      wasmBytes,
      http: (reqJson) => {
        const req = JSON.parse(reqJson);
        if (req.url.includes('newsvr-2025.txt')) {
          const enc = encryptJm(JSON.stringify({ Server: ['www.cdnutc.club'] }), 'diosfjckwpqpdfjkvnqQjsik');
          return JSON.stringify({
            status: 200,
            headers: { 'content-type': 'text/plain' },
            bodyBase64: Buffer.from(enc).toString('base64'),
            finalUrl: req.url,
          });
        }
        comicReadCalls++;
        comicReadUrls.push(req.url);
        const tp = findHeader(req.headers, 'Tokenparam') || '';
        const ts = tp.split(',')[0];
        const payload = comicReadCalls === 1 ? firstPayload : secondPayload;
        const body = JSON.stringify({ code: 200, data: encryptJm(JSON.stringify(payload), ts + '185Hcomic3PAPP7R') });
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
    const pages = vm.call('pages', { handle, sourceId: srcs[0].id, chapter: { url: '/photo/1114751/', name: 'Ch 1' } });
    return { pages, comicReadUrls };
  }

  // 1. Normal comic_read object with images
  {
    const { pages, comicReadUrls } = await runPagesScenario(
      { id: 1114751, scramble_id: '220980', total_page: 2, images: [{ page: 1, image: 'https://cdn.example/00001.webp' }, { page: 2, image: 'https://cdn.example/00002.webp' }] },
      null,
    );
    assert.equal(comicReadUrls.length, 1);
    assert.equal(pages.length, 2);
    assert.equal(pages[0].imageUrl, 'https://cdn.example/00001.webp');
  }

  // 2. Empty images: [] on www.cdnutc.club -> retries a different FALLBACK_SERVERS host
  {
    const { pages, comicReadUrls } = await runPagesScenario(
      { id: 1114751, scramble_id: '220980', total_page: 0, images: [] },
      { id: 1114751, scramble_id: '220980', total_page: 1, images: [{ page: 1, image: 'https://cdn.example/fallback.webp' }] },
    );
    assert.equal(comicReadUrls.length, 2, `expected 2 comic_read calls, got: ${JSON.stringify(comicReadUrls)}`);
    assert.notEqual(new URL(comicReadUrls[0]).host, new URL(comicReadUrls[1]).host);
    assert.equal(pages.length, 1);
    assert.equal(pages[0].imageUrl, 'https://cdn.example/fallback.webp');
  }

  // 3. Removed chapter: [] (JsonArray) -> 1 request, returns []
  {
    const { pages, comicReadUrls } = await runPagesScenario([], null);
    assert.equal(comicReadUrls.length, 1);
    assert.deepEqual(pages, []);
  }
});
