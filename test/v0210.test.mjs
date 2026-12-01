// Offline unit & regression tests for:
// 1. GoDa (zh.baozimhorg v1.6.39) KeiSource filter fetching, in-memory cacheDir VFS on WASI,
//    LinkedHashMapSerializer encodeToJsonElement/decodeFromJsonElement, and per-handle filter caching.
// 2. Direct (unminified) KeiSource filter API (`getSupportsFilterFetching` / `fetchFilterData` /
//    `getFilterList(JsonElement?)`) including enabled, disabled, and failed fetch fallback.
// 3. `preferences` idempotency (5x repeated calls + interleaved setPreference/exportPrefs),
//    non-null `kind` on PreferenceScreen/PreferenceCategory nodes, and multi-source isolation.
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

function uleb128(n) {
  const out = [];
  do {
    let b = n & 0x7f;
    n >>>= 7;
    if (n !== 0) b |= 0x80;
    out.push(b);
  } while (n !== 0);
  return out;
}

function adler32(buf) {
  let a = 1;
  let b = 0;
  for (let i = 0; i < buf.length; i++) {
    a = (a + buf[i]) % 65521;
    b = (b + a) % 65521;
  }
  return ((b << 16) | a) >>> 0;
}

function buildDex({
  extraStrings = [],
  extraTypes = [],
  extraProtos = [],
  extraFields = [],
  extraMethods = [],
  probeIfaces = [],
  probeFields = () => [],
  probeExtraMethods = () => [],
  customGetName = ({ sIdx }) => ({ regs: 2, ins: 1, outs: 0, insns: [0x001a, sIdx('ProbeSource'), 0x0011] }),
}) {
  const baseStrings = [
    '<init>',
    'J',
    'L',
    'Leu/kanade/tachiyomi/source/online/HttpSource;',
    'Ljava/lang/String;',
    'Ltest/ProbeSource;',
    'ProbeSource',
    'V',
    'Z',
    'en',
    'getBaseUrl',
    'getId',
    'getLang',
    'getName',
    'getSupportsLatest',
    'https://www.example.com',
  ];
  const autoStrings = [
    ...extraStrings,
    ...extraTypes,
    ...probeIfaces,
    ...extraProtos.map(([s]) => s),
    ...extraFields.flatMap(([c, t, n]) => [c, t, n]),
    ...extraMethods.map(([, , , n]) => n),
  ];
  const strings = [...new Set([...baseStrings, ...autoStrings])].sort((a, b) =>
    Buffer.compare(Buffer.from(a, 'utf8'), Buffer.from(b, 'utf8'))
  );
  const sIdx = (s) => {
    const i = strings.indexOf(s);
    if (i < 0) throw new Error(`missing string: ${s}`);
    return i;
  };

  const baseTypes = [
    'J',
    'Leu/kanade/tachiyomi/source/online/HttpSource;',
    'Ljava/lang/String;',
    'Ltest/ProbeSource;',
    'V',
    'Z',
  ];
  const types = [
    ...new Set([
      ...baseTypes,
      ...extraTypes,
      ...probeIfaces,
      ...extraFields.flatMap(([c, t]) => [c, t]),
    ]),
  ].sort((a, b) => sIdx(a) - sIdx(b));
  const tIdx = (t) => {
    const i = types.indexOf(t);
    if (i < 0) throw new Error(`missing type: ${t}`);
    return i;
  };

  const rawProtos = [
    ['J', 'J', []],
    ['L', 'Ljava/lang/String;', []],
    ['V', 'V', []],
    ['Z', 'Z', []],
    ...extraProtos,
  ];
  const protoMap = new Map();
  for (const p of rawProtos) protoMap.set(`${p[1]}|${p[2].join(',')}`, p);
  const protos = [...protoMap.values()].sort((a, b) => {
    const r = tIdx(a[1]) - tIdx(b[1]);
    if (r !== 0) return r;
    const len = Math.min(a[2].length, b[2].length);
    for (let i = 0; i < len; i++) {
      const p = tIdx(a[2][i]) - tIdx(b[2][i]);
      if (p !== 0) return p;
    }
    return a[2].length - b[2].length;
  });
  const pIdx = (ret, params) => {
    const key = `${ret}|${params.join(',')}`;
    const i = protos.findIndex(([, r, p]) => `${r}|${p.join(',')}` === key);
    if (i < 0) throw new Error(`missing proto: ${key}`);
    return i;
  };

  const fieldMap = new Map();
  for (const f of extraFields) fieldMap.set(`${f[0]}|${f[2]}|${f[1]}`, f);
  const fields = [...fieldMap.values()].sort((a, b) => {
    const c = tIdx(a[0]) - tIdx(b[0]);
    if (c !== 0) return c;
    const n = sIdx(a[2]) - sIdx(b[2]);
    if (n !== 0) return n;
    return tIdx(a[1]) - tIdx(b[1]);
  });
  const fIdx = (cls, name) => {
    const i = fields.findIndex(([c, , n]) => c === cls && n === name);
    if (i < 0) throw new Error(`missing field: ${cls}.${name}`);
    return i;
  };

  const rawMethods = [
    ['Leu/kanade/tachiyomi/source/online/HttpSource;', 'V', [], '<init>'],
    ['Ltest/ProbeSource;', 'V', [], '<init>'],
    ['Ltest/ProbeSource;', 'Ljava/lang/String;', [], 'getBaseUrl'],
    ['Ltest/ProbeSource;', 'J', [], 'getId'],
    ['Ltest/ProbeSource;', 'Ljava/lang/String;', [], 'getLang'],
    ['Ltest/ProbeSource;', 'Ljava/lang/String;', [], 'getName'],
    ['Ltest/ProbeSource;', 'Z', [], 'getSupportsLatest'],
    ...extraMethods,
  ];
  const methodMap = new Map();
  for (const m of rawMethods) methodMap.set(`${m[0]}|${m[3]}|${m[1]}|${m[2].join(',')}`, m);
  const methods = [...methodMap.values()].sort((a, b) => {
    const c = tIdx(a[0]) - tIdx(b[0]);
    if (c !== 0) return c;
    const n = sIdx(a[3]) - sIdx(b[3]);
    if (n !== 0) return n;
    return pIdx(a[1], a[2]) - pIdx(b[1], b[2]);
  });
  const mIdx = (cls, name, ret = null, params = null) => {
    const i = methods.findIndex(
      ([c, r, p, n]) =>
        c === cls &&
        n === name &&
        (ret === null || r === ret) &&
        (params === null || p.join(',') === params.join(','))
    );
    if (i < 0) throw new Error(`missing method: ${cls}.${name}`);
    return i;
  };

  const parts = [];
  let cursor = 0;
  const push = (buf) => {
    const off = cursor;
    parts.push(buf);
    cursor += buf.length;
    return off;
  };
  const align4 = () => {
    const pad = (4 - (cursor & 3)) & 3;
    if (pad) push(Buffer.alloc(pad));
  };

  const headerSize = 0x70;
  const strIdsOff = headerSize;
  const typeIdsOff = strIdsOff + strings.length * 4;
  const protoIdsOff = typeIdsOff + types.length * 4;
  const fieldIdsOff = protoIdsOff + protos.length * 12;
  const methIdsOff = fieldIdsOff + fields.length * 8;
  const classDefsOff = methIdsOff + methods.length * 8;
  const dataOff = classDefsOff + 32;
  push(Buffer.alloc(dataOff));

  const strDataOffs = strings.map((s) => {
    const utf8 = Buffer.from(s, 'utf8');
    return push(Buffer.concat([Buffer.from(uleb128(s.length)), utf8, Buffer.from([0])]));
  });

  const typeListOffs = new Map();
  for (const [, , params] of protos) {
    if (!params.length) continue;
    const key = params.join(',');
    if (typeListOffs.has(key)) continue;
    align4();
    const b = Buffer.alloc(4 + params.length * 2);
    b.writeUInt32LE(params.length, 0);
    params.forEach((p, idx) => b.writeUInt16LE(tIdx(p), 4 + idx * 2));
    typeListOffs.set(key, push(b));
  }

  function emitCode(regs, ins, outs, insns) {
    align4();
    const b = Buffer.alloc(16 + insns.length * 2);
    b.writeUInt16LE(regs, 0);
    b.writeUInt16LE(ins, 2);
    b.writeUInt16LE(outs, 4);
    b.writeUInt16LE(0, 6);
    b.writeUInt32LE(0, 8);
    b.writeUInt32LE(insns.length, 12);
    insns.forEach((w, idx) => b.writeUInt16LE(w, 16 + idx * 2));
    return push(b);
  }

  const nameCode = customGetName({ sIdx, tIdx, fIdx, mIdx });
  const extraDefs = probeExtraMethods({ sIdx, tIdx, fIdx, mIdx });
  const fieldDefs = probeFields({ fIdx });
  const staticFieldDefs = fieldDefs.filter((f) => f.static).sort((a, b) => a.idx - b.idx);
  const instFieldDefs = fieldDefs.filter((f) => !f.static).sort((a, b) => a.idx - b.idx);

  const directMethods = [
    {
      idx: mIdx('Ltest/ProbeSource;', '<init>'),
      acc: 0x10001,
      code: emitCode(1, 1, 1, [0x1070, mIdx('Leu/kanade/tachiyomi/source/online/HttpSource;', '<init>'), 0x0000, 0x000e]),
    },
    ...extraDefs
      .filter((m) => m.direct)
      .map((m) => ({ idx: m.idx, acc: m.acc ?? 1, code: emitCode(m.regs, m.ins, m.outs, m.insns) })),
  ].sort((a, b) => a.idx - b.idx);

  const virtualMethods = [
    {
      idx: mIdx('Ltest/ProbeSource;', 'getBaseUrl'),
      acc: 1,
      code: emitCode(2, 1, 0, [0x001a, sIdx('https://www.example.com'), 0x0011]),
    },
    {
      idx: mIdx('Ltest/ProbeSource;', 'getId'),
      acc: 1,
      code: emitCode(3, 1, 0, [0x0016, 42, 0x0010]),
    },
    {
      idx: mIdx('Ltest/ProbeSource;', 'getLang'),
      acc: 1,
      code: emitCode(2, 1, 0, [0x001a, sIdx('en'), 0x0011]),
    },
    {
      idx: mIdx('Ltest/ProbeSource;', 'getName'),
      acc: 1,
      code: emitCode(nameCode.regs, nameCode.ins, nameCode.outs, nameCode.insns),
    },
    {
      idx: mIdx('Ltest/ProbeSource;', 'getSupportsLatest'),
      acc: 1,
      code: emitCode(2, 1, 0, [0x0012, 0x000f]),
    },
    ...extraDefs
      .filter((m) => !m.direct)
      .map((m) => ({ idx: m.idx, acc: m.acc ?? 1, code: emitCode(m.regs, m.ins, m.outs, m.insns) })),
  ].sort((a, b) => a.idx - b.idx);

  const cdBytes = [
    ...uleb128(staticFieldDefs.length),
    ...uleb128(instFieldDefs.length),
    ...uleb128(directMethods.length),
    ...uleb128(virtualMethods.length),
  ];
  for (const list of [staticFieldDefs, instFieldDefs]) {
    let prev = 0;
    for (const f of list) {
      cdBytes.push(...uleb128(f.idx - prev), ...uleb128(f.acc ?? 1));
      prev = f.idx;
    }
  }
  for (const list of [directMethods, virtualMethods]) {
    let prev = 0;
    for (const m of list) {
      cdBytes.push(...uleb128(m.idx - prev), ...uleb128(m.acc), ...uleb128(m.code));
      prev = m.idx;
    }
  }
  let ifaceOff = 0;
  if (probeIfaces.length) {
    align4();
    const b = Buffer.alloc(4 + probeIfaces.length * 2);
    b.writeUInt32LE(probeIfaces.length, 0);
    probeIfaces.forEach((iface, idx) => b.writeUInt16LE(tIdx(iface), 4 + idx * 2));
    ifaceOff = push(b);
  }

  const classDataOff = push(Buffer.from(cdBytes));
  align4();
  const mapOff = cursor;
  const mapBuf = Buffer.alloc(16);
  mapBuf.writeUInt32LE(1, 0);
  mapBuf.writeUInt16LE(0x1000, 4);
  mapBuf.writeUInt32LE(1, 8);
  mapBuf.writeUInt32LE(mapOff, 12);
  push(mapBuf);

  const dex = Buffer.concat(parts);
  dex.write('dex\n035\0', 0, 'ascii');
  dex.writeUInt32LE(dex.length, 32);
  dex.writeUInt32LE(headerSize, 36);
  dex.writeUInt32LE(0x12345678, 40);
  dex.writeUInt32LE(mapOff, 52);
  dex.writeUInt32LE(strings.length, 56);
  dex.writeUInt32LE(strIdsOff, 60);
  dex.writeUInt32LE(types.length, 64);
  dex.writeUInt32LE(typeIdsOff, 68);
  dex.writeUInt32LE(protos.length, 72);
  dex.writeUInt32LE(protoIdsOff, 76);
  dex.writeUInt32LE(fields.length, 80);
  dex.writeUInt32LE(fields.length ? fieldIdsOff : 0, 84);
  dex.writeUInt32LE(methods.length, 88);
  dex.writeUInt32LE(methIdsOff, 92);
  dex.writeUInt32LE(1, 96);
  dex.writeUInt32LE(classDefsOff, 100);
  dex.writeUInt32LE(dex.length - dataOff, 104);
  dex.writeUInt32LE(dataOff, 108);

  strDataOffs.forEach((off, i) => dex.writeUInt32LE(off, strIdsOff + i * 4));
  types.forEach((t, i) => dex.writeUInt32LE(sIdx(t), typeIdsOff + i * 4));
  protos.forEach(([shorty, ret, params], i) => {
    const o = protoIdsOff + i * 12;
    dex.writeUInt32LE(sIdx(shorty), o);
    dex.writeUInt32LE(tIdx(ret), o + 4);
    dex.writeUInt32LE(params.length ? typeListOffs.get(params.join(',')) : 0, o + 8);
  });
  fields.forEach(([cls, ty, name], i) => {
    const o = fieldIdsOff + i * 8;
    dex.writeUInt16LE(tIdx(cls), o);
    dex.writeUInt16LE(tIdx(ty), o + 2);
    dex.writeUInt32LE(sIdx(name), o + 4);
  });
  methods.forEach(([cls, ret, params, name], i) => {
    const o = methIdsOff + i * 8;
    dex.writeUInt16LE(tIdx(cls), o);
    dex.writeUInt16LE(pIdx(ret, params), o + 2);
    dex.writeUInt32LE(sIdx(name), o + 4);
  });
  dex.writeUInt32LE(tIdx('Ltest/ProbeSource;'), classDefsOff);
  dex.writeUInt32LE(1, classDefsOff + 4);
  dex.writeUInt32LE(tIdx('Leu/kanade/tachiyomi/source/online/HttpSource;'), classDefsOff + 8);
  dex.writeUInt32LE(ifaceOff, classDefsOff + 12);
  dex.writeUInt32LE(0xffffffff, classDefsOff + 16);
  dex.writeUInt32LE(0, classDefsOff + 20);
  dex.writeUInt32LE(classDataOff, classDefsOff + 24);
  dex.writeUInt32LE(0, classDefsOff + 28);
  dex.writeUInt32LE(adler32(dex.subarray(12)), 8);
  return dex;
}

// ---------------------------------------------------------------------------
// Mock HTML for GoDa (zh.baozimhorg v1.6.39)
// ---------------------------------------------------------------------------
const GODA_HOTS_HTML = `<!doctype html><html><body>
<div><div><h2>热门分类</h2>
  <a href="/hots">#全部</a>
  <a href="/manga-genre/kr">#韩漫</a>
  <a href="/manga-genre/cn">国漫</a>
</div></div>
<div class="container"><div class="cardlist">
  <div class="pb-2"><a href="/manga/hot-1/"><img src="https://img.example/hot1.jpg" /><h3>热门漫画A</h3></a></div>
  <div class="pb-2"><a href="/manga/hot-2/"><img src="https://img.example/hot2.jpg" /><h3>热门漫画B</h3></a></div>
</div></div>
</body></html>`;

const GODA_KR_HTML = `<!doctype html><html><body>
<div class="container"><div class="cardlist">
  <div class="pb-2"><a href="/manga/kr-1/"><img src="https://img.example/kr1.jpg" /><h3>韩漫专属A</h3></a></div>
</div></div>
</body></html>`;

const GODA_SEARCH_HTML = `<!doctype html><html><body>
<div class="container"><div class="cardlist">
  <div class="pb-2"><a href="/manga/naruto-1/"><img src="https://img.example/n1.jpg" /><h3>火影忍者测试</h3></a></div>
</div></div>
</body></html>`;

// ---------------------------------------------------------------------------
// 1. GoDa (zh.baozimhorg v1.6.39) offline end-to-end: filters, genre search,
//    keyword search, per-handle cache (fetchFilterData fires once), and failure resilience.
// ---------------------------------------------------------------------------
test('GoDa zh.baozimhorg 1.6.39: filters, genre search, keyword search, and per-handle filter cache', async () => {
  const requests = [];
  const vm = await createDexvm({
    wasmBytes,
    http: (reqJson) => {
      const req = JSON.parse(reqJson);
      requests.push(`${req.method} ${req.url}`);
      let html = GODA_HOTS_HTML;
      if (req.url.includes('/manga-genre/kr/page/1')) html = GODA_KR_HTML;
      else if (req.url.includes('/s/')) html = GODA_SEARCH_HTML;
      return JSON.stringify({
        status: 200,
        headers: [['content-type', 'text/html; charset=utf-8']],
        bodyBase64: Buffer.from(html, 'utf8').toString('base64'),
        finalUrl: req.url,
      });
    },
  });

  const apk = fs.readFileSync(path.join(FIXTURES, 'tachiyomi-zh.baozimhorg-v1.6.39.apk'));
  const { handle } = vm.call('open', { apkBase64: apk.toString('base64') });
  const srcs = vm.call('sources', { handle });
  assert.equal(srcs.length, 1);
  assert.equal(srcs[0].id, '774030471139699415');
  const sid = srcs[0].id;

  // 1) filters: header + "分类" select with '#' stripped; exactly 1 HTTP call to /hots/page/1
  const filters = vm.call('filters', { handle, sourceId: sid });
  assert.equal(vm.trapped, false);
  assert.equal(requests.length, 1);
  assert.equal(requests[0], 'GET https://baozimh.org/hots/page/1');
  assert.equal(filters.length, 2);
  assert.equal(filters[0].kind, 'header');
  assert.equal(filters[1].kind, 'select');
  assert.equal(filters[1].name, '分类');
  assert.deepEqual(filters[1].options, ['全部', '韩漫', '国漫']);

  // 2) popular (baseline)
  requests.length = 0;
  const pop = vm.call('popular', { handle, sourceId: sid, page: 1 });
  assert.deepEqual(
    pop.mangas.map((m) => m.title),
    ['热门漫画A', '热门漫画B']
  );

  // 3) search with empty query + selected genre index 1 ("韩漫"):
  //    must hit /manga-genre/kr/page/1 and NOT re-fetch /hots/page/1
  requests.length = 0;
  const genreRes = vm.call('search', {
    handle,
    sourceId: sid,
    page: 1,
    query: '',
    filters: [{ name: '分类', state: 1 }],
  });
  assert.deepEqual(requests, ['GET https://baozimh.org/manga-genre/kr/page/1']);
  assert.deepEqual(
    genreRes.mangas.map((m) => m.title),
    ['韩漫专属A']
  );

  // 4) keyword search: hits /s/<query>?page=1 and does NOT re-fetch /hots/page/1
  requests.length = 0;
  const kwRes = vm.call('search', {
    handle,
    sourceId: sid,
    page: 1,
    query: '火影',
    filters: [],
  });
  assert.equal(requests.length, 1);
  assert.equal(requests[0], 'GET https://baozimh.org/s/%E7%81%AB%E5%BD%B1?page=1');
  assert.deepEqual(
    kwRes.mangas.map((m) => m.title),
    ['火影忍者测试']
  );

  // 5) second filters() call on the same handle uses cache (0 HTTP calls)
  requests.length = 0;
  const filters2 = vm.call('filters', { handle, sourceId: sid });
  assert.equal(requests.length, 0);
  assert.deepEqual(filters2, filters);

  vm.call('close', { handle });
});

test('GoDa zh.baozimhorg 1.6.39: fetchFilterData HTTP 500 degrades gracefully and recovers on retry', async () => {
  let attempt = 0;
  const vm = await createDexvm({
    wasmBytes,
    http: (reqJson) => {
      const req = JSON.parse(reqJson);
      attempt++;
      if (attempt === 1) {
        return JSON.stringify({
          status: 500,
          headers: [['content-type', 'text/html']],
          bodyBase64: Buffer.from('error').toString('base64'),
          finalUrl: req.url,
        });
      }
      return JSON.stringify({
        status: 200,
        headers: [['content-type', 'text/html; charset=utf-8']],
        bodyBase64: Buffer.from(GODA_HOTS_HTML, 'utf8').toString('base64'),
        finalUrl: req.url,
      });
    },
  });

  const apk = fs.readFileSync(path.join(FIXTURES, 'tachiyomi-zh.baozimhorg-v1.6.39.apk'));
  const { handle } = vm.call('open', { apkBase64: apk.toString('base64') });
  const srcs = vm.call('sources', { handle });
  const sid = srcs[0].id;

  // Attempt 1 (HTTP 500): no trap, falls back to getFilterList(null) + hint header.
  const f1 = vm.call('filters', { handle, sourceId: sid });
  assert.equal(vm.trapped, false);
  assert.ok(Array.isArray(f1));
  assert.equal(attempt, 1);

  // Attempt 2 (HTTP 200): catch/finally properly released filterFetchInFlight, so retry populates genres.
  const f2 = vm.call('filters', { handle, sourceId: sid });
  assert.equal(attempt, 2);
  assert.equal(f2.length, 2);
  assert.equal(f2[1].name, '分类');
  assert.deepEqual(f2[1].options, ['全部', '韩漫', '国漫']);

  vm.call('close', { handle });
});

// ---------------------------------------------------------------------------
// 2. LinkedHashMapSerializer encodeToJsonElement + decodeFromJsonElement round-trip
//    + WASI-safe File.createTempFile(prefix, suffix) (no std::env::temp_dir / pid panic)
// ---------------------------------------------------------------------------
test('LinkedHashMapSerializer encodeToJsonElement/decodeFromJsonElement + File.createTempFile WASI safety', async () => {
  const dex = buildDex({
    extraStrings: ['a', 'b', 'valA', 'valB', 'pre', '.tmp'],
    extraTypes: [
      'Ljava/io/File;',
      'Ljava/lang/Object;',
      'Ljava/util/LinkedHashMap;',
      'Ljava/util/Map;',
      'Lkotlinx/serialization/DeserializationStrategy;',
      'Lkotlinx/serialization/KSerializer;',
      'Lkotlinx/serialization/SerializationStrategy;',
      'Lkotlinx/serialization/internal/LinkedHashMapSerializer;',
      'Lkotlinx/serialization/internal/StringSerializer;',
      'Lkotlinx/serialization/json/Json;',
      'Lkotlinx/serialization/json/Json$Default;',
      'Lkotlinx/serialization/json/JsonElement;',
    ],
    extraProtos: [
      ['LLL', 'Ljava/lang/Object;', ['Ljava/lang/Object;', 'Ljava/lang/Object;']],
      ['LLLL', 'Ljava/lang/Object;', ['Ljava/lang/Object;', 'Ljava/lang/Object;']],
      ['LL', 'Ljava/lang/Object;', ['Ljava/lang/Object;']],
      ['VLL', 'V', ['Lkotlinx/serialization/KSerializer;', 'Lkotlinx/serialization/KSerializer;']],
      [
        'LLL',
        'Lkotlinx/serialization/json/JsonElement;',
        ['Lkotlinx/serialization/SerializationStrategy;', 'Ljava/lang/Object;'],
      ],
      [
        'LLL',
        'Ljava/lang/Object;',
        ['Lkotlinx/serialization/DeserializationStrategy;', 'Lkotlinx/serialization/json/JsonElement;'],
      ],
      ['LLL', 'Ljava/io/File;', ['Ljava/lang/String;', 'Ljava/lang/String;']],
    ],
    extraFields: [
      ['Lkotlinx/serialization/internal/StringSerializer;', 'Lkotlinx/serialization/internal/StringSerializer;', 'INSTANCE'],
      ['Lkotlinx/serialization/json/Json;', 'Lkotlinx/serialization/json/Json$Default;', 'Default'],
    ],
    extraMethods: [
      ['Ljava/util/LinkedHashMap;', 'V', [], '<init>'],
      ['Ljava/util/Map;', 'Ljava/lang/Object;', ['Ljava/lang/Object;', 'Ljava/lang/Object;'], 'put'],
      ['Ljava/util/Map;', 'Ljava/lang/Object;', ['Ljava/lang/Object;'], 'get'],
      [
        'Lkotlinx/serialization/internal/LinkedHashMapSerializer;',
        'V',
        ['Lkotlinx/serialization/KSerializer;', 'Lkotlinx/serialization/KSerializer;'],
        '<init>',
      ],
      [
        'Lkotlinx/serialization/json/Json;',
        'Lkotlinx/serialization/json/JsonElement;',
        ['Lkotlinx/serialization/SerializationStrategy;', 'Ljava/lang/Object;'],
        'encodeToJsonElement',
      ],
      [
        'Lkotlinx/serialization/json/Json;',
        'Ljava/lang/Object;',
        ['Lkotlinx/serialization/DeserializationStrategy;', 'Lkotlinx/serialization/json/JsonElement;'],
        'decodeFromJsonElement',
      ],
      ['Ljava/io/File;', 'Ljava/io/File;', ['Ljava/lang/String;', 'Ljava/lang/String;'], 'createTempFile'],
      ['Ljava/io/File;', 'Z', [], 'exists'],
    ],
    // getName() creates a temp file via File.createTempFile("pre", ".tmp") (tests WASI safety),
    // builds LinkedHashMap{"a":"valA","b":"valB"}, encodes to JsonElement, decodes back to Map,
    // and returns map.get("b") == "valB".
    customGetName: ({ sIdx, tIdx, fIdx, mIdx }) => ({
      regs: 7,
      ins: 1,
      outs: 3,
      insns: [
        // File.createTempFile("pre", ".tmp") — must not panic on WASI
        0x001a, sIdx('pre'),
        0x011a, sIdx('.tmp'),
        0x2071, mIdx('Ljava/io/File;', 'createTempFile'), 0x0010,
        0x000c,
        // v0 = new LinkedHashMap()
        0x0022, tIdx('Ljava/util/LinkedHashMap;'),
        0x1070, mIdx('Ljava/util/LinkedHashMap;', '<init>'), 0x0000,
        // v0.put("a", "valA")
        0x011a, sIdx('a'),
        0x021a, sIdx('valA'),
        0x3072, mIdx('Ljava/util/Map;', 'put'), 0x0210,
        // v0.put("b", "valB")
        0x011a, sIdx('b'),
        0x021a, sIdx('valB'),
        0x3072, mIdx('Ljava/util/Map;', 'put'), 0x0210,
        // v1 = new LinkedHashMapSerializer(StringSerializer.INSTANCE, StringSerializer.INSTANCE)
        0x0262, fIdx('Lkotlinx/serialization/internal/StringSerializer;', 'INSTANCE'),
        0x0122, tIdx('Lkotlinx/serialization/internal/LinkedHashMapSerializer;'),
        0x3070, mIdx('Lkotlinx/serialization/internal/LinkedHashMapSerializer;', '<init>'), 0x0221,
        // v3 = Json.Default
        0x0362, fIdx('Lkotlinx/serialization/json/Json;', 'Default'),
        // v4 = v3.encodeToJsonElement(v1, v0)
        0x306e, mIdx('Lkotlinx/serialization/json/Json;', 'encodeToJsonElement'), 0x0013,
        0x040c,
        // v5 = v3.decodeFromJsonElement(v1, v4)
        0x306e, mIdx('Lkotlinx/serialization/json/Json;', 'decodeFromJsonElement'), 0x0413,
        0x050c,
        // v1 = "b"; return (String) ((Map) v5).get("b")
        0x011a, sIdx('b'),
        0x2072, mIdx('Ljava/util/Map;', 'get'), 0x0015,
        0x000c,
        0x001f, tIdx('Ljava/lang/String;'),
        0x0011,
      ],
    }),
  });

  const vm = await createDexvm({ wasmBytes, http: () => '{}' });
  const { handle } = vm.call('open', { apkBase64: dex.toString('base64') });
  const srcs = vm.call('sources', { handle });
  assert.equal(vm.trapped, false);
  assert.equal(srcs[0].name, 'valB');
  vm.call('close', { handle });
});

// ---------------------------------------------------------------------------
// 3. Direct (unminified) KeiSource filter API: supportsFilterFetching true/false/fail + caching
// ---------------------------------------------------------------------------
test('Direct KeiSource filter API: supportsFilterFetching=true caches fetchFilterData across filters + search', async () => {
  function buildDirectKeiSourceDex({ supportsFetch, failFetch }) {
    return buildDex({
      extraStrings: ['count', 'from-fetch', 'from-null', 'fetch boom', 'json-ok'],
      extraTypes: [
        'I',
        'Leu/kanade/tachiyomi/source/model/Filter$Header;',
        'Leu/kanade/tachiyomi/source/model/FilterList;',
        'Leu/kanade/tachiyomi/source/model/MangasPage;',
        'Ljava/lang/Object;',
        'Ljava/lang/RuntimeException;',
        'Ljava/util/ArrayList;',
        'Ljava/util/List;',
        'Lkotlin/coroutines/Continuation;',
        'Lkotlinx/serialization/json/JsonElement;',
        'Lkotlinx/serialization/json/JsonPrimitive;',
        'Lkotlinx/serialization/json/JsonElementKt;',
      ],
      extraProtos: [
        ['LL', 'Ljava/lang/Object;', ['Lkotlin/coroutines/Continuation;']],
        ['LL', 'Leu/kanade/tachiyomi/source/model/FilterList;', ['Lkotlinx/serialization/json/JsonElement;']],
        ['VL', 'V', ['Ljava/lang/String;']],
        ['VL', 'V', ['Ljava/util/List;']],
        ['ZL', 'Z', ['Ljava/lang/Object;']],
        ['LL', 'Lkotlinx/serialization/json/JsonPrimitive;', ['Ljava/lang/String;']],
        ['LI', 'Ljava/lang/String;', ['I']],
        [
          'LILLL',
          'Ljava/lang/Object;',
          ['I', 'Ljava/lang/String;', 'Leu/kanade/tachiyomi/source/model/FilterList;', 'Lkotlin/coroutines/Continuation;'],
        ],
        ['VLZ', 'V', ['Ljava/util/List;', 'Z']],
      ],
      extraFields: [['Ltest/ProbeSource;', 'I', 'count']],
      extraMethods: [
        ['Ltest/ProbeSource;', 'Z', [], 'getSupportsFilterFetching'],
        ['Ltest/ProbeSource;', 'Ljava/lang/Object;', ['Lkotlin/coroutines/Continuation;'], 'fetchFilterData'],
        [
          'Ltest/ProbeSource;',
          'Leu/kanade/tachiyomi/source/model/FilterList;',
          ['Lkotlinx/serialization/json/JsonElement;'],
          'getFilterList',
        ],
        [
          'Ltest/ProbeSource;',
          'Ljava/lang/Object;',
          ['I', 'Ljava/lang/String;', 'Leu/kanade/tachiyomi/source/model/FilterList;', 'Lkotlin/coroutines/Continuation;'],
          'getSearchManga',
        ],
        ['Leu/kanade/tachiyomi/source/model/Filter$Header;', 'V', ['Ljava/lang/String;'], '<init>'],
        ['Leu/kanade/tachiyomi/source/model/FilterList;', 'V', ['Ljava/util/List;'], '<init>'],
        ['Leu/kanade/tachiyomi/source/model/MangasPage;', 'V', ['Ljava/util/List;', 'Z'], '<init>'],
        ['Ljava/util/ArrayList;', 'V', [], '<init>'],
        ['Ljava/util/ArrayList;', 'Z', ['Ljava/lang/Object;'], 'add'],
        ['Ljava/lang/RuntimeException;', 'V', ['Ljava/lang/String;'], '<init>'],
        ['Lkotlinx/serialization/json/JsonElementKt;', 'Lkotlinx/serialization/json/JsonPrimitive;', ['Ljava/lang/String;'], 'JsonPrimitive'],
        ['Ljava/lang/String;', 'Ljava/lang/String;', ['I'], 'valueOf'],
      ],
      probeFields: ({ fIdx }) => [{ idx: fIdx('Ltest/ProbeSource;', 'count'), acc: 1, static: false }],
      // getName() returns String.valueOf(this.count) so the test can assert fetchFilterData ran once.
      customGetName: ({ fIdx, mIdx }) => ({
        regs: 2,
        ins: 1,
        outs: 1,
        insns: [
          0x1052, fIdx('Ltest/ProbeSource;', 'count'), // iget v0, v1, count
          0x1071, mIdx('Ljava/lang/String;', 'valueOf'), 0x0000,
          0x000c,
          0x0011,
        ],
      }),
      probeExtraMethods: ({ sIdx, tIdx, fIdx, mIdx }) => [
        {
          idx: mIdx('Ltest/ProbeSource;', 'getSupportsFilterFetching'),
          regs: 2,
          ins: 1,
          outs: 0,
          insns: [supportsFetch ? 0x1012 : 0x0012, 0x000f],
        },
        {
          idx: mIdx('Ltest/ProbeSource;', 'fetchFilterData'),
          regs: 4,
          ins: 2,
          outs: 2,
          insns: failFetch
            ? [
                // increment count, then throw RuntimeException("fetch boom")
                0x2052, fIdx('Ltest/ProbeSource;', 'count'),
                0x00d8, 0x0100,
                0x2059, fIdx('Ltest/ProbeSource;', 'count'),
                0x0022, tIdx('Ljava/lang/RuntimeException;'),
                0x011a, sIdx('fetch boom'),
                0x2070, mIdx('Ljava/lang/RuntimeException;', '<init>'), 0x0010,
                0x0027,
              ]
            : [
                // increment this.count, return JsonElementKt.JsonPrimitive("json-ok")
                0x2052, fIdx('Ltest/ProbeSource;', 'count'),
                0x00d8, 0x0100,
                0x2059, fIdx('Ltest/ProbeSource;', 'count'),
                0x001a, sIdx('json-ok'),
                0x1071, mIdx('Lkotlinx/serialization/json/JsonElementKt;', 'JsonPrimitive'), 0x0000,
                0x000c,
                0x0011,
              ],
        },
        {
          // getFilterList(data): returns FilterList([Header(data == null ? "from-null" : "from-fetch")])
          idx: mIdx('Ltest/ProbeSource;', 'getFilterList'),
          regs: 5,
          ins: 2,
          outs: 2,
          insns: [
            // v3 = this, v4 = data
            0x0438, 0x0005, // if-eqz v4, +5 (jump to null branch)
            0x001a, sIdx('from-fetch'),
            0x0328, // goto +3
            0x001a, sIdx('from-null'),
            // v1 = new Filter$Header(v0)
            0x0122, tIdx('Leu/kanade/tachiyomi/source/model/Filter$Header;'),
            0x2070, mIdx('Leu/kanade/tachiyomi/source/model/Filter$Header;', '<init>'), 0x0001,
            // v2 = new ArrayList(); v2.add(v1)
            0x0222, tIdx('Ljava/util/ArrayList;'),
            0x1070, mIdx('Ljava/util/ArrayList;', '<init>'), 0x0002,
            0x206e, mIdx('Ljava/util/ArrayList;', 'add'), 0x0012,
            // v0 = new FilterList(v2); return v0
            0x0022, tIdx('Leu/kanade/tachiyomi/source/model/FilterList;'),
            0x2070, mIdx('Leu/kanade/tachiyomi/source/model/FilterList;', '<init>'), 0x0020,
            0x0011,
          ],
        },
        {
          // getSearchManga(page, query, filters, cont): returns empty MangasPage
          idx: mIdx('Ltest/ProbeSource;', 'getSearchManga'),
          regs: 7,
          ins: 5,
          outs: 3,
          insns: [
            0x0022, tIdx('Ljava/util/ArrayList;'),
            0x1070, mIdx('Ljava/util/ArrayList;', '<init>'), 0x0000,
            0x0112,
            0x0222, tIdx('Leu/kanade/tachiyomi/source/model/MangasPage;'),
            0x3070, mIdx('Leu/kanade/tachiyomi/source/model/MangasPage;', '<init>'), 0x0102,
            0x0211,
          ],
        },
      ],
    });
  }

  // Case A: supportsFilterFetching=true -> fetches once, cached across filters + search
  {
    const vm = await createDexvm({ wasmBytes, http: () => '{}' });
    const dex = buildDirectKeiSourceDex({ supportsFetch: true, failFetch: false });
    const { handle } = vm.call('open', { apkBase64: dex.toString('base64') });
    const sid = vm.call('sources', { handle })[0].id;

    const f1 = vm.call('filters', { handle, sourceId: sid });
    assert.equal(f1[0].name, 'from-fetch');
    assert.equal(vm.call('sources', { handle })[0].name, '1', 'fetchFilterData ran once');

    const f2 = vm.call('filters', { handle, sourceId: sid });
    assert.equal(f2[0].name, 'from-fetch');
    vm.call('search', { handle, sourceId: sid, page: 1, query: '', filters: [] });
    assert.equal(vm.call('sources', { handle })[0].name, '1', 'cached across filters and search');
    vm.call('close', { handle });
  }

  // Case B: supportsFilterFetching=false -> calls getFilterList(null), fetchFilterData never runs
  {
    const vm = await createDexvm({ wasmBytes, http: () => '{}' });
    const dex = buildDirectKeiSourceDex({ supportsFetch: false, failFetch: false });
    const { handle } = vm.call('open', { apkBase64: dex.toString('base64') });
    const sid = vm.call('sources', { handle })[0].id;

    const f = vm.call('filters', { handle, sourceId: sid });
    assert.equal(f[0].name, 'from-null');
    assert.equal(vm.call('sources', { handle })[0].name, '0');
    vm.call('close', { handle });
  }

  // Case C: supportsFilterFetching=true but fetchFilterData throws -> falls back to getFilterList(null)
  {
    const vm = await createDexvm({ wasmBytes, http: () => '{}' });
    const dex = buildDirectKeiSourceDex({ supportsFetch: true, failFetch: true });
    const { handle } = vm.call('open', { apkBase64: dex.toString('base64') });
    const sid = vm.call('sources', { handle })[0].id;

    const f = vm.call('filters', { handle, sourceId: sid });
    assert.equal(vm.trapped, false);
    assert.equal(f[0].name, 'from-null');
    vm.call('close', { handle });
  }
});

// ---------------------------------------------------------------------------
// 4. preferences idempotency (5x calls + interleaved setPreference/exportPrefs),
//    real class name in `kind` (never null), and multi-source isolation.
// ---------------------------------------------------------------------------
function assertAllKindsPresent(nodes) {
  for (const node of nodes) {
    assert.equal(typeof node.kind, 'string', `node kind must not be null: ${JSON.stringify(node)}`);
    assert.ok(node.kind.length > 0, `node kind must not be empty: ${JSON.stringify(node)}`);
    if (Array.isArray(node.children)) assertAllKindsPresent(node.children);
  }
}

test('preferences: 5x repeated calls on GoDa and MangaDex are deeply equal, non-null kind, no accumulation', async () => {
  // GoDa (zh.baozimhorg 1.6.39)
  {
    const vm = await createDexvm({ wasmBytes, http: () => '{}' });
    const apk = fs.readFileSync(path.join(FIXTURES, 'tachiyomi-zh.baozimhorg-v1.6.39.apk'));
    const { handle } = vm.call('open', { apkBase64: apk.toString('base64') });
    const sid = vm.call('sources', { handle })[0].id;

    const first = vm.call('preferences', { handle, sourceId: sid });
    assert.equal(first.length, 1);
    assert.equal(first[0].kind, 'androidx.preference.PreferenceScreen');
    assert.equal(first[0].children.length, 1);
    assert.equal(first[0].children[0].key, 'preferred_mirror');
    assertAllKindsPresent(first);

    const p2 = vm.call('preferences', { handle, sourceId: sid });
    vm.call('setPreference', { handle, sourceId: sid, key: 'preferred_mirror', value: '2' });
    const exported = vm.call('exportPrefs', { handle });
    assert.equal(exported[`source_${sid}`]?.preferred_mirror, '2');
    const p3 = vm.call('preferences', { handle, sourceId: sid });
    const p4 = vm.call('preferences', { handle, sourceId: sid });
    const p5 = vm.call('preferences', { handle, sourceId: sid });

    assert.deepEqual(p2, first);
    assert.deepEqual(p3, first);
    assert.deepEqual(p4, first);
    assert.deepEqual(p5, first);
    vm.call('close', { handle });
  }

  // MangaDex (all.mangadex 1.6.5) — multi-source handle
  {
    const vm = await createDexvm({ wasmBytes, http: () => '{}' });
    const apk = fs.readFileSync(path.join(FIXTURES, 'tachiyomi-all.mangadex-v1.6.5.apk'));
    const { handle } = vm.call('open', { apkBase64: apk.toString('base64') });
    const srcs = vm.call('sources', { handle });
    const sid0 = srcs[0].id;
    const sid1 = srcs[1].id;

    const first = vm.call('preferences', { handle, sourceId: sid0 });
    assert.equal(first.length, 1);
    assert.equal(first[0].kind, 'androidx.preference.PreferenceScreen');
    assert.ok(first[0].children.length >= 10);
    assertAllKindsPresent(first);

    for (let i = 2; i <= 5; i++) {
      if (i === 3) {
        vm.call('setPreference', { handle, sourceId: sid0, key: 'dataSaverV5_all', value: true });
        vm.call('exportPrefs', { handle });
      }
      const next = vm.call('preferences', { handle, sourceId: sid0 });
      assert.deepEqual(next, first, `MangaDex preferences call #${i} must equal call #1`);
    }

    // Querying a different sourceId on the same handle must not leak screens.
    const other = vm.call('preferences', { handle, sourceId: sid1 });
    assert.equal(other.length, 1);
    assertAllKindsPresent(other);
    assert.deepEqual(vm.call('preferences', { handle, sourceId: sid0 }), first);
    vm.call('close', { handle });
  }
});

// ---------------------------------------------------------------------------
// 5. sources[].configurable reflects `source is ConfigurableSource` without
//    invoking setupPreferenceScreen.
// ---------------------------------------------------------------------------
test('sources[].configurable reflects ConfigurableSource interface without running setupPreferenceScreen', async () => {
  const vm = await createDexvm({ wasmBytes, http: () => '{}' });

  // Real fixtures: configurable vs non-configurable
  const fixtureCases = [
    ['tachiyomi-zh.baozimhorg-v1.6.39.apk', true],
    ['tachiyomi-all.mangadex-v1.6.5.apk', true],
    ['tachiyomi-en.mangapill-v1.6.1.apk', false],
    ['tachiyomi-en.comickfan-v1.6.4.apk', false],
  ];
  for (const [name, want] of fixtureCases) {
    const apk = fs.readFileSync(path.join(FIXTURES, name));
    const { handle } = vm.call('open', { apkBase64: apk.toString('base64') });
    const srcs = vm.call('sources', { handle });
    assert.ok(srcs.length > 0);
    for (const s of srcs) {
      assert.equal(s.configurable, want, `${name} (${s.name}) expected configurable=${want}`);
    }
    vm.call('close', { handle });
  }

  // Synthetic ConfigurableSource whose setupPreferenceScreen throws if ever called:
  // `sources` must report configurable=true without throwing.
  {
    const dex = buildDex({
      extraStrings: ['setupPreferenceScreen must not be called'],
      extraTypes: ['Landroidx/preference/PreferenceScreen;', 'Ljava/lang/RuntimeException;'],
      extraProtos: [
        ['VL', 'V', ['Landroidx/preference/PreferenceScreen;']],
        ['VL', 'V', ['Ljava/lang/String;']],
      ],
      extraMethods: [
        ['Ltest/ProbeSource;', 'V', ['Landroidx/preference/PreferenceScreen;'], 'setupPreferenceScreen'],
        ['Ljava/lang/RuntimeException;', 'V', ['Ljava/lang/String;'], '<init>'],
      ],
      probeIfaces: ['Leu/kanade/tachiyomi/source/ConfigurableSource;'],
      probeExtraMethods: ({ sIdx, tIdx, mIdx }) => [
        {
          idx: mIdx('Ltest/ProbeSource;', 'setupPreferenceScreen'),
          regs: 4,
          ins: 2,
          outs: 2,
          insns: [
            0x0022, tIdx('Ljava/lang/RuntimeException;'),
            0x011a, sIdx('setupPreferenceScreen must not be called'),
            0x2070, mIdx('Ljava/lang/RuntimeException;', '<init>'), 0x0010,
            0x0027,
          ],
        },
      ],
    });
    const { handle } = vm.call('open', { apkBase64: dex.toString('base64') });
    const srcs = vm.call('sources', { handle });
    assert.equal(srcs[0].configurable, true);
    assert.throws(() => vm.call('preferences', { handle, sourceId: srcs[0].id }), /must not be called/);
    vm.call('close', { handle });
  }

  // Plain HttpSource (does not implement ConfigurableSource): configurable=false
  {
    const dex = buildDex({});
    const { handle } = vm.call('open', { apkBase64: dex.toString('base64') });
    const srcs = vm.call('sources', { handle });
    assert.equal(srcs[0].configurable, false);
    vm.call('close', { handle });
  }
});
