// Runs real extensions against their real sites and says what is dexvm's fault.
//
//   node dev/live-census.mjs --apks <dir> [--out census.json] [--only zh.bilimanga,all.x]
//        [--wasm dist/dexvm_bridge.wasm] [--host dexvm-host.js] [--jobs 8] [--ua <user agent>]
//   node dev/live-census.mjs --compare old.json new.json
//
// The apk directory is the cache dev/scan-dexvm-gaps.py fills. Needs `curl`;
// sources that use a WebView need Playwright's WebKit (PLAYWRIGHT_DIR=<dir with
// node_modules/playwright>) and are reported as skipped without it.
//
// Run it on a home connection: many sites turn data centre addresses away.
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { MessageChannel, Worker } from 'node:worker_threads';
import { send } from './census/http.mjs';
import { launchWebKit, webViews } from './census/webview.mjs';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const OP_TIMEOUT = 60_000;
const SLOW = 10_000;
const MANGAS = 5;

const { values: options, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    apks: { type: 'string' },
    out: { type: 'string', default: 'census.json' },
    only: { type: 'string' },
    wasm: { type: 'string', default: path.join(ROOT, 'dist', 'dexvm_bridge.wasm') },
    host: { type: 'string', default: path.join(ROOT, 'dexvm-host.js') },
    jobs: { type: 'string', default: '8' },
    ua: {
      type: 'string',
      default: 'Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Mobile Safari/537.36',
    },
    compare: { type: 'boolean' },
    reasons: { type: 'string', default: path.join(ROOT, 'dev', 'census', 'reasons.json') },
  },
});

// Reasons written down per source and operation after looking into each
// suspicious entry (empty array when the file is missing).
const reasons = fs.existsSync(options.reasons) ? JSON.parse(fs.readFileSync(options.reasons, 'utf8')) : [];

function reviewedReason(name, op) {
  const source = name.replace(/-v[^-]*$/, '');
  const stage = op.split(' ')[0];
  return reasons.find((r) => r.source === source && (!r.op || stage === r.op || stage.startsWith(r.op)));
}

// ---------------------------------------------------------------------------
// one extension
// ---------------------------------------------------------------------------

class Vm {
  constructor(work, browser) {
    this.work = work;
    this.browser = browser;
    this.requests = [];
  }

  async start() {
    const { port1, port2 } = new MessageChannel();
    const signal = new SharedArrayBuffer(4);
    const cell = new Int32Array(signal);
    this.pages = this.browser ? webViews(this.browser) : null;
    port1.on('message', async ({ kind, json }) => {
      let reply;
      try {
        reply = kind === 'http' ? await this.http(json) : await this.pages.call(json);
      } catch (error) {
        reply = { error: String(error?.message ?? error) };
      }
      port1.postMessage(JSON.stringify(reply));
      Atomics.add(cell, 0, 1);
      Atomics.notify(cell, 0);
    });
    this.port = port1;
    this.worker = new Worker(new URL('./census/worker.mjs', import.meta.url), {
      workerData: { host: path.resolve(options.host), wasm: path.resolve(options.wasm), port: port2, signal, webview: !!this.browser },
      transferList: [port2],
    });
    this.worker.on('message', (message) => this.answer?.(message));
    this.worker.on('error', (error) => this.answer?.({ error: { kind: 'trap', message: String(error) } }));
    await this.next();
  }

  next() {
    return new Promise((resolve) => {
      this.answer = resolve;
    });
  }

  async http(json) {
    const request = JSON.parse(json);
    const { ms, reply } = await send(request, this.work, options.ua);
    this.requests.push({ request, status: reply.status ?? 0, error: reply.error, ms, bytes: (reply.bodyBase64?.length ?? 0) * 0.75 });
    return reply;
  }

  /** Runs one operation; after a timeout the VM is gone and has to be reopened. */
  async call(op, args) {
    this.requests = [];
    const started = performance.now();
    this.worker.postMessage({ op, args });
    let timer;
    const timeout = new Promise((resolve) => {
      timer = setTimeout(() => resolve({ error: { kind: 'timeout', message: `no answer in ${OP_TIMEOUT / 1000} s` } }), OP_TIMEOUT);
    });
    const reply = await Promise.race([this.next(), timeout]);
    clearTimeout(timer);
    return { ...reply, ms: Math.round(performance.now() - started), requests: this.requests };
  }

  async stop() {
    this.port?.close();
    await this.worker?.terminate();
    await this.pages?.close();
  }
}

function imageKind(bytes) {
  const text = bytes.subarray(0, 16).toString('latin1');
  if (text.startsWith('\xff\xd8\xff')) return 'jpeg';
  if (text.startsWith('\x89PNG')) return 'png';
  if (text.startsWith('GIF8')) return 'gif';
  if (text.startsWith('RIFF') && text.slice(8, 12) === 'WEBP') return 'webp';
  if (text.slice(4, 8) === 'ftyp') return text.slice(8, 12).trim();
  if (text.startsWith('\xff\x0a') || text.slice(4, 8) === 'JXL ') return 'jxl';
  if (text.startsWith('BM')) return 'bmp';
  return null;
}

const GAP_KINDS = new Set(['vm', 'budget', 'stack', 'fatal', 'trap', 'exit', 'load', 'internal']);
const GAP_TEXT = /resolution error|ClassCastException|NullPointerException|budget exhausted|interpreter|NoSuchMethodError|NoClassDefFoundError|ClassNotFoundException|VerifyError|IndexOutOfBounds|not implemented|not supported by/;
const LOGIN = /log ?in|sign ?in|登[录錄入]|登陆|账号|帳號|用户名|token|password|address|configure|settings|webview to|serverUrl|api key/i;

/** `gap` (ours), `suspicious` (find out why), `site`, or `skipped`. */
async function classify(reply, problems, vm) {
  if (reply.error?.message.includes('WebView is not provided')) return { class: 'skipped', reason: 'needs a WebView' };
  const bad = reply.requests.filter((r) => r.error || r.status >= 400).pop();
  if (reply.error) {
    const { kind, message } = reply.error;
    if (bad) {
      // The same request again, outside the VM.
      const again = await send(bad.request, vm.work, options.ua);
      const status = again.reply.status ?? 0;
      const same = again.reply.error ? !!bad.error : status === bad.status;
      const what = `${bad.request.method} ${bad.request.url} -> ${bad.error ?? bad.status}, again ${again.reply.error ?? status}`;
      if (same) return { class: 'site', reason: what };
      return { class: 'suspicious', reason: `not reproducible: ${what}` };
    }
    if (GAP_KINDS.has(kind) || GAP_TEXT.test(message)) return { class: 'gap', reason: message };
    if (LOGIN.test(message)) return { class: 'site', reason: `needs an account or settings: ${message}` };
    return { class: 'suspicious', reason: message };
  }
  if (problems.length) return { class: 'suspicious', reason: problems.join('; ') };
  if (reply.ms > SLOW) return { class: 'suspicious', reason: `took ${reply.ms} ms, ${reply.requests.length} requests` };
  return { class: 'ok' };
}

const blank = (items) => {
  const missing = items.filter((item) => !item.title?.trim() || !item.url?.trim()).length;
  return missing ? [`${missing} without title or url`] : [];
};
const listProblems = (value) => (value.mangas.length ? blank(value.mangas) : ['0 titles']);

async function census(apk, work, browser) {
  const name = path.basename(apk).replace(/^.*tachiyomi-/, '').replace(/\.apk$/, '');
  const row = { name, ops: [] };
  let vm = null;
  let source = null;
  let handle = null;

  async function open() {
    vm = new Vm(work, browser);
    await vm.start();
    const apkBase64 = fs.readFileSync(apk).toString('base64');
    const opened = await vm.call('open', { apkBase64, defaultUserAgent: options.ua });
    handle = opened.value?.handle;
    return opened;
  }
  async function step(label, op, args, problems = () => [], detail = () => undefined) {
    const reply = op === 'open' ? await open() : await vm.call(op, { handle, ...(source ? { sourceId: source.id } : {}), ...args });
    const verdict = await classify(reply, reply.error ? [] : problems(reply.value), vm);
    if (verdict.class === 'suspicious' || verdict.class === 'gap') {
      const reviewed = reviewedReason(name, label);
      if (reviewed) {
        // An entry may reclassify a verified site-side failure, e.g. a page
        // saying "Content unavailable" that makes the extension throw.
        if (reviewed.class && (!reviewed.from || reviewed.from === verdict.class)) verdict.class = reviewed.class;
        verdict.reviewed = reviewed.reason;
      }
    }
    row.ops.push({
      op: label,
      ...verdict,
      ms: reply.ms,
      requests: reply.requests.length,
      ...(reply.error?.javaStack ? { javaStack: reply.error.javaStack } : {}),
      ...(reply.warnings?.length ? { warnings: reply.warnings } : {}),
      ...(reply.error ? {} : { detail: detail(reply.value) }),
    });
    if (reply.error && ['timeout', 'trap'].includes(reply.error.kind)) {
      await vm.stop();
      const current = source;
      source = null;
      await open();
      // The VM only knows its sources after listing them.
      const listed = await vm.call('sources', { handle });
      source = listed.value?.find((s) => s.name === current.name && s.lang === current.lang) ?? listed.value?.[0] ?? current;
    }
    return reply.error ? null : reply.value;
  }

  try {
    if (!(await step('open', 'open'))) return row;
    const sources = await step('sources', 'sources', {}, (v) => (v.length ? [] : ['0 sources']), (v) => v.length);
    if (!sources?.length) return row;
    const wanted = ['zh', 'zh-Hant', 'zh-Hans', 'en', 'all'];
    source = wanted.map((lang) => sources.find((s) => s.lang === lang)).find(Boolean) ?? sources[0];
    row.source = `${source.name} (${source.lang})`;

    const count = (v) => v.mangas.length;
    const popular = await step('popular', 'popular', { page: 1 }, listProblems, count);
    const latest = source.supportsLatest ? await step('latest', 'latest', { page: 1 }, listProblems, count) : null;
    await step('filters', 'filters', {}, () => [], (v) => v.length);
    await step('preferences', 'preferences', {}, () => [], (v) => v.length);
    const mangas = (popular?.mangas.length ? popular : latest)?.mangas.slice(0, MANGAS) ?? [];
    if (!mangas.length) return row;
    const query = mangas[0].title.split(/[\s,，:：!！?？~～\-[\]()（）【】]+/).filter(Boolean).sort((a, b) => b.length - a.length)[0] ?? 'a';
    await step('search', 'search', { query, page: 1, filters: [] }, listProblems, count);

    for (const [i, manga] of mangas.entries()) {
      const update = await step(`mangaUpdate ${i + 1}`, 'mangaUpdate', { manga }, (v) => [
        ...blank([v.manga.title ? v.manga : { ...v.manga, title: manga.title }].map((m) => ({ ...m, url: m.url || manga.url }))),
        ...(v.chapters.length ? [] : ['0 chapters']),
      ], (v) => v.chapters.length);
      const chapters = update?.chapters ?? [];
      for (const [which, chapter] of [['newest', chapters[0]], ['oldest', chapters.length > 1 ? chapters.at(-1) : null]]) {
        if (!chapter) continue;
        const pages = await step(`pages ${i + 1} ${which}`, 'pages', { chapter }, (v) => (v.length ? [] : ['0 pages']), (v) => v.length);
        let first = null;
        for (const page of (pages ?? []).slice(0, 2)) {
          let digest = null;
          await step(`image ${i + 1} ${which} ${page.index + 1}`, 'fetchImage', { page }, (v) => {
            const bytes = Buffer.from(v.base64, 'base64');
            digest = crypto.createHash('sha1').update(bytes).digest('hex');
            const kind = imageKind(bytes);
            return [
              ...(kind ? [] : [`not an image: ${v.mime}, ${bytes.length} bytes`]),
              ...(digest === first ? ['same image as page 1'] : []),
            ];
          }, (v) => `${imageKind(Buffer.from(v.base64, 'base64'))} ${v.bytes}`);
          first ??= digest;
        }
      }
    }
  } catch (error) {
    row.ops.push({ op: 'census', class: 'suspicious', reason: `census failed: ${error.stack}` });
  } finally {
    await vm?.stop();
  }
  return row;
}

// ---------------------------------------------------------------------------
// reports
// ---------------------------------------------------------------------------

const RANK = { gap: 0, suspicious: 1, site: 2, skipped: 3, ok: 4 };
const worst = (row) => row.ops.reduce((w, op) => (RANK[op.class] < RANK[w] ? op.class : w), 'ok');
/** How far the reader got: a list, a title with chapters, pages, an image. */
const reach = (row) => ['image', 'pages', 'mangaUpdate', 'popular', 'latest', 'sources', 'open']
  .find((op) => row.ops.some((o) => o.op.startsWith(op) && o.class !== 'gap' && o.class !== 'site' && !(o.reason && /^0 |not an image/.test(o.reason)))) ?? 'nothing';

function print(rows) {
  const by = Object.groupBy(rows, worst);
  for (const kind of ['gap', 'suspicious', 'site', 'skipped']) {
    for (const row of by[kind] ?? []) {
      console.log(`\n${kind.padEnd(10)} ${row.name} (${reach(row)})`);
      const seen = new Set();
      for (const op of row.ops.filter((o) => o.class !== 'ok')) {
        const reason = (op.reason ?? '').replace(/\s+/g, ' ').slice(0, 260);
        const key = `${op.op.split(' ')[0]} ${reason}`;
        if (seen.has(key)) continue;
        seen.add(key);
        console.log(`    ${op.class.padEnd(10)} ${op.op}: ${reason}${op.reviewed ? `\n               reviewed: ${op.reviewed.replace(/\s+/g, ' ').slice(0, 260)}` : ''}`);
      }
    }
  }
  console.log(`\n${rows.length} extensions: ${Object.keys(RANK).map((k) => `${by[k]?.length ?? 0} ${k}`).join(', ')}`);
}

function compare(before, after) {
  const order = ['nothing', 'open', 'sources', 'latest', 'popular', 'mangaUpdate', 'pages', 'image'];
  const old = new Map(before.rows.map((row) => [row.name.replace(/-v[^-]*$/, ''), row]));
  let worse = 0;
  for (const row of after.rows) {
    const previous = old.get(row.name.replace(/-v[^-]*$/, ''));
    if (!previous) continue;
    const [a, b] = [order.indexOf(reach(previous)), order.indexOf(reach(row))];
    const [x, y] = [previous, row].map((r) => r.ops.filter((o) => o.class === 'gap').length);
    if (a === b && x === y) continue;
    const isWorse = b < a || y > x;
    worse += isWorse;
    console.log(`${isWorse ? 'WORSE ' : 'better'} ${row.name}: ${reach(previous)} -> ${reach(row)}, gaps ${x} -> ${y}`);
  }
  console.log(`${worse} worse`);
  return worse;
}

if (options.compare) {
  const [before, after] = positionals.map((file) => JSON.parse(fs.readFileSync(file, 'utf8')));
  process.exit(compare(before, after) ? 1 : 0);
}
if (!options.apks) throw new Error('--apks <dir> is required');

const only = options.only?.split(',');
const apks = fs.readdirSync(options.apks)
  .filter((file) => file.endsWith('.apk'))
  .filter((file) => !only || only.some((name) => file.includes(`tachiyomi-${name}-`) || file.includes(`tachiyomi-${name}.`)))
  .sort((a, b) => a.replace(/^.*tachiyomi-/, '').localeCompare(b.replace(/^.*tachiyomi-/, '')));
const work = fs.mkdtempSync(path.join(os.tmpdir(), 'census-'));
const browser = await launchWebKit();
const rows = [];
const queue = [...apks];
const save = () => fs.writeFileSync(options.out, `${JSON.stringify({
  schema: 1,
  generatedAt: new Date().toISOString(),
  wasm: crypto.createHash('sha256').update(fs.readFileSync(options.wasm)).digest('hex'),
  webview: !!browser,
  rows: rows.toSorted((a, b) => a.name.localeCompare(b.name)),
}, null, 1)}\n`);
await Promise.all(Array.from({ length: Number(options.jobs) }, async () => {
  for (let apk = queue.shift(); apk; apk = queue.shift()) {
    const started = performance.now();
    const row = await census(path.join(options.apks, apk), work, browser);
    rows.push(row);
    save();
    console.error(`[${rows.length}/${apks.length}] ${worst(row).padEnd(10)} ${row.name} ${Math.round((performance.now() - started) / 1000)}s`);
  }
}));
await browser?.close();
fs.rmSync(work, { recursive: true, force: true });
print(rows);
process.exit(0);
