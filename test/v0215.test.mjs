// Offline regression tests for v0.2.15: extensions rebuilt against the current
// keiyoushi core, whose OkHttpClient.get/post expand suspendCancellableCoroutine
// around Call.enqueue instead of calling execute().
//
// The fixtures keep the upstream file name; a trailing SHA-256 prefix marks a
// rebuild published under the same version as an older fixture.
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

const KOMIIC = 'tachiyomi-zh.komiic-v1.6.11-bd99761c.apk';
const MANHUAGUI = 'tachiyomi-zh.manhuagui-v1.6.2-d026ebf1.apk';
const JISUMANHUA = 'tachiyomi-zh.jisumanhua-v1.6.3.apk';
const REHANMAN = 'tachiyomi-zh.rehanman-v1.6.1.apk';
const PICACOMIC = 'tachiyomi-zh.picacomic-v1.6.15.apk';

async function openSource(apk, respond) {
  const vm = await createDexvm({
    wasmBytes,
    http: (reqJson) => {
      const req = JSON.parse(reqJson);
      const res = respond(req);
      if (res.error) return JSON.stringify(res);
      return JSON.stringify({
        status: res.status ?? 200,
        headers: res.headers ?? {},
        bodyBase64: Buffer.from(res.body ?? '').toString('base64'),
        finalUrl: req.url,
      });
    },
  });
  const apkBase64 = fs.readFileSync(path.join(FIXTURES, apk)).toString('base64');
  const { handle } = vm.call('open', { apkBase64, defaultUserAgent: UA });
  const [source] = vm.call('sources', { handle });
  return (op, args = {}) => vm.call(op, { handle, sourceId: source.id, ...args });
}

const COMIC = {
  id: '1696',
  title: 'Test Comic',
  description: 'About it',
  status: 'ONGOING',
  imageUrl: 'https://public.komiic.com/cover.jpg',
  authors: [{ id: '1', name: 'Author' }],
  categories: [{ id: '4', name: 'School' }],
  warnings: [],
};
const chapter = (id, serial) => ({ id, serial, type: 'chapter', size: 3, dateCreated: '2023-05-29T09:13:37Z' });
const IMAGE = Buffer.from([0xff, 0xd8, 0xff, 0xe0, 1, 2, 3, 4]);

function komiic(req) {
  if (req.method === 'GET') return { headers: { 'content-type': 'image/jpeg' }, body: IMAGE };
  const { operationName } = JSON.parse(Buffer.from(req.bodyBase64, 'base64').toString('utf8'));
  const data = {
    commonQuery: { comics: [COMIC] },
    mangaQuery: { comicById: COMIC, chaptersByComicId: [chapter('10', '01'), chapter('11', '195')] },
    imagesByChapterId: { imagesByChapterId: [{ kid: 'aaa' }, { kid: 'bbb' }] },
  }[operationName];
  assert.ok(data, `unexpected GraphQL operation ${operationName}`);
  return { headers: { 'content-type': 'application/json' }, body: JSON.stringify({ data }) };
}

test('komiic: popular, mangaUpdate, pages and fetchImage through Call.enqueue', async () => {
  const call = await openSource(KOMIIC, komiic);

  const { mangas } = call('popular', { page: 1 });
  assert.equal(mangas.length, 1);
  assert.equal(mangas[0].title, 'Test Comic');
  assert.equal(mangas[0].url, '/comic/1696');
  assert.equal(mangas[0].updateStrategy, 'ALWAYS_UPDATE');

  const { manga, chapters } = call('mangaUpdate', { manga: mangas[0] });
  assert.equal(manga.description, 'About it');
  assert.deepEqual(chapters.map((c) => c.url), ['/comic/1696/chapter/11', '/comic/1696/chapter/10']);
  // Compares the serial against float literals held as raw register bits.
  assert.deepEqual(chapters.map((c) => c.chapterNumber), [195, 1]);

  const pages = call('pages', { chapter: chapters[0] });
  assert.deepEqual(pages.map((p) => p.imageUrl), [
    'https://komiic.com/api/image/aaa',
    'https://komiic.com/api/image/bbb',
  ]);

  const image = call('fetchImage', { page: pages[0] });
  assert.deepEqual(Buffer.from(image.base64, 'base64'), IMAGE);
});

test('jisumanhua: absolute links are stored without scheme and domain', async () => {
  const html = `<ul class="mh-list"><li><div class="mh-item">
    <p class="mh-cover" style="background-image: url(https://img.example/1.jpg)"></p>
    <div class="mh-item-detali"><h2 class="title"><a href="/manhua432/?from=a%20b#top">One</a></h2></div>
    </div></li></ul>`;
  const call = await openSource(JISUMANHUA, () => ({ headers: { 'content-type': 'text/html' }, body: html }));
  const { mangas } = call('popular', { page: 1 });
  assert.deepEqual(mangas.map((m) => m.url), ['/manhua432/?from=a b#top']);
});

for (const apk of [KOMIIC, MANHUAGUI, JISUMANHUA]) {
  for (const status of [403, 404]) {
    test(`${apk}: HTTP ${status} surfaces as the original HttpException`, async () => {
      const call = await openSource(apk, () => ({ status, body: 'denied' }));
      assert.throws(
        () => call('popular', { page: 1 }),
        (err) => {
          assert.equal(err.kind, 'java');
          assert.match(err.message, new RegExp(`HttpException.*${status}`));
          return true;
        },
      );
    });
  }

  test(`${apk}: a transport failure keeps the host's message`, async () => {
    const call = await openSource(apk, () => ({ error: 'connection refused' }));
    assert.throws(() => call('popular', { page: 1 }), /java\.io\.IOException: .*network: connection refused/);
  });
}

test('picacomic: an interceptor IOException reaches the caller through onFailure', async () => {
  let requests = 0;
  const call = await openSource(PICACOMIC, () => {
    requests += 1;
    return { status: 500 };
  });
  assert.throws(
    () => call('popular', { page: 1 }),
    (err) => {
      assert.equal(err.kind, 'java');
      // Raised by the source before any request: no account is configured.
      assert.match(err.message, /java\.io\.IOException: .*用户名/);
      return true;
    },
  );
  assert.equal(requests, 0);
});

test('rehanman: properties missing from the JSON get their default values', async () => {
  const docs = [{ title: 'One', title_normalized: 'one', thumbnail: null, unknown: { a: 1 } }];
  const call = await openSource(REHANMAN, () => ({
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ data: { entries: { docs, totalPages: 2 } } }),
  }));
  const { mangas, hasNextPage } = call('popular', { page: 1 });
  assert.equal(hasNextPage, true);
  assert.equal(mangas[0].title, 'One');
  assert.equal(mangas[0].author, '');
  assert.equal(mangas[0].genre, '');
});
