// Offline regression tests for v0.2.16.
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

async function openSource(apk, lang, respond) {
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
  const source = vm.call('sources', { handle }).find((s) => s.lang === lang);
  assert.ok(source, `no ${lang} source`);
  return (op, args = {}) => vm.call(op, { handle, sourceId: source.id, ...args });
}

const json = (value) => ({ type: 'application/json', body: JSON.stringify(value) });
const html = (body) => ({ type: 'text/html', body });

test('webtoons: a group equal to the whole match stays in groupValues', async () => {
  const call = await openSource('tachiyomi-all.webtoons-v1.6.9.apk', 'zh-Hant', () =>
    html(`<html><head><meta property="og:image" content="https://img.example/1.jpg"></head><body>
      <div class="detail_header"><div class="info"><h1 class="subj">One</h1></div></div>
      <div id="_asideDetail"><p class="summary">About it</p>
        <span class="ico_view"></span><em class="cnt">3,279.1萬</em>
        <span class="ico_subscribe"></span><em class="cnt">925,664</em></div></body></html>`));
  const manga = call('details', {
    manga: { title: 'One', url: '/zh-hant/romance/one/list?title_no=1', thumbnailUrl: 'https://img.example/1.jpg' },
  });
  assert.equal(manga.title, 'One');
  assert.match(manga.description, /925,664/);
  assert.match(manga.description, /32,791,000/);
});

test('mangadex: JsonTransformingSerializer rewrites the element before decoding', async () => {
  const manga = (id, title) => ({
    id,
    type: 'manga',
    attributes: {
      title,
      // The API sends empty maps as arrays, which the serializer turns into objects.
      altTitles: [[]],
      description: [],
      originalLanguage: 'ja',
      lastVolume: null,
      lastChapter: null,
      year: null,
      links: [],
      contentRating: 'safe',
      publicationDemographic: null,
      status: 'ongoing',
      tags: [],
    },
    relationships: [],
  });
  const call = await openSource('tachiyomi-all.mangadex-v1.6.9.apk', 'en', () =>
    json({
      data: [
        manga('f1db0537-aadf-40b7-8ab1-4d16152d259a', { en: 'One' }),
        manga('f1db0537-aadf-40b7-8ab1-4d16152d259b', { en: 'Two' }),
      ],
      limit: 20,
      offset: 0,
      total: 2,
    }));
  const { mangas, hasNextPage } = call('popular', { page: 1 });
  assert.deepEqual(mangas.map((m) => m.title), ['One', 'Two']);
  assert.equal(hasNextPage, false);
});

test('renta: topPrivateDomain drops every subdomain', async () => {
  const urls = [];
  const call = await openSource('tachiyomi-zh.renta-v1.6.0.apk', 'zh-Hant', (req) => {
    urls.push(req.url);
    return json({ total_hits: 0, from: 0, records: [] });
  });
  call('popular', { page: 1 });
  assert.deepEqual(urls, ['https://bff.myrenta.com/search']);
});

test('zazhimi: search keywords are percent-encoded GBK', async () => {
  const urls = [];
  const call = await openSource('tachiyomi-zh.zazhimi-v1.6.4.apk', 'all', (req) => {
    urls.push(req.url);
    return json({ magazine: [] });
  });
  call('search', { page: 1, query: '漫画' });
  const search = urls.find((url) => url.includes('/search.php'));
  assert.match(search, /[?&]k=%C2%FE%BB%AD(&|$)/);
});
