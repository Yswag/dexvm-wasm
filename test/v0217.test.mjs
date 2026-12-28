// Offline regression tests for v0.2.17.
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

async function openSource(apk, respond) {
  const vm = await createDexvm({
    wasmBytes,
    http: (reqJson) => {
      const req = JSON.parse(reqJson);
      const res = respond(req);
      return JSON.stringify({
        status: 200,
        headers: { 'content-type': res.type },
        bodyBase64: Buffer.from(res.body).toString('base64'),
        finalUrl: req.url,
      });
    },
  });
  const apkBase64 = fs.readFileSync(path.join(FIXTURES, apk)).toString('base64');
  const { handle } = vm.call('open', { apkBase64, defaultUserAgent: UA });
  const [source] = vm.call('sources', { handle });
  return (op, args = {}) => vm.call(op, { handle, sourceId: source.id, ...args });
}

const html = (body) => ({ type: 'text/html; charset=utf-8', body });

test('mangasushi: keyword search awaits both queries through awaitAll(vararg)', async () => {
  const bodies = [];
  const call = await openSource('tachiyomi-en.mangasushi-v1.6.72.apk', (req) => {
    bodies.push(Buffer.from(req.bodyBase64 ?? '', 'base64').toString('utf8'));
    return html('');
  });
  const { mangas } = call('search', { page: 1, query: 'love' });
  assert.deepEqual(mangas, []);
  // The filter request does not carry the keyword.
  const searches = bodies.filter((body) => body.includes('love'));
  assert.equal(searches.length, 2);
  assert.notEqual(searches[0], searches[1]);
});

test('mangabz: Evaluator.Class and Evaluator.Id select by class and id', async () => {
  const call = await openSource('tachiyomi-zh.mangabz-v1.6.3.apk', () =>
    html(`<ul class="mh-list"><li><a href="/73bz/"><img src="https://img.example/1.jpg"></a>
      <h2 class="title"><a href="/73bz/">One</a></h2></li></ul>
      <div class="page-pagination"><a href="#">1</a><a href="#">&gt;</a></div>`));
  const { mangas, hasNextPage } = call('popular', { page: 1 });
  assert.deepEqual(mangas.map((m) => [m.title, m.url]), [['One', '/73bz/']]);
  assert.equal(hasNextPage, true);
});

test('spoilerplus: filters load from an XML sitemap', async () => {
  const sitemap = (kind) => ({
    type: 'text/xml',
    body: `<?xml version="1.0" encoding="UTF-8"?><!-- generated --><urlset>
      <url><loc><![CDATA[https://spoilerplus.sc/${kind}/one/]]></loc><link>x</link></url>
      <url><loc>https://spoilerplus.sc/${kind}/two/</loc></url></urlset>`,
  });
  const call = await openSource('tachiyomi-ja.spoilerplus-v1.6.3.apk', (req) => {
    if (req.url.endsWith('/sitemap-genre.xml')) return sitemap('genre');
    if (req.url.endsWith('/sitemap-tag.xml')) return sitemap('tag');
    return html('');
  });
  const selects = call('filters').filter((filter) => filter.kind === 'select');
  assert.equal(selects.length, 2);
  for (const { options } of selects) assert.deepEqual(options.slice(1), ['one', 'two']);
});

test('spoilerplus: pathSegments are decoded and links resolve past the query', async () => {
  const slug = '%e6%bc%ab%e7%95%ab-raw-free';
  const urls = [];
  const call = await openSource('tachiyomi-ja.spoilerplus-v1.6.3.apk', (req) => {
    urls.push(req.url);
    if (req.url.includes('.xml')) return { type: 'text/xml', body: '<urlset/>' };
    return html(`<div class="items"><article class="item"><h3><a href="/${slug}/">One</a></h3></article></div>`);
  });
  const { mangas } = call('search', { page: 1, query: 'love' });
  assert.deepEqual(mangas.map((m) => m.url), ['漫畫-raw-free']);
  assert.throws(() => call('details', { manga: mangas[0] }));
  assert.match(urls.at(-1), /^https:\/\/spoilerplus\.sc\/%E6%BC%AB%E7%95%AB-raw-free\/$/);
});
