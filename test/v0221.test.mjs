// Offline regression tests for v0.2.21: the main loop and the `webview` import,
// driven by the real extensions that use keiyoushi's runWebView.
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
  'Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Mobile Safari/537.36';

const CREATIVE = 'tachiyomi-zh.creativecomic-v1.6.4.apk';
const BILI = 'tachiyomi-zh.bilimanga-v1.6.20.apk';
const BOOKWALKER = 'tachiyomi-zh.bookwalkertw-v1.6.2.apk';

const sleepCell = new Int32Array(new SharedArrayBuffer(4));
const sleep = (ms) => void Atomics.wait(sleepCell, 0, 0, ms);

// A scripted browser page: `on[op](request, push)` answers one operation and
// may push events for the next `wait`, which blocks when there are none.
function fakeWebView(on = {}) {
  const log = [];
  const open = new Set();
  let events = [];
  let nextId = 0;
  const push = (...items) => events.push(...items);
  const webview = (json) => {
    const req = JSON.parse(json);
    log.push(req);
    const custom = on[req.op]?.(req, push);
    if (custom !== undefined) return JSON.stringify(custom);
    switch (req.op) {
      case 'create': {
        const id = ++nextId;
        open.add(id);
        return JSON.stringify({ id });
      }
      case 'wait': {
        if (!events.length) sleep(req.timeoutMs);
        const batch = events;
        events = [];
        return JSON.stringify({ events: batch });
      }
      case 'destroy':
        open.delete(req.id);
    }
    return '{}';
  };
  return { webview, log, open, ops: (op) => log.filter((r) => r.op === op) };
}

const ok = (req, body, headers = [], status = 200) => ({
  status,
  headers: [['content-type', 'text/html; charset=utf-8'], ...headers],
  bodyBase64: Buffer.from(body).toString('base64'),
  finalUrl: req.url,
});

async function openSource(apk, { http, webview }) {
  const requests = [];
  const vm = await createDexvm({
    wasmBytes,
    log: () => {},
    sleep,
    webview,
    http: (json) => {
      const req = JSON.parse(json);
      requests.push(req);
      return JSON.stringify(http(req));
    },
  });
  vm.call('cookies', { clear: true });
  const { handle } = vm.call('open', {
    apkBase64: fs.readFileSync(path.join(FIXTURES, apk)).toString('base64'),
    defaultUserAgent: UA,
  });
  const [source] = vm.call('sources', { handle });
  const call = (op, args = {}) => vm.call(op, { handle, sourceId: source.id, ...args });
  return { vm, call, requests, source };
}

const header = (req, name) => req.headers.find(([k]) => k.toLowerCase() === name)?.[1];

// --- CreativeComic: localStorage -------------------------------------------

const creativeHttp = (req) =>
  ok(req, JSON.stringify({ data: { total: 1, data: [{ id: 7, name: 'T', image1: 'https://x.test/1.jpg' }] } }));

const storagePage = (value) =>
  fakeWebView({
    load: (req, push) => push({ type: 'pageStarted', url: req.baseUrl }, { type: 'pageFinished', url: req.baseUrl }),
    eval: (req, push) => push({ type: 'evalResult', callId: req.callId, json: JSON.stringify(value) }),
  });

test('creativecomic: reads localStorage on the site origin; null means logged out', async () => {
  const page = storagePage(null);
  const { call, requests } = await openSource(CREATIVE, { http: creativeHttp, webview: page.webview });
  assert.deepEqual(call('popular', { page: 1 }).mangas.map((m) => m.title), ['T']);
  assert.equal(header(requests.at(-1), 'uuid'), 'null');
  assert.equal(header(requests.at(-1), 'authorization'), undefined);

  const [load] = page.ops('load');
  assert.match(load.baseUrl, /^https:\/\/www\.creative-comic\.tw\/$/);
  assert.match(load.html, /rel="icon"/);
  assert.match(page.ops('eval')[0].script, /localStorage\.getItem\("accessToken"\)/);
  assert.equal(page.ops('create')[0].userAgent, UA);
  assert.equal(page.ops('create')[0].intercept, true);
  assert.ok(Array.isArray(page.ops('create')[0].cookies));
  assert.equal(page.open.size, 0);
  assert.equal(page.log.at(-1).op, 'destroy');
});

test('creativecomic: a stored token becomes the Authorization header', async () => {
  const claims = Buffer.from(JSON.stringify({ exp: 2_000_000_000 })).toString('base64url');
  const page = storagePage(`h.${claims}.s`);
  const { call, requests } = await openSource(CREATIVE, { http: creativeHttp, webview: page.webview });
  call('popular', { page: 1 });
  call('popular', { page: 1 });
  assert.equal(header(requests.at(-1), 'authorization'), `Bearer h.${claims}.s`);
  assert.equal(page.ops('create').length, 1);
});

test('without a webview function the constructor throws a catchable exception', async () => {
  const { call } = await openSource(CREATIVE, { http: creativeHttp });
  assert.throws(() => call('popular', { page: 1 }), /UnsupportedOperationException.*WebView is not provided/);
});

test('host errors and renderer crashes surface as Java exceptions and leave no page open', async () => {
  const failing = fakeWebView({ load: () => ({ error: 'busy' }) });
  const a = await openSource(CREATIVE, { http: creativeHttp, webview: failing.webview });
  assert.throws(() => a.call('popular', { page: 1 }), /IOException.*WebView load failed: busy/);
  assert.equal(failing.open.size, 0);

  const crashing = fakeWebView({ load: (_req, push) => push({ type: 'gone', didCrash: true }) });
  const b = await openSource(CREATIVE, { http: creativeHttp, webview: crashing.webview });
  assert.throws(() => b.call('popular', { page: 1 }), /render process crashed/);
  assert.equal(crashing.open.size, 0);
});

test('a silent page ends with WebViewTimeoutException after the source timeout', async () => {
  const page = fakeWebView();
  const { call } = await openSource(CREATIVE, { http: creativeHttp, webview: page.webview });
  const start = Date.now();
  assert.throws(() => call('popular', { page: 1 }), /Timed out waiting for WebView after 10s/);
  const elapsed = Date.now() - start;
  assert.ok(elapsed >= 9_900 && elapsed < 12_000, `took ${elapsed}ms`);
  // runWebView rechecks every second, so waits stay short but never spin.
  assert.ok(page.ops('wait').length <= 25, `${page.ops('wait').length} waits`);
  assert.ok(page.ops('wait').every((r) => r.timeoutMs <= 1000));
  assert.equal(page.open.size, 0);
});

// --- BiliManga: intercepted scripts ----------------------------------------

const CHAPTER = `<html><head><script src="/js/a.js"></script></head><body><div id="acontentz">
${[1, 2, 3].map((n) => `<img class="imagecontent" data-src="https://img.test/${n}.jpg">`).join('\n')}
</div></body></html>`;

test('bilimanga: site scripts go through the source client and the reordered pages come back', async () => {
  let images = [];
  const page = fakeWebView({
    load: (req, push) => {
      images = [...req.html.matchAll(/<img[^>]*>/g)].map(([tag]) => ({
        id: /id="([^"]+)"/.exec(tag)[1],
        src: /data-src="([^"]+)"/.exec(tag)[1],
      }));
      const origin = new URL(req.baseUrl).origin;
      const request = (requestId, url, accept) => ({
        type: 'request', requestId, url, method: 'GET', headers: [['Accept', accept]], isForMainFrame: false,
      });
      push(
        { type: 'pageStarted', url: req.baseUrl },
        request('r1', `${origin}/js/a.js`, '*/*'),
        request('r2', 'https://ads.test/x.js', '*/*'),
        { type: 'pageFinished', url: req.baseUrl },
      );
    },
    eval: (req, push) => {
      const prefix = /id\^="([^"]+)"/.exec(req.script)[1];
      assert.ok(images.every((i) => i.id.startsWith(prefix)));
      const order = [...images].reverse().map((i) => i.src);
      push({ type: 'evalResult', callId: req.callId, json: JSON.stringify(order) });
    },
  });
  const { call, requests } = await openSource(BILI, {
    webview: page.webview,
    http: (req) =>
      req.url.endsWith('.js')
        ? ok(req, 'reorder()', [['content-type', 'text/javascript'], ['set-cookie', 'seen=1; Path=/; HttpOnly']])
        : ok(req, CHAPTER),
  });
  const pages = call('pages', { chapter: { name: 'c', url: '/read/1/2.html' } });
  assert.deepEqual(pages.map((p) => p.imageUrl), [3, 2, 1].map((n) => `https://img.test/${n}.jpg`));
  assert.ok(requests.some((r) => r.url.endsWith('/js/a.js')));
  assert.ok(!requests.some((r) => r.url.includes('ads.test')));

  const [script, blocked] = page.ops('reply');
  assert.equal(script.requestId, 'r1');
  assert.equal(script.response.status, 200);
  assert.equal(Buffer.from(script.response.bodyBase64, 'base64').toString(), 'reorder()');
  // The page did not see this Set-Cookie, so the changed jar goes along.
  assert.deepEqual(script.cookies.map((c) => [c.name, c.value, c.httpOnly]), [['seen', '1', true]]);
  assert.equal(script.response.encoding, null);
  assert.equal(blocked.requestId, 'r2');
  assert.equal(blocked.response.bodyBase64, '');
  assert.equal(blocked.cookies, undefined);
  assert.equal(page.open.size, 0);
});

test('bilimanga: without a webview function the rest works and the source can catch the failure', async () => {
  const { call } = await openSource(BILI, { http: (req) => ok(req, CHAPTER) });
  assert.deepEqual(call('popular', { page: 1 }).mangas, []);
  // readerOrder() wraps any Throwable in its own IOException.
  assert.throws(
    () => call('pages', { chapter: { name: 'c', url: '/read/1/2.html' } }),
    (e) => /java\.io\.IOException/.test(e.message) && !/UnsupportedOperation/.test(e.message),
  );
});

// --- BookWalker TW: AWS WAF ------------------------------------------------

const RESULTS = '<div class="bw_searchbox"><a href="/product/9"><h4>Book</h4></a></div>';
const isPassed = (req) => /aws-waf-token=new/.test(header(req, 'cookie') ?? '');
const wafHttp = (req) =>
  isPassed(req) ? ok(req, RESULTS) : ok(req, '<script>challenge()</script>', [['x-amzn-waf-action', 'challenge']], 202);
const token = { name: 'aws-waf-token', value: 'new', domain: 'www.bookwalker.com.tw', hostOnly: false, path: '/', secure: true, expires: null };
const mainRequest = (requestId, url) => ({
  type: 'request', requestId, url, method: 'GET', headers: [['Accept', 'text/html'], ['X-Requested-With', 'app']], isForMainFrame: true,
});

test('bookwalkertw: poll() sees the token from a cookies event and the request is retried', async () => {
  const started = Date.now();
  let sent = false;
  const page = fakeWebView({
    load: (req, push) => push(mainRequest('main', req.url)),
    // The token arrives a while after the page: only poll() can notice it.
    wait: (_req, push) => {
      if (!sent && Date.now() - started > 700) {
        sent = true;
        push({ type: 'cookies', cookies: [token] });
      }
    },
  });
  const { call, vm, requests } = await openSource(BOOKWALKER, { http: wafHttp, webview: page.webview });
  assert.deepEqual(call('popular', { page: 1 }).mangas.map((m) => m.title), ['Book']);
  assert.match(page.ops('load')[0].url, /\/search\?/);
  assert.equal(page.ops('create')[0].blockImages, true);
  const [reply] = page.ops('reply');
  assert.equal(reply.response.status, 202);
  assert.match(Buffer.from(reply.response.bodyBase64, 'base64').toString(), /challenge/);
  // The page's own request keeps the source's interceptors but not the WAF one,
  // and the retry runs the whole chain again.
  assert.equal(requests.length, 4);
  assert.ok(requests.every((r) => header(r, 'x-requested-with') === undefined));
  assert.equal(header(requests[2], 'sec-fetch-dest'), 'document');
  assert.deepEqual(requests[3].headers.filter(([k]) => k !== 'Cookie'), requests[0].headers);
  // poll() runs every 250ms, so no wait may sleep past the next task.
  assert.ok(page.ops('wait').every((r) => r.timeoutMs <= 250));
  assert.equal(page.open.size, 0);
  assert.ok(vm.call('cookies', { detailed: true }).cookies.some((c) => c.name === 'aws-waf-token'));
});

test('bookwalkertw: cookies are merged before a reload in the same batch, which is then aborted', async () => {
  const page = fakeWebView({
    load: (req, push) => push(mainRequest('main', req.url)),
    reply: (req, push) => {
      if (req.requestId === 'main') {
        push(mainRequest('reload', page.ops('load')[0].url), { type: 'cookies', cookies: [token] });
      }
    },
  });
  const { call, requests } = await openSource(BOOKWALKER, { http: wafHttp, webview: page.webview });
  assert.equal(call('popular', { page: 1 }).mangas.length, 1);
  const reload = page.ops('reply').find((r) => r.requestId === 'reload');
  assert.equal(reload.response.bodyBase64, null);
  assert.equal(requests.filter(isPassed).length, 1);
  assert.equal(page.open.size, 0);
});

test('bookwalkertw: later operations carry only changed cookies, deletions included', async () => {
  const jar = (name, extra = {}) => ({
    name, value: 'old', domain: 'www.bookwalker.com.tw', hostOnly: true, path: '/', secure: true, httpOnly: false, expires: null, ...extra,
  });
  const page = fakeWebView({
    load: (req, push) => push(mainRequest('main', req.url)),
    reply: (req, push) => {
      // The page adds the token and deletes a cookie on its own.
      if (req.requestId === 'main') push({ type: 'cookies', cookies: [token, jar('pageGone', { value: '', expires: 0 })] }, mainRequest('next', page.ops('load')[0].url));
    },
  });
  let challenges = 0;
  const { call, vm } = await openSource(BOOKWALKER, {
    webview: page.webview,
    http: (req) => {
      if (isPassed(req)) return ok(req, RESULTS);
      const proxied = ++challenges === 3;
      const cookies = proxied
        ? [['set-cookie', 'gone=; Path=/; Max-Age=0'], ['set-cookie', 'fresh=1; Path=/; Secure; HttpOnly']]
        : [];
      return ok(req, 'challenge', [['x-amzn-waf-action', 'challenge'], ...cookies], 202);
    },
  });
  vm.call('cookies', { import: [jar('kept'), jar('gone'), jar('pageGone')] });
  call('popular', { page: 1 });
  const names = (cookies) => cookies.map((c) => c.name).sort();
  assert.deepEqual(names(page.ops('create')[0].cookies), ['gone', 'kept', 'pageGone']);
  assert.equal(page.ops('load')[0].cookies, undefined);
  assert.deepEqual(page.ops('reply')[0].cookies, [
    jar('gone', { value: '', expires: 0 }),
    jar('fresh', { value: '1', httpOnly: true }),
  ]);
  // What the page wrote itself is not sent back.
  assert.equal(page.ops('reply')[1].cookies, undefined);
  assert.deepEqual(names(vm.call('cookies', { detailed: true }).cookies), ['aws-waf-token', 'fresh', 'kept']);

  // A later page shares the store: whatever the jar lost meanwhile is deleted.
  vm.call('cookies', { clear: true });
  challenges = 0;
  call('popular', { page: 2 });
  const second = page.ops('create')[1].cookies;
  assert.deepEqual(names(second), ['aws-waf-token', 'fresh', 'kept']);
  assert.ok(second.every((c) => c.expires === 0 && c.value === ''));
});

test('bookwalkertw: a main frame that cannot load answers null and ends on the error event alone', async () => {
  const page = fakeWebView({
    load: (req, push) => push(mainRequest('main', req.url)),
    reply: (req, push) => {
      assert.equal(req.response.bodyBase64, null);
      push({ type: 'error', url: page.ops('load')[0].url, code: -1, message: 'failed', isForMainFrame: true });
    },
  });
  let count = 0;
  const { call } = await openSource(BOOKWALKER, {
    webview: page.webview,
    http: (req) => (++count === 3 ? { error: 'offline' } : wafHttp(req)),
  });
  const start = Date.now();
  assert.throws(() => call('popular', { page: 1 }), /IOException/);
  assert.ok(Date.now() - start < 3000);
  assert.equal(page.open.size, 0);
});
