// Acceptance tests for all P0 Mihon source compatibility items:
// 1. JavaScriptEngine & Duktape shims backed by host.eval_js
// 2. NetworkHelper.getCloudflareClient() & RequestsKt.PUT / DELETE
// 3. RateLimitInterceptorKt.rateLimit & SpecificHostRateLimitInterceptorKt.rateLimitHost
//    (including Kotlin inline-class mangled Duration overloads + real sliding-window sleep)
// 4. PkceUtil.INSTANCE.generateCodeVerifier()
// 5. SManga.updateStrategy (ALWAYS_UPDATE / ONLY_FETCH_ONCE), SChapter.chapterNumber,
//    and homeUrl / mangaUrl / chapterUrl ops
// 6. AndroidManifest.xml <meta-data> parsing (nsfw, contentWarning, extensionLib,
//    sourceClass, metaData) & icon op on real fixture APKs
// 7. ResolvableSource (ext-lib 1.5+): resolvable flag & resolveUri op (manga/chapter/unknown)
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import vmMod from 'node:vm';
import { createDexvm } from '../dexvm-host.js';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const WASM = process.env.DEXVM_WASM || path.join(ROOT, 'dist', 'dexvm_bridge.wasm');
const FIXTURES = path.join(ROOT, 'test', 'fixtures');
const wasmBytes = fs.readFileSync(WASM);

function evalJsNode(src) {
  return JSON.stringify({ ok: true, value: vmMod.runInNewContext(src, {}, { timeout: 2000 }) });
}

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

// Dalvik bytecode helpers
const inv35c = (op, methodIdx, regs) => {
  const n = regs.length;
  const r = [regs[0] ?? 0, regs[1] ?? 0, regs[2] ?? 0, regs[3] ?? 0, regs[4] ?? 0];
  return [op | (n << 12) | (r[4] << 8), methodIdx, r[0] | (r[1] << 4) | (r[2] << 8) | (r[3] << 12)];
};
const invokeVirtual = (m, regs) => inv35c(0x6e, m, regs);
const invokeDirect = (m, regs) => inv35c(0x70, m, regs);
const invokeStatic = (m, regs) => inv35c(0x71, m, regs);
const invokeRangeStatic = (m, firstReg, count) => [0x77 | (count << 8), m, firstReg];
const moveResultObj = (v) => 0x0c | (v << 8);
const const4 = (v, lit) => 0x12 | (v << 8) | ((lit & 0xf) << 12);
const const16 = (v, lit) => [0x13 | (v << 8), lit & 0xffff];
const const32 = (v, val) => [0x14 | (v << 8), val & 0xffff, (val >>> 16) & 0xffff];
const constWide16 = (v, lit) => [0x16 | (v << 8), lit & 0xffff];
const constString = (v, s) => [0x1a | (v << 8), s];
const newInstance = (v, t) => [0x22 | (v << 8), t];
const sgetObject = (v, f) => [0x62 | (v << 8), f];
const returnVoid = () => 0x0e;
const returnObj = (v) => 0x11 | (v << 8);
const ifEqz = (v, off) => [0x38 | (v << 8), off & 0xffff];
const floatBits = (f) => {
  const b = Buffer.alloc(4);
  b.writeFloatLE(f, 0);
  return b.readUInt32LE(0);
};

function buildTestDex({
  extraStrings = [],
  extraTypes = [],
  extraProtos = [],
  extraFields = [],
  extraMethods = [],
  interfaces = [],
  customGetName = null,
  customVirtualMethods = [],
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
    'https://probe.test',
  ];
  const strings = [...new Set([...baseStrings, ...extraStrings, ...interfaces])].sort((a, b) =>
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
  const types = [...new Set([...baseTypes, ...extraTypes, ...interfaces])].sort(
    (a, b) => sIdx(a) - sIdx(b)
  );
  const tIdx = (t) => {
    const i = types.indexOf(t);
    if (i < 0) throw new Error(`missing type: ${t}`);
    return i;
  };

  const protoMap = new Map();
  const addProto = (shorty, ret, params) => {
    const key = `${ret}|${params.join(',')}`;
    if (!protoMap.has(key)) protoMap.set(key, [shorty, ret, params]);
  };
  addProto('J', 'J', []);
  addProto('L', 'Ljava/lang/String;', []);
  addProto('V', 'V', []);
  addProto('Z', 'Z', []);
  for (const [shorty, ret, params] of extraProtos) addProto(shorty, ret, params);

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

  const fields = [...extraFields].sort((a, b) => {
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

  const allMethods = [
    ['Leu/kanade/tachiyomi/source/online/HttpSource;', 'V', [], '<init>'],
    ['Ltest/ProbeSource;', 'V', [], '<init>'],
    ['Ltest/ProbeSource;', 'Ljava/lang/String;', [], 'getBaseUrl'],
    ['Ltest/ProbeSource;', 'J', [], 'getId'],
    ['Ltest/ProbeSource;', 'Ljava/lang/String;', [], 'getLang'],
    ['Ltest/ProbeSource;', 'Ljava/lang/String;', [], 'getName'],
    ['Ltest/ProbeSource;', 'Z', [], 'getSupportsLatest'],
    ...extraMethods,
  ].sort((a, b) => {
    const c = tIdx(a[0]) - tIdx(b[0]);
    if (c !== 0) return c;
    const n = sIdx(a[3]) - sIdx(b[3]);
    if (n !== 0) return n;
    return pIdx(a[1], a[2]) - pIdx(b[1], b[2]);
  });
  const mIdx = (cls, name, ret = null, params = null) => {
    const i = allMethods.findIndex(
      ([c, r, p, n]) =>
        c === cls &&
        n === name &&
        (ret === null || r === ret) &&
        (params === null || p.join(',') === params.join(','))
    );
    if (i < 0) throw new Error(`missing method: ${cls}.${name}`);
    return i;
  };

  const helpers = { sIdx, tIdx, fIdx, mIdx };
  const probeMethods = [
    {
      idx: mIdx('Ltest/ProbeSource;', '<init>'),
      direct: true,
      access: 0x10001,
      code: {
        regs: 1,
        ins: 1,
        outs: 1,
        insns: [
          ...invokeDirect(mIdx('Leu/kanade/tachiyomi/source/online/HttpSource;', '<init>'), [0]),
          returnVoid(),
        ],
      },
    },
    {
      idx: mIdx('Ltest/ProbeSource;', 'getBaseUrl'),
      direct: false,
      access: 0x1,
      code: { regs: 2, ins: 1, outs: 0, insns: [...constString(0, sIdx('https://probe.test')), returnObj(0)] },
    },
    {
      idx: mIdx('Ltest/ProbeSource;', 'getId'),
      direct: false,
      access: 0x1,
      code: { regs: 3, ins: 1, outs: 0, insns: [...constWide16(0, 77), 0x0010] },
    },
    {
      idx: mIdx('Ltest/ProbeSource;', 'getLang'),
      direct: false,
      access: 0x1,
      code: { regs: 2, ins: 1, outs: 0, insns: [...constString(0, sIdx('en')), returnObj(0)] },
    },
    {
      idx: mIdx('Ltest/ProbeSource;', 'getName'),
      direct: false,
      access: 0x1,
      code: customGetName
        ? customGetName(helpers)
        : { regs: 2, ins: 1, outs: 0, insns: [...constString(0, sIdx('ProbeSource')), returnObj(0)] },
    },
    {
      idx: mIdx('Ltest/ProbeSource;', 'getSupportsLatest'),
      direct: false,
      access: 0x1,
      code: { regs: 2, ins: 1, outs: 0, insns: [const4(0, 0), 0x000f] },
    },
    ...customVirtualMethods.map(({ name, ret, params, buildCode }) => ({
      idx: mIdx('Ltest/ProbeSource;', name, ret, params),
      direct: false,
      access: 0x1,
      code: buildCode(helpers),
    })),
  ];

  const headerSize = 0x70;
  const stringIdsOff = headerSize;
  const typeIdsOff = stringIdsOff + strings.length * 4;
  const protoIdsOff = typeIdsOff + types.length * 4;
  const fieldIdsOff = protoIdsOff + protos.length * 12;
  const methodIdsOff = fieldIdsOff + fields.length * 8;
  const classDefsOff = methodIdsOff + allMethods.length * 8;
  const dataOff = classDefsOff + 32;

  const chunks = [];
  let cursor = dataOff;
  const pushBytes = (arr) => {
    const off = cursor;
    const b = Buffer.from(arr);
    chunks.push(b);
    cursor += b.length;
    return off;
  };
  const align4 = () => {
    const pad = (4 - (cursor % 4)) % 4;
    if (pad) pushBytes(new Uint8Array(pad));
  };

  let interfacesOff = 0;
  if (interfaces.length) {
    align4();
    const buf = Buffer.alloc(4 + interfaces.length * 2);
    buf.writeUInt32LE(interfaces.length, 0);
    interfaces.forEach((iface, idx) => buf.writeUInt16LE(tIdx(iface), 4 + idx * 2));
    interfacesOff = pushBytes(buf);
  }

  const protoParamOffs = protos.map(([, , params]) => {
    if (!params.length) return 0;
    align4();
    const buf = Buffer.alloc(4 + params.length * 2);
    buf.writeUInt32LE(params.length, 0);
    params.forEach((p, idx) => buf.writeUInt16LE(tIdx(p), 4 + idx * 2));
    return pushBytes(buf);
  });

  const stringDataOffs = strings.map((s) => {
    const utf8 = Buffer.from(s, 'utf8');
    return pushBytes([...uleb128(s.length), ...utf8, 0]);
  });

  const codeOffs = probeMethods.map(({ code }) => {
    align4();
    const buf = Buffer.alloc(16 + code.insns.length * 2);
    buf.writeUInt16LE(code.regs, 0);
    buf.writeUInt16LE(code.ins, 2);
    buf.writeUInt16LE(code.outs, 4);
    buf.writeUInt16LE(0, 6);
    buf.writeUInt32LE(0, 8);
    buf.writeUInt32LE(code.insns.length, 12);
    code.insns.forEach((w, idx) => buf.writeUInt16LE(w, 16 + idx * 2));
    return pushBytes(buf);
  });

  const direct = probeMethods
    .map((m, i) => ({ ...m, codeOff: codeOffs[i] }))
    .filter((m) => m.direct)
    .sort((a, b) => a.idx - b.idx);
  const virtual = probeMethods
    .map((m, i) => ({ ...m, codeOff: codeOffs[i] }))
    .filter((m) => !m.direct)
    .sort((a, b) => a.idx - b.idx);

  const encodeMethodList = (list) => {
    const out = [];
    let prev = 0;
    for (const m of list) {
      out.push(...uleb128(m.idx - prev), ...uleb128(m.access), ...uleb128(m.codeOff));
      prev = m.idx;
    }
    return out;
  };
  const classData = [
    ...uleb128(0),
    ...uleb128(0),
    ...uleb128(direct.length),
    ...uleb128(virtual.length),
    ...encodeMethodList(direct),
    ...encodeMethodList(virtual),
  ];
  const classDataOff = pushBytes(classData);
  align4();

  const mapOff = cursor;
  const mapBuf = Buffer.alloc(16);
  mapBuf.writeUInt32LE(1, 0);
  mapBuf.writeUInt16LE(0x1000, 4);
  mapBuf.writeUInt32LE(1, 8);
  mapBuf.writeUInt32LE(mapOff, 12);
  pushBytes(mapBuf);

  const fileSize = cursor;
  const dex = Buffer.alloc(fileSize);

  Buffer.from('dex\n035\0', 'ascii').copy(dex, 0);
  dex.writeUInt32LE(fileSize, 32);
  dex.writeUInt32LE(headerSize, 36);
  dex.writeUInt32LE(0x12345678, 40);
  dex.writeUInt32LE(mapOff, 52);
  dex.writeUInt32LE(strings.length, 56);
  dex.writeUInt32LE(stringIdsOff, 60);
  dex.writeUInt32LE(types.length, 64);
  dex.writeUInt32LE(typeIdsOff, 68);
  dex.writeUInt32LE(protos.length, 72);
  dex.writeUInt32LE(protoIdsOff, 76);
  dex.writeUInt32LE(fields.length, 80);
  dex.writeUInt32LE(fields.length ? fieldIdsOff : 0, 84);
  dex.writeUInt32LE(allMethods.length, 88);
  dex.writeUInt32LE(methodIdsOff, 92);
  dex.writeUInt32LE(1, 96);
  dex.writeUInt32LE(classDefsOff, 100);
  dex.writeUInt32LE(fileSize - dataOff, 104);
  dex.writeUInt32LE(dataOff, 108);

  stringDataOffs.forEach((off, i) => dex.writeUInt32LE(off, stringIdsOff + i * 4));
  types.forEach((t, i) => dex.writeUInt32LE(sIdx(t), typeIdsOff + i * 4));
  protos.forEach(([shorty, ret], i) => {
    const o = protoIdsOff + i * 12;
    dex.writeUInt32LE(sIdx(shorty), o);
    dex.writeUInt32LE(tIdx(ret), o + 4);
    dex.writeUInt32LE(protoParamOffs[i], o + 8);
  });
  fields.forEach(([cls, ty, name], i) => {
    const o = fieldIdsOff + i * 8;
    dex.writeUInt16LE(tIdx(cls), o);
    dex.writeUInt16LE(tIdx(ty), o + 2);
    dex.writeUInt32LE(sIdx(name), o + 4);
  });
  allMethods.forEach(([cls, ret, params, name], i) => {
    const o = methodIdsOff + i * 8;
    dex.writeUInt16LE(tIdx(cls), o);
    dex.writeUInt16LE(pIdx(ret, params), o + 2);
    dex.writeUInt32LE(sIdx(name), o + 4);
  });

  dex.writeUInt32LE(tIdx('Ltest/ProbeSource;'), classDefsOff);
  dex.writeUInt32LE(0x1, classDefsOff + 4);
  dex.writeUInt32LE(tIdx('Leu/kanade/tachiyomi/source/online/HttpSource;'), classDefsOff + 8);
  dex.writeUInt32LE(interfacesOff, classDefsOff + 12);
  dex.writeUInt32LE(0xffffffff, classDefsOff + 16);
  dex.writeUInt32LE(0, classDefsOff + 20);
  dex.writeUInt32LE(classDataOff, classDefsOff + 24);
  dex.writeUInt32LE(0, classDefsOff + 28);

  Buffer.concat(chunks).copy(dex, dataOff);
  crypto.createHash('sha1').update(dex.subarray(32)).digest().copy(dex, 12);
  dex.writeUInt32LE(adler32(dex.subarray(12)), 8);
  return dex;
}

// ---------------------------------------------------------------------------
// P0.1a: JavaScriptEngine & Duktape
// ---------------------------------------------------------------------------
test('P0.1a: JavaScriptEngine and Duktape evaluate JS via host.eval_js', async () => {
  const dex = buildTestDex({
    extraStrings: [
      'Leu/kanade/tachiyomi/network/JavaScriptEngine;',
      'Landroid/content/Context;',
      'Lkotlin/coroutines/Continuation;',
      'Ljava/lang/Object;',
      'Lcom/squareup/duktape/Duktape;',
      'Ljava/lang/StringBuilder;',
      'VL',
      'LLL',
      'LL',
      'evaluate',
      'create',
      'close',
      'append',
      'toString',
      "'js:' + (6 * 7)",
      "'|duk:' + (10 + 5)",
    ],
    extraTypes: [
      'Leu/kanade/tachiyomi/network/JavaScriptEngine;',
      'Landroid/content/Context;',
      'Lkotlin/coroutines/Continuation;',
      'Ljava/lang/Object;',
      'Lcom/squareup/duktape/Duktape;',
      'Ljava/lang/StringBuilder;',
    ],
    extraProtos: [
      ['VL', 'V', ['Landroid/content/Context;']],
      ['LLL', 'Ljava/lang/Object;', ['Ljava/lang/String;', 'Lkotlin/coroutines/Continuation;']],
      ['L', 'Lcom/squareup/duktape/Duktape;', []],
      ['LL', 'Ljava/lang/Object;', ['Ljava/lang/String;']],
      ['LL', 'Ljava/lang/StringBuilder;', ['Ljava/lang/Object;']],
    ],
    extraMethods: [
      ['Leu/kanade/tachiyomi/network/JavaScriptEngine;', 'V', ['Landroid/content/Context;'], '<init>'],
      ['Leu/kanade/tachiyomi/network/JavaScriptEngine;', 'Ljava/lang/Object;', ['Ljava/lang/String;', 'Lkotlin/coroutines/Continuation;'], 'evaluate'],
      ['Lcom/squareup/duktape/Duktape;', 'Lcom/squareup/duktape/Duktape;', [], 'create'],
      ['Lcom/squareup/duktape/Duktape;', 'Ljava/lang/Object;', ['Ljava/lang/String;'], 'evaluate'],
      ['Lcom/squareup/duktape/Duktape;', 'V', [], 'close'],
      ['Ljava/lang/StringBuilder;', 'V', [], '<init>'],
      ['Ljava/lang/StringBuilder;', 'Ljava/lang/StringBuilder;', ['Ljava/lang/Object;'], 'append'],
      ['Ljava/lang/StringBuilder;', 'Ljava/lang/String;', [], 'toString'],
    ],
    customGetName: ({ sIdx, tIdx, mIdx }) => ({
      regs: 6,
      ins: 1,
      outs: 3,
      insns: [
        // v0 = new JavaScriptEngine(null)
        ...newInstance(0, tIdx('Leu/kanade/tachiyomi/network/JavaScriptEngine;')),
        const4(1, 0),
        ...invokeDirect(mIdx('Leu/kanade/tachiyomi/network/JavaScriptEngine;', '<init>'), [0, 1]),
        // v2 = v0.evaluate("'js:' + (6 * 7)", null)
        ...constString(2, sIdx("'js:' + (6 * 7)")),
        ...invokeVirtual(mIdx('Leu/kanade/tachiyomi/network/JavaScriptEngine;', 'evaluate'), [0, 2, 1]),
        moveResultObj(2),
        // v3 = Duktape.create(); v4 = v3.evaluate("'\|duk:' + (10 + 5)"); v3.close()
        ...invokeStatic(mIdx('Lcom/squareup/duktape/Duktape;', 'create'), []),
        moveResultObj(3),
        ...constString(4, sIdx("'|duk:' + (10 + 5)")),
        ...invokeVirtual(mIdx('Lcom/squareup/duktape/Duktape;', 'evaluate'), [3, 4]),
        moveResultObj(4),
        ...invokeVirtual(mIdx('Lcom/squareup/duktape/Duktape;', 'close'), [3]),
        // v0 = new StringBuilder().append(v2).append(v4).toString()
        ...newInstance(0, tIdx('Ljava/lang/StringBuilder;')),
        ...invokeDirect(mIdx('Ljava/lang/StringBuilder;', '<init>'), [0]),
        ...invokeVirtual(mIdx('Ljava/lang/StringBuilder;', 'append'), [0, 2]),
        ...invokeVirtual(mIdx('Ljava/lang/StringBuilder;', 'append'), [0, 4]),
        ...invokeVirtual(mIdx('Ljava/lang/StringBuilder;', 'toString'), [0]),
        moveResultObj(0),
        returnObj(0),
      ],
    }),
  });

  const vm = await createDexvm({ wasmBytes, http: () => '{}', evalJs: evalJsNode });
  const { handle } = vm.call('open', { apkBase64: dex.toString('base64') });
  const srcs = vm.call('sources', { handle });
  assert.equal(srcs[0].name, 'js:42|duk:15');
});

// ---------------------------------------------------------------------------
// P0.1b: NetworkHelper.getCloudflareClient() + RequestsKt.PUT & DELETE
// ---------------------------------------------------------------------------
test('P0.1b: NetworkHelper.getCloudflareClient() and RequestsKt.PUT / DELETE work end-to-end', async () => {
  const seen = [];
  const dex = buildTestDex({
    extraStrings: [
      'Leu/kanade/tachiyomi/network/NetworkHelper;',
      'Leu/kanade/tachiyomi/network/RequestsKt;',
      'Lokhttp3/OkHttpClient;',
      'Lokhttp3/Request;',
      'Lokhttp3/Headers;',
      'Lokhttp3/RequestBody;',
      'Lokhttp3/CacheControl;',
      'Lokhttp3/Call;',
      'Lokhttp3/Response;',
      'getNetwork',
      'getCloudflareClient',
      'PUT',
      'DELETE',
      'newCall',
      'execute',
      'LLLLL',
      'LL',
      'https://probe.test/put',
      'https://probe.test/del',
    ],
    extraTypes: [
      'Leu/kanade/tachiyomi/network/NetworkHelper;',
      'Leu/kanade/tachiyomi/network/RequestsKt;',
      'Lokhttp3/OkHttpClient;',
      'Lokhttp3/Request;',
      'Lokhttp3/Headers;',
      'Lokhttp3/RequestBody;',
      'Lokhttp3/CacheControl;',
      'Lokhttp3/Call;',
      'Lokhttp3/Response;',
    ],
    extraProtos: [
      ['L', 'Leu/kanade/tachiyomi/network/NetworkHelper;', []],
      ['L', 'Lokhttp3/OkHttpClient;', []],
      ['LLLLL', 'Lokhttp3/Request;', ['Ljava/lang/String;', 'Lokhttp3/Headers;', 'Lokhttp3/RequestBody;', 'Lokhttp3/CacheControl;']],
      ['LL', 'Lokhttp3/Call;', ['Lokhttp3/Request;']],
      ['L', 'Lokhttp3/Response;', []],
    ],
    extraMethods: [
      ['Leu/kanade/tachiyomi/source/online/HttpSource;', 'Leu/kanade/tachiyomi/network/NetworkHelper;', [], 'getNetwork'],
      ['Leu/kanade/tachiyomi/network/NetworkHelper;', 'Lokhttp3/OkHttpClient;', [], 'getCloudflareClient'],
      ['Leu/kanade/tachiyomi/network/RequestsKt;', 'Lokhttp3/Request;', ['Ljava/lang/String;', 'Lokhttp3/Headers;', 'Lokhttp3/RequestBody;', 'Lokhttp3/CacheControl;'], 'PUT'],
      ['Leu/kanade/tachiyomi/network/RequestsKt;', 'Lokhttp3/Request;', ['Ljava/lang/String;', 'Lokhttp3/Headers;', 'Lokhttp3/RequestBody;', 'Lokhttp3/CacheControl;'], 'DELETE'],
      ['Lokhttp3/OkHttpClient;', 'Lokhttp3/Call;', ['Lokhttp3/Request;'], 'newCall'],
      ['Lokhttp3/Call;', 'Lokhttp3/Response;', [], 'execute'],
    ],
    customGetName: ({ sIdx, mIdx }) => ({
      regs: 6,
      ins: 1,
      outs: 4,
      insns: [
        // v5 = this; v0 = this.getNetwork().getCloudflareClient()
        ...invokeVirtual(mIdx('Leu/kanade/tachiyomi/source/online/HttpSource;', 'getNetwork'), [5]),
        moveResultObj(0),
        ...invokeVirtual(mIdx('Leu/kanade/tachiyomi/network/NetworkHelper;', 'getCloudflareClient'), [0]),
        moveResultObj(0),
        const4(2, 0),
        // PUT
        ...constString(1, sIdx('https://probe.test/put')),
        ...invokeStatic(mIdx('Leu/kanade/tachiyomi/network/RequestsKt;', 'PUT'), [1, 2, 2, 2]),
        moveResultObj(3),
        ...invokeVirtual(mIdx('Lokhttp3/OkHttpClient;', 'newCall'), [0, 3]),
        moveResultObj(4),
        ...invokeVirtual(mIdx('Lokhttp3/Call;', 'execute'), [4]),
        // DELETE
        ...constString(1, sIdx('https://probe.test/del')),
        ...invokeStatic(mIdx('Leu/kanade/tachiyomi/network/RequestsKt;', 'DELETE'), [1, 2, 2, 2]),
        moveResultObj(3),
        ...invokeVirtual(mIdx('Lokhttp3/OkHttpClient;', 'newCall'), [0, 3]),
        moveResultObj(4),
        ...invokeVirtual(mIdx('Lokhttp3/Call;', 'execute'), [4]),
        ...constString(0, sIdx('ProbeSource')),
        returnObj(0),
      ],
    }),
  });

  const vm = await createDexvm({
    wasmBytes,
    http: (reqJson) => {
      const req = JSON.parse(reqJson);
      seen.push({ method: req.method, url: req.url });
      return JSON.stringify({ status: 200, headers: {}, bodyBase64: '', finalUrl: req.url });
    },
  });
  const { handle } = vm.call('open', { apkBase64: dex.toString('base64') });
  vm.call('sources', { handle });
  assert.deepEqual(seen, [
    { method: 'PUT', url: 'https://probe.test/put' },
    { method: 'DELETE', url: 'https://probe.test/del' },
  ]);
});

// ---------------------------------------------------------------------------
// P0.1c: RateLimitInterceptorKt.rateLimit & SpecificHostRateLimitInterceptorKt.rateLimitHost
// ---------------------------------------------------------------------------
test('P0.1c: rateLimit (mangled Duration) and rateLimitHost throttle matching requests via sleep', async () => {
  const slept = [];
  const dex = buildTestDex({
    extraStrings: [
      'Leu/kanade/tachiyomi/network/NetworkHelper;',
      'Leu/kanade/tachiyomi/network/RequestsKt;',
      'Leu/kanade/tachiyomi/network/interceptor/RateLimitInterceptorKt;',
      'Leu/kanade/tachiyomi/network/interceptor/SpecificHostRateLimitInterceptorKt;',
      'Lokhttp3/OkHttpClient;',
      'Lokhttp3/OkHttpClient$Builder;',
      'Lokhttp3/Request;',
      'Lokhttp3/Headers;',
      'Lokhttp3/CacheControl;',
      'Lokhttp3/Call;',
      'Lokhttp3/Response;',
      'I',
      'getNetwork',
      'getClient',
      'newBuilder',
      'build',
      'rateLimit-exY8QGI',
      'rateLimitHost-abc1234',
      'GET',
      'newCall',
      'execute',
      'LLIJ',
      'LLLIJ',
      'LLLL',
      'LL',
      'https://limited.test/1',
      'https://other.test/1',
    ],
    extraTypes: [
      'I',
      'Leu/kanade/tachiyomi/network/NetworkHelper;',
      'Leu/kanade/tachiyomi/network/RequestsKt;',
      'Leu/kanade/tachiyomi/network/interceptor/RateLimitInterceptorKt;',
      'Leu/kanade/tachiyomi/network/interceptor/SpecificHostRateLimitInterceptorKt;',
      'Lokhttp3/OkHttpClient;',
      'Lokhttp3/OkHttpClient$Builder;',
      'Lokhttp3/Request;',
      'Lokhttp3/Headers;',
      'Lokhttp3/CacheControl;',
      'Lokhttp3/Call;',
      'Lokhttp3/Response;',
    ],
    extraProtos: [
      ['L', 'Leu/kanade/tachiyomi/network/NetworkHelper;', []],
      ['L', 'Lokhttp3/OkHttpClient;', []],
      ['L', 'Lokhttp3/OkHttpClient$Builder;', []],
      ['LLIJ', 'Lokhttp3/OkHttpClient$Builder;', ['Lokhttp3/OkHttpClient$Builder;', 'I', 'J']],
      ['LLLIJ', 'Lokhttp3/OkHttpClient$Builder;', ['Lokhttp3/OkHttpClient$Builder;', 'Ljava/lang/String;', 'I', 'J']],
      ['LLLL', 'Lokhttp3/Request;', ['Ljava/lang/String;', 'Lokhttp3/Headers;', 'Lokhttp3/CacheControl;']],
      ['LL', 'Lokhttp3/Call;', ['Lokhttp3/Request;']],
      ['L', 'Lokhttp3/Response;', []],
    ],
    extraMethods: [
      ['Leu/kanade/tachiyomi/source/online/HttpSource;', 'Leu/kanade/tachiyomi/network/NetworkHelper;', [], 'getNetwork'],
      ['Leu/kanade/tachiyomi/network/NetworkHelper;', 'Lokhttp3/OkHttpClient;', [], 'getClient'],
      ['Lokhttp3/OkHttpClient;', 'Lokhttp3/OkHttpClient$Builder;', [], 'newBuilder'],
      ['Lokhttp3/OkHttpClient$Builder;', 'Lokhttp3/OkHttpClient;', [], 'build'],
      ['Leu/kanade/tachiyomi/network/interceptor/RateLimitInterceptorKt;', 'Lokhttp3/OkHttpClient$Builder;', ['Lokhttp3/OkHttpClient$Builder;', 'I', 'J'], 'rateLimit-exY8QGI'],
      ['Leu/kanade/tachiyomi/network/interceptor/SpecificHostRateLimitInterceptorKt;', 'Lokhttp3/OkHttpClient$Builder;', ['Lokhttp3/OkHttpClient$Builder;', 'Ljava/lang/String;', 'I', 'J'], 'rateLimitHost-abc1234'],
      ['Leu/kanade/tachiyomi/network/RequestsKt;', 'Lokhttp3/Request;', ['Ljava/lang/String;', 'Lokhttp3/Headers;', 'Lokhttp3/CacheControl;'], 'GET'],
      ['Lokhttp3/OkHttpClient;', 'Lokhttp3/Call;', ['Lokhttp3/Request;'], 'newCall'],
      ['Lokhttp3/Call;', 'Lokhttp3/Response;', [], 'execute'],
    ],
    customGetName: ({ sIdx, mIdx }) => ({
      regs: 8,
      ins: 1,
      outs: 5,
      insns: [
        // v7 = this; v0 = getNetwork().getClient().newBuilder()
        ...invokeVirtual(mIdx('Leu/kanade/tachiyomi/source/online/HttpSource;', 'getNetwork'), [7]),
        moveResultObj(0),
        ...invokeVirtual(mIdx('Leu/kanade/tachiyomi/network/NetworkHelper;', 'getClient'), [0]),
        moveResultObj(0),
        ...invokeVirtual(mIdx('Lokhttp3/OkHttpClient;', 'newBuilder'), [0]),
        moveResultObj(0),
        // rateLimitHost-abc1234(v0, "https://limited.test/1", permits=1, period=200ms)
        ...constString(1, sIdx('https://limited.test/1')),
        const4(2, 1),
        ...constWide16(3, 200),
        ...invokeRangeStatic(mIdx('Leu/kanade/tachiyomi/network/interceptor/SpecificHostRateLimitInterceptorKt;', 'rateLimitHost-abc1234'), 0, 5),
        moveResultObj(0),
        // rateLimit-exY8QGI(v0, permits=5, period=200ms)
        const4(1, 5),
        ...constWide16(2, 200),
        ...invokeStatic(mIdx('Leu/kanade/tachiyomi/network/interceptor/RateLimitInterceptorKt;', 'rateLimit-exY8QGI'), [0, 1, 2, 3]),
        moveResultObj(0),
        ...invokeVirtual(mIdx('Lokhttp3/OkHttpClient$Builder;', 'build'), [0]),
        moveResultObj(0),
        const4(2, 0),
        // 2 requests to other.test (should NOT trigger host-specific limit)
        ...constString(1, sIdx('https://other.test/1')),
        ...invokeStatic(mIdx('Leu/kanade/tachiyomi/network/RequestsKt;', 'GET'), [1, 2, 2]),
        moveResultObj(3),
        ...invokeVirtual(mIdx('Lokhttp3/OkHttpClient;', 'newCall'), [0, 3]),
        moveResultObj(4),
        ...invokeVirtual(mIdx('Lokhttp3/Call;', 'execute'), [4]),
        ...invokeVirtual(mIdx('Lokhttp3/OkHttpClient;', 'newCall'), [0, 3]),
        moveResultObj(4),
        ...invokeVirtual(mIdx('Lokhttp3/Call;', 'execute'), [4]),
        // 2 requests to limited.test (2nd MUST trigger sleep >= 50ms)
        ...constString(1, sIdx('https://limited.test/1')),
        ...invokeStatic(mIdx('Leu/kanade/tachiyomi/network/RequestsKt;', 'GET'), [1, 2, 2]),
        moveResultObj(3),
        ...invokeVirtual(mIdx('Lokhttp3/OkHttpClient;', 'newCall'), [0, 3]),
        moveResultObj(4),
        ...invokeVirtual(mIdx('Lokhttp3/Call;', 'execute'), [4]),
        ...invokeVirtual(mIdx('Lokhttp3/OkHttpClient;', 'newCall'), [0, 3]),
        moveResultObj(4),
        ...invokeVirtual(mIdx('Lokhttp3/Call;', 'execute'), [4]),
        ...constString(0, sIdx('ProbeSource')),
        returnObj(0),
      ],
    }),
  });

  const sab = new Int32Array(new SharedArrayBuffer(4));
  const vm = await createDexvm({
    wasmBytes,
    http: (reqJson) => {
      const req = JSON.parse(reqJson);
      return JSON.stringify({ status: 200, headers: {}, bodyBase64: '', finalUrl: req.url });
    },
    sleep: (ms) => {
      slept.push(ms);
      Atomics.wait(sab, 0, 0, ms);
    },
  });
  const { handle } = vm.call('open', { apkBase64: dex.toString('base64') });
  vm.call('sources', { handle });
  assert.ok(slept.length >= 1, `expected rateLimitHost to sleep, got slept=${JSON.stringify(slept)}`);
  assert.ok(slept.some((ms) => ms >= 100 && ms <= 250), `expected ~200ms sleep, got ${JSON.stringify(slept)}`);
});

// ---------------------------------------------------------------------------
// P0.1d: PkceUtil.INSTANCE.generateCodeVerifier()
// ---------------------------------------------------------------------------
test('P0.1d: PkceUtil.INSTANCE.generateCodeVerifier() returns 67-char URL-safe base64', async () => {
  const dex = buildTestDex({
    extraStrings: [
      'Leu/kanade/tachiyomi/util/PkceUtil;',
      'INSTANCE',
      'generateCodeVerifier',
    ],
    extraTypes: ['Leu/kanade/tachiyomi/util/PkceUtil;'],
    extraFields: [['Leu/kanade/tachiyomi/util/PkceUtil;', 'Leu/kanade/tachiyomi/util/PkceUtil;', 'INSTANCE']],
    extraMethods: [['Leu/kanade/tachiyomi/util/PkceUtil;', 'Ljava/lang/String;', [], 'generateCodeVerifier']],
    customGetName: ({ fIdx, mIdx }) => ({
      regs: 2,
      ins: 1,
      outs: 1,
      insns: [
        ...sgetObject(0, fIdx('Leu/kanade/tachiyomi/util/PkceUtil;', 'INSTANCE')),
        ...invokeVirtual(mIdx('Leu/kanade/tachiyomi/util/PkceUtil;', 'generateCodeVerifier'), [0]),
        moveResultObj(0),
        returnObj(0),
      ],
    }),
  });

  const vm = await createDexvm({ wasmBytes, http: () => '{}' });
  const { handle } = vm.call('open', { apkBase64: dex.toString('base64') });
  const srcs = vm.call('sources', { handle });
  assert.match(srcs[0].name, /^[A-Za-z0-9_-]{67}$/);
});

// ---------------------------------------------------------------------------
// P0.2: SManga.updateStrategy, SChapter.chapterNumber, homeUrl / mangaUrl / chapterUrl
// ---------------------------------------------------------------------------
test('P0.2: updateStrategy, chapterNumber, and homeUrl/mangaUrl/chapterUrl ops', async () => {
  const dex = buildTestDex({
    extraStrings: [
      'Leu/kanade/tachiyomi/source/model/SManga;',
      'Leu/kanade/tachiyomi/source/model/SManga$Companion;',
      'Leu/kanade/tachiyomi/source/model/UpdateStrategy;',
      'Leu/kanade/tachiyomi/source/model/SChapter;',
      'Leu/kanade/tachiyomi/source/model/SChapter$Companion;',
      'Lokhttp3/Response;',
      'Ljava/util/List;',
      'Ljava/util/ArrayList;',
      'Ljava/lang/Object;',
      'F',
      'Companion',
      'ONLY_FETCH_ONCE',
      'create',
      'setTitle',
      'setUrl',
      'setUpdate_strategy',
      'setName',
      'setChapter_number',
      'add',
      'getHomeUrl',
      'getMangaUrl',
      'getChapterUrl',
      'mangaDetailsParse',
      'chapterListParse',
      'LL',
      'VL',
      'VF',
      'ZL',
      'https://probe.test/home',
      'https://probe.test/custom-manga',
      'https://probe.test/custom-chapter',
      'My Manga',
      '/m/1',
      'Ch 12.5',
      '/c/12.5',
    ],
    extraTypes: [
      'F',
      'Leu/kanade/tachiyomi/source/model/SManga;',
      'Leu/kanade/tachiyomi/source/model/SManga$Companion;',
      'Leu/kanade/tachiyomi/source/model/UpdateStrategy;',
      'Leu/kanade/tachiyomi/source/model/SChapter;',
      'Leu/kanade/tachiyomi/source/model/SChapter$Companion;',
      'Lokhttp3/Response;',
      'Ljava/util/List;',
      'Ljava/util/ArrayList;',
      'Ljava/lang/Object;',
    ],
    extraProtos: [
      ['L', 'Leu/kanade/tachiyomi/source/model/SManga;', []],
      ['L', 'Leu/kanade/tachiyomi/source/model/SChapter;', []],
      ['VL', 'V', ['Ljava/lang/String;']],
      ['VL', 'V', ['Leu/kanade/tachiyomi/source/model/UpdateStrategy;']],
      ['VF', 'V', ['F']],
      ['ZL', 'Z', ['Ljava/lang/Object;']],
      ['LL', 'Ljava/lang/String;', ['Leu/kanade/tachiyomi/source/model/SManga;']],
      ['LL', 'Ljava/lang/String;', ['Leu/kanade/tachiyomi/source/model/SChapter;']],
      ['LL', 'Leu/kanade/tachiyomi/source/model/SManga;', ['Lokhttp3/Response;']],
      ['LL', 'Ljava/util/List;', ['Lokhttp3/Response;']],
    ],
    extraFields: [
      ['Leu/kanade/tachiyomi/source/model/SManga;', 'Leu/kanade/tachiyomi/source/model/SManga$Companion;', 'Companion'],
      ['Leu/kanade/tachiyomi/source/model/UpdateStrategy;', 'Leu/kanade/tachiyomi/source/model/UpdateStrategy;', 'ONLY_FETCH_ONCE'],
      ['Leu/kanade/tachiyomi/source/model/SChapter;', 'Leu/kanade/tachiyomi/source/model/SChapter$Companion;', 'Companion'],
    ],
    extraMethods: [
      ['Leu/kanade/tachiyomi/source/model/SManga$Companion;', 'Leu/kanade/tachiyomi/source/model/SManga;', [], 'create'],
      ['Leu/kanade/tachiyomi/source/model/SManga;', 'V', ['Ljava/lang/String;'], 'setTitle'],
      ['Leu/kanade/tachiyomi/source/model/SManga;', 'V', ['Ljava/lang/String;'], 'setUrl'],
      ['Leu/kanade/tachiyomi/source/model/SManga;', 'V', ['Leu/kanade/tachiyomi/source/model/UpdateStrategy;'], 'setUpdate_strategy'],
      ['Leu/kanade/tachiyomi/source/model/SChapter$Companion;', 'Leu/kanade/tachiyomi/source/model/SChapter;', [], 'create'],
      ['Leu/kanade/tachiyomi/source/model/SChapter;', 'V', ['Ljava/lang/String;'], 'setName'],
      ['Leu/kanade/tachiyomi/source/model/SChapter;', 'V', ['Ljava/lang/String;'], 'setUrl'],
      ['Leu/kanade/tachiyomi/source/model/SChapter;', 'V', ['F'], 'setChapter_number'],
      ['Ljava/util/ArrayList;', 'V', [], '<init>'],
      ['Ljava/util/ArrayList;', 'Z', ['Ljava/lang/Object;'], 'add'],
      ['Ltest/ProbeSource;', 'Ljava/lang/String;', [], 'getHomeUrl'],
      ['Ltest/ProbeSource;', 'Ljava/lang/String;', ['Leu/kanade/tachiyomi/source/model/SManga;'], 'getMangaUrl'],
      ['Ltest/ProbeSource;', 'Ljava/lang/String;', ['Leu/kanade/tachiyomi/source/model/SChapter;'], 'getChapterUrl'],
      ['Ltest/ProbeSource;', 'Leu/kanade/tachiyomi/source/model/SManga;', ['Lokhttp3/Response;'], 'mangaDetailsParse'],
      ['Ltest/ProbeSource;', 'Ljava/util/List;', ['Lokhttp3/Response;'], 'chapterListParse'],
    ],
    customVirtualMethods: [
      {
        name: 'getHomeUrl',
        ret: 'Ljava/lang/String;',
        params: [],
        buildCode: ({ sIdx }) => ({
          regs: 2,
          ins: 1,
          outs: 0,
          insns: [...constString(0, sIdx('https://probe.test/home')), returnObj(0)],
        }),
      },
      {
        name: 'getMangaUrl',
        ret: 'Ljava/lang/String;',
        params: ['Leu/kanade/tachiyomi/source/model/SManga;'],
        buildCode: ({ sIdx }) => ({
          regs: 3,
          ins: 2,
          outs: 0,
          insns: [...constString(0, sIdx('https://probe.test/custom-manga')), returnObj(0)],
        }),
      },
      {
        name: 'getChapterUrl',
        ret: 'Ljava/lang/String;',
        params: ['Leu/kanade/tachiyomi/source/model/SChapter;'],
        buildCode: ({ sIdx }) => ({
          regs: 3,
          ins: 2,
          outs: 0,
          insns: [...constString(0, sIdx('https://probe.test/custom-chapter')), returnObj(0)],
        }),
      },
      {
        name: 'mangaDetailsParse',
        ret: 'Leu/kanade/tachiyomi/source/model/SManga;',
        params: ['Lokhttp3/Response;'],
        buildCode: ({ sIdx, fIdx, mIdx }) => ({
          regs: 4,
          ins: 2,
          outs: 2,
          insns: [
            ...sgetObject(0, fIdx('Leu/kanade/tachiyomi/source/model/SManga;', 'Companion')),
            ...invokeVirtual(mIdx('Leu/kanade/tachiyomi/source/model/SManga$Companion;', 'create'), [0]),
            moveResultObj(0),
            ...constString(1, sIdx('My Manga')),
            ...invokeVirtual(mIdx('Leu/kanade/tachiyomi/source/model/SManga;', 'setTitle'), [0, 1]),
            ...constString(1, sIdx('/m/1')),
            ...invokeVirtual(mIdx('Leu/kanade/tachiyomi/source/model/SManga;', 'setUrl'), [0, 1]),
            ...sgetObject(1, fIdx('Leu/kanade/tachiyomi/source/model/UpdateStrategy;', 'ONLY_FETCH_ONCE')),
            ...invokeVirtual(mIdx('Leu/kanade/tachiyomi/source/model/SManga;', 'setUpdate_strategy'), [0, 1]),
            returnObj(0),
          ],
        }),
      },
      {
        name: 'chapterListParse',
        ret: 'Ljava/util/List;',
        params: ['Lokhttp3/Response;'],
        buildCode: ({ sIdx, tIdx, fIdx, mIdx }) => ({
          regs: 5,
          ins: 2,
          outs: 2,
          insns: [
            ...sgetObject(0, fIdx('Leu/kanade/tachiyomi/source/model/SChapter;', 'Companion')),
            ...invokeVirtual(mIdx('Leu/kanade/tachiyomi/source/model/SChapter$Companion;', 'create'), [0]),
            moveResultObj(0),
            ...constString(1, sIdx('Ch 12.5')),
            ...invokeVirtual(mIdx('Leu/kanade/tachiyomi/source/model/SChapter;', 'setName'), [0, 1]),
            ...constString(1, sIdx('/c/12.5')),
            ...invokeVirtual(mIdx('Leu/kanade/tachiyomi/source/model/SChapter;', 'setUrl'), [0, 1]),
            ...const32(1, floatBits(12.5)),
            ...invokeVirtual(mIdx('Leu/kanade/tachiyomi/source/model/SChapter;', 'setChapter_number'), [0, 1]),
            ...newInstance(2, tIdx('Ljava/util/ArrayList;')),
            ...invokeDirect(mIdx('Ljava/util/ArrayList;', '<init>'), [2]),
            ...invokeVirtual(mIdx('Ljava/util/ArrayList;', 'add'), [2, 0]),
            returnObj(2),
          ],
        }),
      },
    ],
  });

  const vm = await createDexvm({
    wasmBytes,
    http: (reqJson) => {
      const req = JSON.parse(reqJson);
      return JSON.stringify({ status: 200, headers: {}, bodyBase64: '', finalUrl: req.url });
    },
  });
  const { handle } = vm.call('open', { apkBase64: dex.toString('base64') });
  const srcs = vm.call('sources', { handle });
  assert.equal(srcs[0].homeUrl, 'https://probe.test/home');
  assert.equal(srcs[0].resolvable, false);

  const details = vm.call('details', { handle, sourceId: srcs[0].id, manga: { url: '/m/1' } });
  assert.equal(details.updateStrategy, 'ONLY_FETCH_ONCE');

  const chapters = vm.call('chapters', { handle, sourceId: srcs[0].id, manga: { url: '/m/1' } });
  assert.equal(chapters.length, 1);
  assert.equal(chapters[0].chapterNumber, 12.5);

  assert.equal(vm.call('homeUrl', { handle, sourceId: srcs[0].id }).url, 'https://probe.test/home');
  assert.equal(
    vm.call('mangaUrl', { handle, sourceId: srcs[0].id, manga: { url: '/m/1' } }).url,
    'https://probe.test/custom-manga'
  );
  assert.equal(
    vm.call('chapterUrl', { handle, sourceId: srcs[0].id, chapter: { url: '/c/12.5' } }).url,
    'https://probe.test/custom-chapter'
  );
});

// ---------------------------------------------------------------------------
// P0.3: Manifest <meta-data> & icon op on real fixture APKs
// ---------------------------------------------------------------------------
test('P0.3: real fixture APKs expose manifest metaData, nsfw/contentWarning, and icon bytes', async () => {
  const fixtures = [
    { file: 'tachiyomi-en.mangapill-v1.4.9.apk', expectNsfw: true },
    { file: 'tachiyomi-all.mangaplus-v1.6.69.apk', expectNsfw: false },
    { file: 'tachiyomi-zh.manhuagui-v1.6.2.apk', expectNsfw: true },
    { file: 'tachiyomi-zh.hcomic-v1.6.3.apk', expectNsfw: true },
  ];

  for (const { file, expectNsfw } of fixtures) {
    const apkBase64 = fs.readFileSync(path.join(FIXTURES, file)).toString('base64');
    const vm = await createDexvm({ wasmBytes, http: () => '{}' });
    const { handle, manifest } = vm.call('open', { apkBase64 });

    assert.ok(manifest && typeof manifest.metaData === 'object', `${file}: missing metaData`);
    assert.ok(
      Object.keys(manifest.metaData).length > 0,
      `${file}: expected non-empty metaData, got ${JSON.stringify(manifest.metaData)}`
    );
    assert.equal(
      manifest.nsfw,
      expectNsfw,
      `${file}: expected nsfw=${expectNsfw}, got ${manifest.nsfw} (metaData=${JSON.stringify(manifest.metaData)})`
    );
    assert.ok(
      manifest.sourceClass || manifest.sourceFactory,
      `${file}: expected sourceClass or sourceFactory in manifest`
    );

    const srcs = vm.call('sources', { handle });
    assert.equal(srcs[0].nsfw, expectNsfw);
    assert.ok(srcs[0].homeUrl.startsWith('http'), `${file}: expected homeUrl, got ${srcs[0].homeUrl}`);

    const icon = vm.call('icon', { handle });
    assert.ok(icon && icon.bytes > 0, `${file}: expected non-empty icon`);
    assert.ok(icon.mime.startsWith('image/'), `${file}: unexpected icon mime ${icon.mime}`);
    assert.equal(Buffer.from(icon.base64, 'base64').length, icon.bytes);
  }
});

// ---------------------------------------------------------------------------
// P0.4: ResolvableSource (ext-lib 1.5+)
// ---------------------------------------------------------------------------
test('P0.4: ResolvableSource sets resolvable=true and resolves manga, chapter, and unknown URIs', async () => {
  const dex = buildTestDex({
    interfaces: ['Leu/kanade/tachiyomi/source/online/ResolvableSource;'],
    extraStrings: [
      'Leu/kanade/tachiyomi/source/online/UriType;',
      'Leu/kanade/tachiyomi/source/online/UriType$Manga;',
      'Leu/kanade/tachiyomi/source/online/UriType$Chapter;',
      'Leu/kanade/tachiyomi/source/online/UriType$Unknown;',
      'Leu/kanade/tachiyomi/source/model/SManga;',
      'Leu/kanade/tachiyomi/source/model/SManga$Companion;',
      'Leu/kanade/tachiyomi/source/model/SChapter;',
      'Leu/kanade/tachiyomi/source/model/SChapter$Companion;',
      'Lkotlin/coroutines/Continuation;',
      'Ljava/lang/Object;',
      'Ljava/lang/CharSequence;',
      'F',
      'INSTANCE',
      'Companion',
      'create',
      'setTitle',
      'setUrl',
      'setName',
      'setChapter_number',
      'contains',
      'getUriType',
      'getManga',
      'getChapter',
      'LL',
      'LLL',
      'VL',
      'VF',
      'ZL',
      '/manga/',
      '/chapter/',
      'Resolved Manga',
      '/m/resolved',
      'Resolved Ch 3.5',
      '/c/resolved',
    ],
    extraTypes: [
      'F',
      'Leu/kanade/tachiyomi/source/online/UriType;',
      'Leu/kanade/tachiyomi/source/online/UriType$Manga;',
      'Leu/kanade/tachiyomi/source/online/UriType$Chapter;',
      'Leu/kanade/tachiyomi/source/online/UriType$Unknown;',
      'Leu/kanade/tachiyomi/source/model/SManga;',
      'Leu/kanade/tachiyomi/source/model/SManga$Companion;',
      'Leu/kanade/tachiyomi/source/model/SChapter;',
      'Leu/kanade/tachiyomi/source/model/SChapter$Companion;',
      'Lkotlin/coroutines/Continuation;',
      'Ljava/lang/Object;',
      'Ljava/lang/CharSequence;',
    ],
    extraProtos: [
      ['LL', 'Leu/kanade/tachiyomi/source/online/UriType;', ['Ljava/lang/String;']],
      ['LLL', 'Ljava/lang/Object;', ['Ljava/lang/String;', 'Lkotlin/coroutines/Continuation;']],
      ['L', 'Leu/kanade/tachiyomi/source/model/SManga;', []],
      ['L', 'Leu/kanade/tachiyomi/source/model/SChapter;', []],
      ['VL', 'V', ['Ljava/lang/String;']],
      ['VF', 'V', ['F']],
      ['ZL', 'Z', ['Ljava/lang/CharSequence;']],
    ],
    extraFields: [
      ['Leu/kanade/tachiyomi/source/online/UriType$Manga;', 'Leu/kanade/tachiyomi/source/online/UriType$Manga;', 'INSTANCE'],
      ['Leu/kanade/tachiyomi/source/online/UriType$Chapter;', 'Leu/kanade/tachiyomi/source/online/UriType$Chapter;', 'INSTANCE'],
      ['Leu/kanade/tachiyomi/source/online/UriType$Unknown;', 'Leu/kanade/tachiyomi/source/online/UriType$Unknown;', 'INSTANCE'],
      ['Leu/kanade/tachiyomi/source/model/SManga;', 'Leu/kanade/tachiyomi/source/model/SManga$Companion;', 'Companion'],
      ['Leu/kanade/tachiyomi/source/model/SChapter;', 'Leu/kanade/tachiyomi/source/model/SChapter$Companion;', 'Companion'],
    ],
    extraMethods: [
      ['Ljava/lang/String;', 'Z', ['Ljava/lang/CharSequence;'], 'contains'],
      ['Leu/kanade/tachiyomi/source/model/SManga$Companion;', 'Leu/kanade/tachiyomi/source/model/SManga;', [], 'create'],
      ['Leu/kanade/tachiyomi/source/model/SManga;', 'V', ['Ljava/lang/String;'], 'setTitle'],
      ['Leu/kanade/tachiyomi/source/model/SManga;', 'V', ['Ljava/lang/String;'], 'setUrl'],
      ['Leu/kanade/tachiyomi/source/model/SChapter$Companion;', 'Leu/kanade/tachiyomi/source/model/SChapter;', [], 'create'],
      ['Leu/kanade/tachiyomi/source/model/SChapter;', 'V', ['Ljava/lang/String;'], 'setName'],
      ['Leu/kanade/tachiyomi/source/model/SChapter;', 'V', ['Ljava/lang/String;'], 'setUrl'],
      ['Leu/kanade/tachiyomi/source/model/SChapter;', 'V', ['F'], 'setChapter_number'],
      ['Ltest/ProbeSource;', 'Leu/kanade/tachiyomi/source/online/UriType;', ['Ljava/lang/String;'], 'getUriType'],
      ['Ltest/ProbeSource;', 'Ljava/lang/Object;', ['Ljava/lang/String;', 'Lkotlin/coroutines/Continuation;'], 'getManga'],
      ['Ltest/ProbeSource;', 'Ljava/lang/Object;', ['Ljava/lang/String;', 'Lkotlin/coroutines/Continuation;'], 'getChapter'],
    ],
    customVirtualMethods: [
      {
        name: 'getUriType',
        ret: 'Leu/kanade/tachiyomi/source/online/UriType;',
        params: ['Ljava/lang/String;'],
        buildCode: ({ sIdx, fIdx, mIdx }) => ({
          regs: 4,
          ins: 2,
          outs: 2,
          // v2 = this, v3 = uri
          insns: [
            // if (uri.contains("/manga/")) return UriType.Manga.INSTANCE
            ...constString(0, sIdx('/manga/')),             // 2 words
            ...invokeVirtual(mIdx('Ljava/lang/String;', 'contains'), [3, 0]), // 3 words
            0x0a | (1 << 8),                                // move-result v1 (1 word)
            ...ifEqz(1, 5),                                 // 2 words (+5 -> skip 2+1 words)
            ...sgetObject(0, fIdx('Leu/kanade/tachiyomi/source/online/UriType$Manga;', 'INSTANCE')), // 2 words
            returnObj(0),                                   // 1 word
            // if (uri.contains("/chapter/")) return UriType.Chapter.INSTANCE
            ...constString(0, sIdx('/chapter/')),           // 2 words
            ...invokeVirtual(mIdx('Ljava/lang/String;', 'contains'), [3, 0]), // 3 words
            0x0a | (1 << 8),                                // move-result v1 (1 word)
            ...ifEqz(1, 5),                                 // 2 words
            ...sgetObject(0, fIdx('Leu/kanade/tachiyomi/source/online/UriType$Chapter;', 'INSTANCE')), // 2 words
            returnObj(0),                                   // 1 word
            // else return UriType.Unknown.INSTANCE
            ...sgetObject(0, fIdx('Leu/kanade/tachiyomi/source/online/UriType$Unknown;', 'INSTANCE')),
            returnObj(0),
          ],
        }),
      },
      {
        name: 'getManga',
        ret: 'Ljava/lang/Object;',
        params: ['Ljava/lang/String;', 'Lkotlin/coroutines/Continuation;'],
        buildCode: ({ sIdx, fIdx, mIdx }) => ({
          regs: 5,
          ins: 3,
          outs: 2,
          insns: [
            ...sgetObject(0, fIdx('Leu/kanade/tachiyomi/source/model/SManga;', 'Companion')),
            ...invokeVirtual(mIdx('Leu/kanade/tachiyomi/source/model/SManga$Companion;', 'create'), [0]),
            moveResultObj(0),
            ...constString(1, sIdx('Resolved Manga')),
            ...invokeVirtual(mIdx('Leu/kanade/tachiyomi/source/model/SManga;', 'setTitle'), [0, 1]),
            ...constString(1, sIdx('/m/resolved')),
            ...invokeVirtual(mIdx('Leu/kanade/tachiyomi/source/model/SManga;', 'setUrl'), [0, 1]),
            returnObj(0),
          ],
        }),
      },
      {
        name: 'getChapter',
        ret: 'Ljava/lang/Object;',
        params: ['Ljava/lang/String;', 'Lkotlin/coroutines/Continuation;'],
        buildCode: ({ sIdx, fIdx, mIdx }) => ({
          regs: 5,
          ins: 3,
          outs: 2,
          insns: [
            ...sgetObject(0, fIdx('Leu/kanade/tachiyomi/source/model/SChapter;', 'Companion')),
            ...invokeVirtual(mIdx('Leu/kanade/tachiyomi/source/model/SChapter$Companion;', 'create'), [0]),
            moveResultObj(0),
            ...constString(1, sIdx('Resolved Ch 3.5')),
            ...invokeVirtual(mIdx('Leu/kanade/tachiyomi/source/model/SChapter;', 'setName'), [0, 1]),
            ...constString(1, sIdx('/c/resolved')),
            ...invokeVirtual(mIdx('Leu/kanade/tachiyomi/source/model/SChapter;', 'setUrl'), [0, 1]),
            ...const32(1, floatBits(3.5)),
            ...invokeVirtual(mIdx('Leu/kanade/tachiyomi/source/model/SChapter;', 'setChapter_number'), [0, 1]),
            returnObj(0),
          ],
        }),
      },
    ],
  });

  const vm = await createDexvm({ wasmBytes, http: () => '{}' });
  const { handle } = vm.call('open', { apkBase64: dex.toString('base64') });
  const srcs = vm.call('sources', { handle });
  assert.equal(srcs[0].resolvable, true);

  const mRes = vm.call('resolveUri', { handle, sourceId: srcs[0].id, uri: 'https://probe.test/manga/123' });
  assert.equal(mRes.type, 'manga');
  assert.equal(mRes.manga.title, 'Resolved Manga');
  assert.equal(mRes.manga.url, '/m/resolved');

  const cRes = vm.call('resolveUri', { handle, sourceId: srcs[0].id, uri: 'https://probe.test/chapter/456' });
  assert.equal(cRes.type, 'chapter');
  assert.equal(cRes.chapter.name, 'Resolved Ch 3.5');
  assert.equal(cRes.chapter.url, '/c/resolved');
  assert.equal(cRes.chapter.chapterNumber, 3.5);

  const uRes = vm.call('resolveUri', { handle, sourceId: srcs[0].id, uri: 'https://probe.test/about' });
  assert.deepEqual(uRes, { type: 'unknown' });
});
