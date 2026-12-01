// Offline unit & regression tests for v0.2.11:
// 1. RangesKt.rangeUntil(Comparable, Comparable) + ComparableOpenEndRange + Int/Long/Char
//    OpenEndRange & MIN_VALUE edge cases (XipiManhua zh.xipimanhua 1.6.3 pages).
// 2. HanabiManga (zh.hanabimanga 1.6.8) reflective Preference(Context), clickable Preference,
//    clickPreference, AlertDialog + ViewGroup/EditText + setOnShowListener button override,
//    dialogAction validation/save/clear, Toast capture, exportPrefs, and summary refresh.
// 3. Standard AlertDialog.Builder DialogInterface.OnClickListener auto-dismiss +
//    setupPreferenceScreen exception propagation (never swallowed into []).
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
  let a = 1, b = 0;
  for (let i = 0; i < buf.length; i++) {
    a = (a + buf[i]) % 65521;
    b = (b + a) % 65521;
  }
  return ((b << 16) | a) >>> 0;
}

function buildMultiClassDex({
  strings = [],
  types = [],
  protos = [],
  fields = [],
  methods = [],
  classes = [],
}) {
  const stringSet = new Set([
    '<init>', 'V', 'I', 'J', 'Z', 'C', 'L',
    'Ljava/lang/Object;', 'Ljava/lang/String;',
    ...strings,
    ...types,
    ...protos.map(([sh]) => sh),
    ...fields.flatMap(([c, t, n]) => [c, t, n]),
    ...methods.flatMap(([c, r, p, n]) => [c, r, ...p, n]),
  ]);
  const stringList = [...stringSet].sort();
  const sIdx = (s) => {
    const i = stringList.indexOf(s);
    if (i < 0) throw new Error(`missing string ${s}`);
    return i;
  };

  const typeSet = new Set([
    'Ljava/lang/Object;', 'Ljava/lang/String;', 'V', 'I', 'J', 'Z', 'C',
    ...types,
  ]);
  const typeList = [...typeSet].sort((a, b) => sIdx(a) - sIdx(b));
  const tIdx = (t) => {
    const i = typeList.indexOf(t);
    if (i < 0) throw new Error(`missing type ${t}`);
    return i;
  };

  const protoMap = new Map();
  const addProto = (shorty, ret, params) => {
    const key = `${shorty}|${ret}|${params.join(',')}`;
    if (!protoMap.has(key)) protoMap.set(key, { shorty, ret, params });
  };
  addProto('V', 'V', []);
  for (const [sh, r, p] of protos) addProto(sh, r, p);
  const protoList = [...protoMap.values()].sort((a, b) => {
    const d1 = tIdx(a.ret) - tIdx(b.ret);
    if (d1 !== 0) return d1;
    const len = Math.min(a.params.length, b.params.length);
    for (let i = 0; i < len; i++) {
      const d = tIdx(a.params[i]) - tIdx(b.params[i]);
      if (d !== 0) return d;
    }
    return a.params.length - b.params.length;
  });
  const pIdx = (ret, params) => {
    const k = `${ret}|${params.join(',')}`;
    const i = protoList.findIndex((p) => `${p.ret}|${p.params.join(',')}` === k);
    if (i < 0) throw new Error(`missing proto ${k}`);
    return i;
  };

  const fieldList = fields.map(([cls, type, name]) => ({ cls, type, name })).sort((a, b) => {
    const d1 = tIdx(a.cls) - tIdx(b.cls);
    if (d1 !== 0) return d1;
    const d2 = sIdx(a.name) - sIdx(b.name);
    if (d2 !== 0) return d2;
    return tIdx(a.type) - tIdx(b.type);
  });
  const fIdx = (cls, name) => {
    const i = fieldList.findIndex((f) => f.cls === cls && f.name === name);
    if (i < 0) throw new Error(`missing field ${cls}.${name}`);
    return i;
  };

  const methodMap = new Map();
  const addMethod = (cls, ret, params, name) => {
    const key = `${cls}|${name}|${ret}|${params.join(',')}`;
    if (!methodMap.has(key)) methodMap.set(key, { cls, ret, params, name });
  };
  addMethod('Ljava/lang/Object;', 'V', [], '<init>');
  for (const [c, r, p, n] of methods) addMethod(c, r, p, n);
  const methodList = [...methodMap.values()].sort((a, b) => {
    const d1 = tIdx(a.cls) - tIdx(b.cls);
    if (d1 !== 0) return d1;
    const d2 = sIdx(a.name) - sIdx(b.name);
    if (d2 !== 0) return d2;
    return pIdx(a.ret, a.params) - pIdx(b.ret, b.params);
  });
  const mIdx = (cls, name, ret, params) => {
    const i = methodList.findIndex((m) => {
      if (m.cls !== cls || m.name !== name) return false;
      if (ret !== undefined && m.ret !== ret) return false;
      if (params !== undefined && m.params.join(',') !== params.join(',')) return false;
      return true;
    });
    if (i < 0) throw new Error(`missing method ${cls}.${name}`);
    return i;
  };

  const helpers = { sIdx, tIdx, pIdx, fIdx, mIdx };

  const headerSize = 0x70;
  const stringIdsOff = headerSize;
  const typeIdsOff = stringIdsOff + stringList.length * 4;
  const protoIdsOff = typeIdsOff + typeList.length * 4;
  const fieldIdsOff = protoIdsOff + protoList.length * 12;
  const methodIdsOff = fieldIdsOff + fieldList.length * 8;
  const classDefsOff = methodIdsOff + methodList.length * 8;
  let cursor = classDefsOff + classes.length * 32;

  const dataChunks = [];
  const pushBytes = (bytes, align = 1) => {
    while (cursor % align !== 0) {
      dataChunks.push(Buffer.from([0]));
      cursor++;
    }
    const off = cursor;
    const buf = Buffer.from(bytes);
    dataChunks.push(buf);
    cursor += buf.length;
    return off;
  };

  const stringDataOffs = stringList.map((s) => {
    const utf8 = Buffer.from(s, 'utf8');
    return pushBytes([...uleb128(s.length), ...utf8, 0]);
  });

  const protoParamOffs = protoList.map((p) => {
    if (p.params.length === 0) return 0;
    const buf = Buffer.alloc(4 + p.params.length * 2);
    buf.writeUInt32LE(p.params.length, 0);
    p.params.forEach((t, i) => buf.writeUInt16LE(tIdx(t), 4 + i * 2));
    return pushBytes(buf, 4);
  });

  const emitCode = (regs, ins, outs, insns) => {
    const buf = Buffer.alloc(16 + insns.length * 2);
    buf.writeUInt16LE(regs, 0);
    buf.writeUInt16LE(ins, 2);
    buf.writeUInt16LE(outs, 4);
    buf.writeUInt16LE(0, 6);
    buf.writeUInt32LE(0, 8);
    buf.writeUInt32LE(insns.length, 12);
    insns.forEach((u, i) => buf.writeUInt16LE(u, 16 + i * 2));
    return pushBytes(buf, 4);
  };

  const classMeta = classes.map((c) => {
    let ifacesOff = 0;
    if (c.ifaces && c.ifaces.length > 0) {
      const ibuf = Buffer.alloc(4 + c.ifaces.length * 2);
      ibuf.writeUInt32LE(c.ifaces.length, 0);
      c.ifaces.forEach((t, i) => ibuf.writeUInt16LE(tIdx(t), 4 + i * 2));
      ifacesOff = pushBytes(ibuf, 4);
    }

    const instFields = (c.instanceFields ? c.instanceFields(helpers) : []).sort((a, b) => a.idx - b.idx);
    const direct = (c.directMethods ? c.directMethods(helpers) : []).sort((a, b) => a.idx - b.idx);
    const virtual = (c.virtualMethods ? c.virtualMethods(helpers) : []).sort((a, b) => a.idx - b.idx);

    const directOffs = direct.map((m) => emitCode(m.regs, m.ins, m.outs, m.insns));
    const virtualOffs = virtual.map((m) => emitCode(m.regs, m.ins, m.outs, m.insns));

    const cd = [
      ...uleb128(0),
      ...uleb128(instFields.length),
      ...uleb128(direct.length),
      ...uleb128(virtual.length),
    ];
    let prev = 0;
    for (const f of instFields) {
      cd.push(...uleb128(f.idx - prev), ...uleb128(f.access ?? 1));
      prev = f.idx;
    }
    prev = 0;
    direct.forEach((m, i) => {
      cd.push(...uleb128(m.idx - prev), ...uleb128(m.access ?? 0x10001), ...uleb128(directOffs[i]));
      prev = m.idx;
    });
    prev = 0;
    virtual.forEach((m, i) => {
      cd.push(...uleb128(m.idx - prev), ...uleb128(m.access ?? 1), ...uleb128(virtualOffs[i]));
      prev = m.idx;
    });
    const classDataOff = pushBytes(cd);
    return {
      cls: c.cls,
      superCls: c.superCls,
      access: c.access ?? 1,
      ifacesOff,
      classDataOff,
    };
  });

  // Minimal map_list required by dex parser
  while (cursor % 4 !== 0) {
    dataChunks.push(Buffer.from([0]));
    cursor++;
  }
  const mapOff = cursor;
  const mapBuf = Buffer.alloc(16);
  mapBuf.writeUInt32LE(1, 0);
  mapBuf.writeUInt16LE(0x1000, 4);
  mapBuf.writeUInt16LE(0, 6);
  mapBuf.writeUInt32LE(1, 8);
  mapBuf.writeUInt32LE(mapOff, 12);
  dataChunks.push(mapBuf);
  cursor += mapBuf.length;

  const fileSize = cursor;
  const out = Buffer.alloc(fileSize);
  Buffer.from('dex\n035\0').copy(out, 0);
  out.writeUInt32LE(fileSize, 32);
  out.writeUInt32LE(headerSize, 36);
  out.writeUInt32LE(0x12345678, 40);
  out.writeUInt32LE(mapOff, 52);
  out.writeUInt32LE(stringList.length, 56);
  out.writeUInt32LE(stringIdsOff, 60);
  out.writeUInt32LE(typeList.length, 64);
  out.writeUInt32LE(typeIdsOff, 68);
  out.writeUInt32LE(protoList.length, 72);
  out.writeUInt32LE(protoIdsOff, 76);
  out.writeUInt32LE(fieldList.length, 80);
  out.writeUInt32LE(fieldList.length ? fieldIdsOff : 0, 84);
  out.writeUInt32LE(methodList.length, 88);
  out.writeUInt32LE(methodIdsOff, 92);
  out.writeUInt32LE(classes.length, 96);
  out.writeUInt32LE(classDefsOff, 100);
  out.writeUInt32LE(fileSize - classDefsOff - classes.length * 32, 104);
  out.writeUInt32LE(classDefsOff + classes.length * 32, 108);

  stringDataOffs.forEach((off, i) => out.writeUInt32LE(off, stringIdsOff + i * 4));
  typeList.forEach((t, i) => out.writeUInt32LE(sIdx(t), typeIdsOff + i * 4));
  protoList.forEach((p, i) => {
    const o = protoIdsOff + i * 12;
    out.writeUInt32LE(sIdx(p.shorty), o);
    out.writeUInt32LE(tIdx(p.ret), o + 4);
    out.writeUInt32LE(protoParamOffs[i], o + 8);
  });
  fieldList.forEach((f, i) => {
    const o = fieldIdsOff + i * 8;
    out.writeUInt16LE(tIdx(f.cls), o);
    out.writeUInt16LE(tIdx(f.type), o + 2);
    out.writeUInt32LE(sIdx(f.name), o + 4);
  });
  methodList.forEach((m, i) => {
    const o = methodIdsOff + i * 8;
    out.writeUInt16LE(tIdx(m.cls), o);
    out.writeUInt16LE(pIdx(m.ret, m.params), o + 2);
    out.writeUInt32LE(sIdx(m.name), o + 4);
  });
  classMeta.forEach((cm, i) => {
    const o = classDefsOff + i * 32;
    out.writeUInt32LE(tIdx(cm.cls), o);
    out.writeUInt32LE(cm.access, o + 4);
    out.writeUInt32LE(tIdx(cm.superCls), o + 8);
    out.writeUInt32LE(cm.ifacesOff, o + 12);
    out.writeUInt32LE(0xffffffff, o + 16);
    out.writeUInt32LE(0, o + 20);
    out.writeUInt32LE(cm.classDataOff, o + 24);
    out.writeUInt32LE(0, o + 28);
  });

  let pos = classDefsOff + classes.length * 32;
  for (const ch of dataChunks) {
    ch.copy(out, pos);
    pos += ch.length;
  }
  out.writeUInt32LE(adler32(out.subarray(12)), 8);
  return out;
}

// ---------------------------------------------------------------------------
// 1. XipiManhua (zh.xipimanhua v1.6.3) offline pages: decoyIndex uses
//    BigInteger.ZERO..<size.toBigInteger() (RangesKt.rangeUntil(Comparable, Comparable))
// ---------------------------------------------------------------------------
test('XipiManhua pages exercises RangesKt.rangeUntil(Comparable, Comparable) in decoyIndex', async () => {
  const apk = fs.readFileSync(path.join(FIXTURES, 'tachiyomi-zh.xipimanhua-v1.6.3.apk'));
  let mockOrderId = 2;
  const vm = await createDexvm({
    wasmBytes,
    http: () => JSON.stringify({
      status: 200,
      headers: [['content-type', 'application/json']],
      bodyBase64: Buffer.from(JSON.stringify({
        code: 0,
        data: {
          images: ['/img/0.webp', '/img/1.webp', '/img/2.webp', '/img/3.webp'],
          order_id: mockOrderId,
          sid: 0,
          line: 1,
        },
      })).toString('base64'),
    }),
  });

  const { handle } = vm.call('open', { apkBase64: apk.toString('base64') });
  const srcs = vm.call('sources', { handle });
  assert.equal(srcs[0].id, '10879178251255350');
  assert.equal(srcs[0].configurable, true);

  const chapterUrl = `${Buffer.from('123-456').toString('base64url')}-789`;

  // sid=0, size=4 => key = (0 ^ (4 * 0x85EBCA6B)) % 4 = 0.
  // order_id=2 => decoy = 2 in 0..<4 => drops /img/2.webp -> 3 pages.
  mockOrderId = 2;
  const p1 = vm.call('pages', { handle, sourceId: srcs[0].id, chapter: { url: chapterUrl, name: 'Ch 1' } });
  assert.deepEqual(
    p1.map((p) => p.imageUrl),
    [
      'https://hip-tx-1.s3imgs.top/img/0.webp',
      'https://hip-tx-1.s3imgs.top/img/1.webp',
      'https://hip-tx-1.s3imgs.top/img/3.webp',
    ],
  );

  // order_id=4 => decoy = 4 NOT in 0..<4 (exclusive upper bound!) -> keeps all 4 pages.
  mockOrderId = 4;
  const p2 = vm.call('pages', { handle, sourceId: srcs[0].id, chapter: { url: chapterUrl, name: 'Ch 1' } });
  assert.equal(p2.length, 4);

  // order_id=-1 => decoy = -1 NOT in 0..<4 -> keeps all 4 pages.
  mockOrderId = -1;
  const p3 = vm.call('pages', { handle, sourceId: srcs[0].id, chapter: { url: chapterUrl, name: 'Ch 1' } });
  assert.equal(p3.length, 4);

  vm.call('close', { handle });
});

// ---------------------------------------------------------------------------
// 2. Direct unit test for RangesKt.rangeUntil (Comparable, Int, Long, Char)
//    and OpenEndRange (contains, getStart, getEndExclusive, isEmpty, MIN_VALUE).
// ---------------------------------------------------------------------------
test('RangesKt.rangeUntil and OpenEndRange cover Comparable (BigInteger), Int, Long, Char, and MIN_VALUE edges', async () => {
  const dex = buildMultiClassDex({
    strings: [
      'Ltest/RangeSource;',
      'Leu/kanade/tachiyomi/source/online/HttpSource;',
      'Ljava/lang/Comparable;',
      'Ljava/math/BigInteger;',
      'Lkotlin/ranges/RangesKt;',
      'Lkotlin/ranges/OpenEndRange;',
      'Lkotlin/ranges/IntRange;',
      'Lkotlin/ranges/LongRange;',
      'Lkotlin/ranges/CharRange;',
      'Ljava/lang/StringBuilder;',
      'Ljava/lang/Integer;',
      'Ljava/lang/Long;',
      'Ljava/lang/Character;',
      'getName', 'getLang', 'getBaseUrl', 'getId',
      'valueOf', 'rangeUntil', 'until',
      'contains', 'isEmpty', 'getStart', 'getEndExclusive',
      'append', 'toString',
      'en', 'https://example.invalid', ',',
      'LL', 'LLL', 'LJ', 'LII', 'LJJ', 'LCC', 'ZL', 'ZI', 'ZJ', 'ZC', 'Z', 'L',
    ],
    types: [
      'Ltest/RangeSource;',
      'Leu/kanade/tachiyomi/source/online/HttpSource;',
      'Ljava/lang/Comparable;',
      'Ljava/math/BigInteger;',
      'Lkotlin/ranges/RangesKt;',
      'Lkotlin/ranges/OpenEndRange;',
      'Lkotlin/ranges/IntRange;',
      'Lkotlin/ranges/LongRange;',
      'Lkotlin/ranges/CharRange;',
      'Ljava/lang/StringBuilder;',
      'Ljava/lang/Integer;',
      'Ljava/lang/Long;',
      'Ljava/lang/Character;',
    ],
    protos: [
      ['L', 'Ljava/lang/String;', []],
      ['J', 'J', []],
      ['LJ', 'Ljava/math/BigInteger;', ['J']],
      ['LLL', 'Lkotlin/ranges/OpenEndRange;', ['Ljava/lang/Comparable;', 'Ljava/lang/Comparable;']],
      ['LII', 'Lkotlin/ranges/IntRange;', ['I', 'I']],
      ['LJJ', 'Lkotlin/ranges/LongRange;', ['J', 'J']],
      ['LCC', 'Lkotlin/ranges/CharRange;', ['C', 'C']],
      ['ZL', 'Z', ['Ljava/lang/Comparable;']],
      ['ZI', 'Z', ['I']],
      ['ZJ', 'Z', ['J']],
      ['ZC', 'Z', ['C']],
      ['Z', 'Z', []],
      ['L', 'Ljava/lang/Comparable;', []],
      ['LL', 'Ljava/lang/StringBuilder;', ['Ljava/lang/String;']],
      ['LL', 'Ljava/lang/StringBuilder;', ['Ljava/lang/Object;']],
      ['LZ', 'Ljava/lang/StringBuilder;', ['Z']],
      ['L', 'Ljava/lang/Integer;', []],
      ['L', 'Ljava/lang/Long;', []],
      ['L', 'Ljava/lang/Character;', []],
    ],
    methods: [
      ['Leu/kanade/tachiyomi/source/online/HttpSource;', 'V', [], '<init>'],
      ['Ltest/RangeSource;', 'V', [], '<init>'],
      ['Ltest/RangeSource;', 'Ljava/lang/String;', [], 'getName'],
      ['Ltest/RangeSource;', 'Ljava/lang/String;', [], 'getLang'],
      ['Ltest/RangeSource;', 'Ljava/lang/String;', [], 'getBaseUrl'],
      ['Ltest/RangeSource;', 'J', [], 'getId'],
      ['Ljava/math/BigInteger;', 'Ljava/math/BigInteger;', ['J'], 'valueOf'],
      ['Lkotlin/ranges/RangesKt;', 'Lkotlin/ranges/OpenEndRange;', ['Ljava/lang/Comparable;', 'Ljava/lang/Comparable;'], 'rangeUntil'],
      ['Lkotlin/ranges/RangesKt;', 'Lkotlin/ranges/IntRange;', ['I', 'I'], 'rangeUntil'],
      ['Lkotlin/ranges/RangesKt;', 'Lkotlin/ranges/LongRange;', ['J', 'J'], 'rangeUntil'],
      ['Lkotlin/ranges/RangesKt;', 'Lkotlin/ranges/CharRange;', ['C', 'C'], 'rangeUntil'],
      ['Lkotlin/ranges/RangesKt;', 'Lkotlin/ranges/CharRange;', ['C', 'C'], 'until'],
      ['Lkotlin/ranges/OpenEndRange;', 'Z', ['Ljava/lang/Comparable;'], 'contains'],
      ['Lkotlin/ranges/OpenEndRange;', 'Z', [], 'isEmpty'],
      ['Lkotlin/ranges/OpenEndRange;', 'Ljava/lang/Comparable;', [], 'getStart'],
      ['Lkotlin/ranges/OpenEndRange;', 'Ljava/lang/Comparable;', [], 'getEndExclusive'],
      ['Lkotlin/ranges/IntRange;', 'Z', ['I'], 'contains'],
      ['Lkotlin/ranges/IntRange;', 'Z', [], 'isEmpty'],
      ['Lkotlin/ranges/IntRange;', 'Ljava/lang/Integer;', [], 'getStart'],
      ['Lkotlin/ranges/IntRange;', 'Ljava/lang/Integer;', [], 'getEndExclusive'],
      ['Lkotlin/ranges/LongRange;', 'Z', ['J'], 'contains'],
      ['Lkotlin/ranges/LongRange;', 'Z', [], 'isEmpty'],
      ['Lkotlin/ranges/LongRange;', 'Ljava/lang/Long;', [], 'getStart'],
      ['Lkotlin/ranges/LongRange;', 'Ljava/lang/Long;', [], 'getEndExclusive'],
      ['Lkotlin/ranges/CharRange;', 'Z', ['C'], 'contains'],
      ['Lkotlin/ranges/CharRange;', 'Z', [], 'isEmpty'],
      ['Lkotlin/ranges/CharRange;', 'Ljava/lang/Character;', [], 'getStart'],
      ['Lkotlin/ranges/CharRange;', 'Ljava/lang/Character;', [], 'getEndExclusive'],
      ['Ljava/lang/StringBuilder;', 'V', [], '<init>'],
      ['Ljava/lang/StringBuilder;', 'Ljava/lang/StringBuilder;', ['Ljava/lang/String;'], 'append'],
      ['Ljava/lang/StringBuilder;', 'Ljava/lang/StringBuilder;', ['Ljava/lang/Object;'], 'append'],
      ['Ljava/lang/StringBuilder;', 'Ljava/lang/StringBuilder;', ['Z'], 'append'],
      ['Ljava/lang/StringBuilder;', 'Ljava/lang/String;', [], 'toString'],
    ],
    classes: [
      {
        cls: 'Ltest/RangeSource;',
        superCls: 'Leu/kanade/tachiyomi/source/online/HttpSource;',
        directMethods: ({ mIdx }) => [
          {
            idx: mIdx('Ltest/RangeSource;', '<init>'),
            regs: 1,
            ins: 1,
            outs: 1,
            insns: [
              0x1070, mIdx('Leu/kanade/tachiyomi/source/online/HttpSource;', '<init>'), 0x0000,
              0x000e,
            ],
          },
        ],
        virtualMethods: ({ sIdx, tIdx, mIdx }) => {
          const sbAppendZ = mIdx('Ljava/lang/StringBuilder;', 'append', 'Ljava/lang/StringBuilder;', ['Z']);
          const sbAppendObj = mIdx('Ljava/lang/StringBuilder;', 'append', 'Ljava/lang/StringBuilder;', ['Ljava/lang/Object;']);
          const sbAppendStr = mIdx('Ljava/lang/StringBuilder;', 'append', 'Ljava/lang/StringBuilder;', ['Ljava/lang/String;']);
          const biVal = mIdx('Ljava/math/BigInteger;', 'valueOf');
          const comma = sIdx(',');
          const appComma = () => [0x011a, comma, 0x206e, sbAppendStr, 0x0010];
          const appBoolReg1 = () => [0x206e, sbAppendZ, 0x0010, ...appComma()];
          const appObjReg1 = () => [0x206e, sbAppendObj, 0x0010, ...appComma()];

          // v0 = StringBuilder
          // v1 = scratch
          // v2/v3 = wide scratch or BigInt 0 / 3
          // v4 = range / BigInt
          // v5 = BigInt -1 / 1 / 3 / 4
          // v6/v7 = wide scratch
          // v8 = this
          const insns = [
            0x0022, tIdx('Ljava/lang/StringBuilder;'),
            0x1070, mIdx('Ljava/lang/StringBuilder;', '<init>'), 0x0000,

            // --- Comparable (BigInteger 0..<3) ---
            0x0216, 0x0000, // const-wide/16 v2, 0
            0x2071, biVal, 0x0032,
            0x040c, // v4 = BigInteger(0)
            0x0216, 0x0003,
            0x2071, biVal, 0x0032,
            0x050c, // v5 = BigInteger(3)
            0x2071, mIdx('Lkotlin/ranges/RangesKt;', 'rangeUntil', 'Lkotlin/ranges/OpenEndRange;', ['Ljava/lang/Comparable;', 'Ljava/lang/Comparable;']), 0x0054,
            0x060c, // v6 = 0..<3

            // start, endExclusive, isEmpty
            0x1072, mIdx('Lkotlin/ranges/OpenEndRange;', 'getStart'), 0x0006, 0x010c, ...appObjReg1(),
            0x1072, mIdx('Lkotlin/ranges/OpenEndRange;', 'getEndExclusive'), 0x0006, 0x010c, ...appObjReg1(),
            0x1072, mIdx('Lkotlin/ranges/OpenEndRange;', 'isEmpty'), 0x0006, 0x010a, ...appBoolReg1(),

            // contains(-1)=false, contains(0)=true, contains(3)=false
            0x0216, 0xffff, 0x2071, biVal, 0x0032, 0x010c,
            0x2072, mIdx('Lkotlin/ranges/OpenEndRange;', 'contains'), 0x0016, 0x010a, ...appBoolReg1(),
            0x2072, mIdx('Lkotlin/ranges/OpenEndRange;', 'contains'), 0x0046, 0x010a, ...appBoolReg1(),
            0x2072, mIdx('Lkotlin/ranges/OpenEndRange;', 'contains'), 0x0056, 0x010a, ...appBoolReg1(),

            // Empty ComparableOpenEndRange: 3..<3 -> isEmpty=true, contains(3)=false
            0x2071, mIdx('Lkotlin/ranges/RangesKt;', 'rangeUntil', 'Lkotlin/ranges/OpenEndRange;', ['Ljava/lang/Comparable;', 'Ljava/lang/Comparable;']), 0x0055,
            0x060c,
            0x1072, mIdx('Lkotlin/ranges/OpenEndRange;', 'isEmpty'), 0x0006, 0x010a, ...appBoolReg1(),
            0x2072, mIdx('Lkotlin/ranges/OpenEndRange;', 'contains'), 0x0056, 0x010a, ...appBoolReg1(),

            // --- Int rangeUntil(1, 4) and MIN_VALUE edge (0..<Int.MIN_VALUE) ---
            0x1412, // v4 = 1
            0x4512, // v5 = 4
            0x2071, mIdx('Lkotlin/ranges/RangesKt;', 'rangeUntil', 'Lkotlin/ranges/IntRange;', ['I', 'I']), 0x0054,
            0x060c,
            0x106e, mIdx('Lkotlin/ranges/IntRange;', 'getStart'), 0x0006, 0x010c, ...appObjReg1(),
            0x106e, mIdx('Lkotlin/ranges/IntRange;', 'getEndExclusive'), 0x0006, 0x010c, ...appObjReg1(),
            0x106e, mIdx('Lkotlin/ranges/IntRange;', 'isEmpty'), 0x0006, 0x010a, ...appBoolReg1(),
            0x206e, mIdx('Lkotlin/ranges/IntRange;', 'contains'), 0x0046, 0x010a, ...appBoolReg1(), // 1 -> true
            0x206e, mIdx('Lkotlin/ranges/IntRange;', 'contains'), 0x0056, 0x010a, ...appBoolReg1(), // 4 -> false

            // 0..<Int.MIN_VALUE must be empty!
            0x0412, // v4 = 0
            0x0515, 0x8000, // const/high16 v5, 0x80000000 (Int.MIN_VALUE)
            0x2071, mIdx('Lkotlin/ranges/RangesKt;', 'rangeUntil', 'Lkotlin/ranges/IntRange;', ['I', 'I']), 0x0054,
            0x060c,
            0x106e, mIdx('Lkotlin/ranges/IntRange;', 'isEmpty'), 0x0006, 0x010a, ...appBoolReg1(),
            0x206e, mIdx('Lkotlin/ranges/IntRange;', 'contains'), 0x0046, 0x010a, ...appBoolReg1(),

            // --- Long rangeUntil(10L, 13L) and MIN_VALUE edge (0L..<Long.MIN_VALUE) ---
            0x0216, 10,
            0x0416, 13,
            0x4071, mIdx('Lkotlin/ranges/RangesKt;', 'rangeUntil', 'Lkotlin/ranges/LongRange;', ['J', 'J']), 0x5432,
            0x060c,
            0x106e, mIdx('Lkotlin/ranges/LongRange;', 'getEndExclusive'), 0x0006, 0x010c, ...appObjReg1(),
            0x306e, mIdx('Lkotlin/ranges/LongRange;', 'contains'), 0x0326, 0x010a, ...appBoolReg1(), // 10L -> true
            0x306e, mIdx('Lkotlin/ranges/LongRange;', 'contains'), 0x0546, 0x010a, ...appBoolReg1(), // 13L -> false

            0x0216, 0,
            0x0419, 0x8000, // const-wide/high16 v4, Long.MIN_VALUE
            0x4071, mIdx('Lkotlin/ranges/RangesKt;', 'rangeUntil', 'Lkotlin/ranges/LongRange;', ['J', 'J']), 0x5432,
            0x060c,
            0x106e, mIdx('Lkotlin/ranges/LongRange;', 'isEmpty'), 0x0006, 0x010a, ...appBoolReg1(),

            // --- Char rangeUntil('a', 'd') and until('a', 'a') ---
            0x0413, 97,  // 'a'
            0x0513, 100, // 'd'
            0x2071, mIdx('Lkotlin/ranges/RangesKt;', 'rangeUntil', 'Lkotlin/ranges/CharRange;', ['C', 'C']), 0x0054,
            0x060c,
            0x106e, mIdx('Lkotlin/ranges/CharRange;', 'getEndExclusive'), 0x0006, 0x010c, ...appObjReg1(),
            0x206e, mIdx('Lkotlin/ranges/CharRange;', 'contains'), 0x0046, 0x010a, ...appBoolReg1(), // 'a' -> true
            0x206e, mIdx('Lkotlin/ranges/CharRange;', 'contains'), 0x0056, 0x010a, ...appBoolReg1(), // 'd' -> false
            0x2071, mIdx('Lkotlin/ranges/RangesKt;', 'until', 'Lkotlin/ranges/CharRange;', ['C', 'C']), 0x0044,
            0x060c,
            0x106e, mIdx('Lkotlin/ranges/CharRange;', 'isEmpty'), 0x0006, 0x010a, ...appBoolReg1(),

            0x106e, mIdx('Ljava/lang/StringBuilder;', 'toString'), 0x0000,
            0x000c,
            0x0011,
          ];

          return [
            {
              idx: mIdx('Ltest/RangeSource;', 'getName'),
              regs: 9,
              ins: 1,
              outs: 4,
              insns,
            },
            {
              idx: mIdx('Ltest/RangeSource;', 'getLang'),
              regs: 2,
              ins: 1,
              outs: 0,
              insns: [0x001a, sIdx('en'), 0x0011],
            },
            {
              idx: mIdx('Ltest/RangeSource;', 'getBaseUrl'),
              regs: 2,
              ins: 1,
              outs: 0,
              insns: [0x001a, sIdx('https://example.invalid'), 0x0011],
            },
            {
              idx: mIdx('Ltest/RangeSource;', 'getId'),
              regs: 3,
              ins: 1,
              outs: 0,
              insns: [0x0016, 41, 0x0010],
            },
          ];
        },
      },
    ],
  });

  const vm = await createDexvm({ wasmBytes, http: () => '{}' });
  const { handle } = vm.call('open', { apkBase64: dex.toString('base64') });
  const name = vm.call('sources', { handle })[0].name;
  assert.equal(
    name,
    [
      // Comparable 0..<3: start, endExcl, isEmpty, contains(-1), contains(0), contains(3)
      '0', '3', 'false', 'false', 'true', 'false',
      // Comparable 3..<3: isEmpty, contains(3)
      'true', 'false',
      // Int 1..<4: start, endExcl, isEmpty, contains(1), contains(4)
      '1', '4', 'false', 'true', 'false',
      // Int 0..<MIN_VALUE: isEmpty, contains(0)
      'true', 'false',
      // Long 10L..<13L: endExcl, contains(10), contains(13)
      '13', 'true', 'false',
      // Long 0L..<MIN_VALUE: isEmpty
      'true',
      // Char 'a'..<'d': endExcl, contains('a'), contains('d'), until('a','a').isEmpty
      'd', 'true', 'false', 'true',
      '',
    ].join(','),
  );
  vm.call('close', { handle });
});

// ---------------------------------------------------------------------------
// 3. HanabiManga (zh.hanabimanga v1.6.8) full offline acceptance:
//    preferences -> clickPreference(EMAIL) -> empty save (dismissed:false + toast)
//    -> filled save (dismissed:true + exportPrefs + updated summary) -> clear.
// ---------------------------------------------------------------------------
test('HanabiManga preferences, clickPreference, and dialogAction full lifecycle', async () => {
  const apk = fs.readFileSync(path.join(FIXTURES, 'tachiyomi-zh.hanabimanga-v1.6.8.apk'));
  const vm = await createDexvm({ wasmBytes, http: () => '{}' });

  const { handle } = vm.call('open', { apkBase64: apk.toString('base64') });
  const srcs = vm.call('sources', { handle });
  assert.equal(srcs.length, 1);
  assert.equal(srcs[0].id, '6689953277839268159');
  assert.equal(srcs[0].configurable, true);
  const sid = srcs[0].id;

  // 1. preferences returns all 3 items; EMAIL is clickable with initial summary
  const prefs1 = vm.call('preferences', { handle, sourceId: sid });
  assert.equal(prefs1.length, 1);
  assert.equal(prefs1[0].kind, 'androidx.preference.PreferenceScreen');
  const items1 = prefs1[0].children;
  assert.equal(items1.length, 3);
  assert.equal(items1[0].key, 'EMAIL');
  assert.equal(items1[0].title, '登录账号');
  assert.equal(items1[0].kind, 'androidx.preference.Preference');
  assert.equal(items1[0].clickable, true);
  assert.equal(items1[0].summary, '未配置（部分章节需要登录后才能阅读）');
  assert.equal(items1[1].key, 'POPULAR_MANGA');
  assert.equal(items1[1].clickable, undefined);
  assert.equal(items1[2].key, 'AI_SUPER_RESOLUTION');
  assert.equal(items1[2].clickable, undefined);

  // Non-clickable preference and unknown key reject clickPreference
  assert.throws(() => vm.call('clickPreference', { handle, sourceId: sid, key: 'POPULAR_MANGA' }), /no click listener/);
  assert.throws(() => vm.call('clickPreference', { handle, sourceId: sid, key: 'NO_SUCH_KEY' }), /no preference/);

  // 2. clickPreference(EMAIL) opens the AlertDialog with 2 EditTexts + 2 buttons
  const click1 = vm.call('clickPreference', { handle, sourceId: sid, key: 'EMAIL' });
  assert.deepEqual(click1.toasts, []);
  const dlg = click1.dialog;
  assert.ok(dlg);
  assert.equal(dlg.title, '登录账号');
  assert.equal(dlg.message, '填写花火漫画账号，阅读需要权限的章节时会自动登录');
  assert.equal(dlg.fields.length, 2);
  assert.equal(dlg.fields[0].hint, '邮箱');
  assert.equal(dlg.fields[0].text, '');
  assert.equal(dlg.fields[0].password, false);
  assert.equal(dlg.fields[1].hint, '登录密码');
  assert.equal(dlg.fields[1].text, '');
  assert.equal(dlg.fields[1].password, true);
  assert.deepEqual(dlg.buttons, [
    { which: -1, text: '保存' },
    { which: -2, text: '清空' },
  ]);

  // 3. Empty fields + "保存" -> dismissed: false, toast captured, dialog stays open
  const actEmpty = vm.call('dialogAction', {
    handle,
    dialogId: dlg.id,
    which: -1,
    fields: { [dlg.fields[0].id]: '', [dlg.fields[1].id]: '' },
  });
  assert.equal(actEmpty.dismissed, false);
  assert.deepEqual(actEmpty.toasts, ['账号和密码都不能为空']);
  assert.ok(actEmpty.dialog);
  assert.equal(actEmpty.dialog.id, dlg.id);

  // 4. Filled fields + "保存" -> dismissed: true, prefs written, summary updated
  const actSave = vm.call('dialogAction', {
    handle,
    dialogId: dlg.id,
    which: -1,
    fields: { [dlg.fields[0].id]: '  reader@hanabi.test  ', [dlg.fields[1].id]: 'pass1234' },
  });
  assert.equal(actSave.dismissed, true);
  assert.equal(actSave.dialog, undefined);
  assert.deepEqual(actSave.toasts, []);

  // Re-acting on a dismissed dialog must fail cleanly
  assert.throws(
    () => vm.call('dialogAction', { handle, dialogId: dlg.id, which: -1, fields: {} }),
    /already dismissed/,
  );

  const exported1 = vm.call('exportPrefs', { handle });
  assert.equal(exported1[`source_${sid}`]?.EMAIL, 'reader@hanabi.test');
  assert.equal(exported1[`source_${sid}`]?.PASSWORD, 'pass1234');

  const prefs2 = vm.call('preferences', { handle, sourceId: sid });
  assert.equal(prefs2[0].children[0].summary, '已配置：reader@hanabi.test');

  // 5. Re-open dialog -> fields pre-populated; click "清空" -> prefs cleared & summary reverted
  const click2 = vm.call('clickPreference', { handle, sourceId: sid, key: 'EMAIL' });
  assert.equal(click2.dialog.fields[0].text, 'reader@hanabi.test');
  assert.equal(click2.dialog.fields[1].text, 'pass1234');

  const actClear = vm.call('dialogAction', {
    handle,
    dialogId: click2.dialog.id,
    which: -2,
    fields: {},
  });
  assert.equal(actClear.dismissed, true);

  const exported2 = vm.call('exportPrefs', { handle });
  assert.equal(exported2[`source_${sid}`]?.EMAIL, undefined);
  assert.equal(exported2[`source_${sid}`]?.PASSWORD, undefined);

  const prefs3 = vm.call('preferences', { handle, sourceId: sid });
  assert.equal(prefs3[0].children[0].summary, '未配置（部分章节需要登录后才能阅读）');

  vm.call('close', { handle });
});

// ---------------------------------------------------------------------------
// 4. Standard AlertDialog.Builder DialogInterface.OnClickListener auto-dismiss
//    (without setOnShowListener button override) + reflective Preference(Context).
// ---------------------------------------------------------------------------
test('AlertDialog.Builder standard button listener auto-dismisses and captures Toast', async () => {
  const dex = buildMultiClassDex({
    strings: [
      'Ltest/DialogSource;',
      'Ltest/PrefClick;',
      'Ltest/DlgClick;',
      'Leu/kanade/tachiyomi/source/online/HttpSource;',
      'Leu/kanade/tachiyomi/source/ConfigurableSource;',
      'Landroidx/preference/PreferenceScreen;',
      'Landroidx/preference/Preference;',
      'Landroidx/preference/Preference$OnPreferenceClickListener;',
      'Landroid/content/Context;',
      'Landroid/content/DialogInterface;',
      'Landroid/content/DialogInterface$OnClickListener;',
      'Landroid/app/AlertDialog;',
      'Landroid/app/AlertDialog$Builder;',
      'Landroid/widget/Toast;',
      'Ljava/lang/CharSequence;',
      'Ljava/lang/Class;',
      '[Ljava/lang/Class;',
      '[Ljava/lang/Object;',
      'Ljava/lang/reflect/Constructor;',
      'getName', 'getLang', 'getBaseUrl',
      'setupPreferenceScreen', 'getContext', 'getConstructor', 'newInstance',
      'setKey', 'setTitle', 'setOnPreferenceClickListener', 'addPreference',
      'onPreferenceClick', 'onClick',
      'setTitle', 'setMessage', 'setPositiveButton', 'show', 'makeText',
      'DialogSource', 'en', 'https://example.invalid',
      'action_key', 'Run Action', 'Confirm', 'Proceed?', 'OK', 'confirmed-toast',
      'L', 'VL', 'ZL', 'VLI', 'LL', 'LLL', 'LLLI', 'Z',
    ],
    types: [
      'Ltest/DialogSource;',
      'Ltest/PrefClick;',
      'Ltest/DlgClick;',
      'Leu/kanade/tachiyomi/source/online/HttpSource;',
      'Leu/kanade/tachiyomi/source/ConfigurableSource;',
      'Landroidx/preference/PreferenceScreen;',
      'Landroidx/preference/Preference;',
      'Landroidx/preference/Preference$OnPreferenceClickListener;',
      'Landroid/content/Context;',
      'Landroid/content/DialogInterface;',
      'Landroid/content/DialogInterface$OnClickListener;',
      'Landroid/app/AlertDialog;',
      'Landroid/app/AlertDialog$Builder;',
      'Landroid/widget/Toast;',
      'Ljava/lang/CharSequence;',
      'Ljava/lang/Class;',
      '[Ljava/lang/Class;',
      '[Ljava/lang/Object;',
      'Ljava/lang/reflect/Constructor;',
    ],
    protos: [
      ['L', 'Ljava/lang/String;', []],
      ['J', 'J', []],
      ['L', 'Landroid/content/Context;', []],
      ['VL', 'V', ['Landroidx/preference/PreferenceScreen;']],
      ['VL', 'V', ['Landroid/content/Context;']],
      ['VL', 'V', ['Ljava/lang/String;']],
      ['VL', 'V', ['Ljava/lang/CharSequence;']],
      ['VL', 'V', ['Landroidx/preference/Preference$OnPreferenceClickListener;']],
      ['ZL', 'Z', ['Landroidx/preference/Preference;']],
      ['VLI', 'V', ['Landroid/content/DialogInterface;', 'I']],
      ['LL', 'Ljava/lang/reflect/Constructor;', ['[Ljava/lang/Class;']],
      ['LL', 'Ljava/lang/Object;', ['[Ljava/lang/Object;']],
      ['LL', 'Landroid/app/AlertDialog$Builder;', ['Ljava/lang/CharSequence;']],
      ['LLL', 'Landroid/app/AlertDialog$Builder;', ['Ljava/lang/CharSequence;', 'Landroid/content/DialogInterface$OnClickListener;']],
      ['L', 'Landroid/app/AlertDialog;', []],
      ['LLLI', 'Landroid/widget/Toast;', ['Landroid/content/Context;', 'Ljava/lang/CharSequence;', 'I']],
    ],
    fields: [
      ['Ltest/PrefClick;', 'Landroid/content/Context;', 'ctx'],
      ['Ltest/DlgClick;', 'Landroid/content/Context;', 'ctx'],
    ],
    methods: [
      ['Leu/kanade/tachiyomi/source/online/HttpSource;', 'V', [], '<init>'],
      ['Ltest/DialogSource;', 'V', [], '<init>'],
      ['Ltest/DialogSource;', 'Ljava/lang/String;', [], 'getName'],
      ['Ltest/DialogSource;', 'Ljava/lang/String;', [], 'getLang'],
      ['Ltest/DialogSource;', 'Ljava/lang/String;', [], 'getBaseUrl'],
      ['Ltest/DialogSource;', 'J', [], 'getId'],
      ['Ltest/DialogSource;', 'V', ['Landroidx/preference/PreferenceScreen;'], 'setupPreferenceScreen'],
      ['Landroidx/preference/PreferenceScreen;', 'Landroid/content/Context;', [], 'getContext'],
      ['Landroidx/preference/PreferenceScreen;', 'Z', ['Landroidx/preference/Preference;'], 'addPreference'],
      ['Ljava/lang/Class;', 'Ljava/lang/reflect/Constructor;', ['[Ljava/lang/Class;'], 'getConstructor'],
      ['Ljava/lang/reflect/Constructor;', 'Ljava/lang/Object;', ['[Ljava/lang/Object;'], 'newInstance'],
      ['Landroidx/preference/Preference;', 'V', ['Ljava/lang/String;'], 'setKey'],
      ['Landroidx/preference/Preference;', 'V', ['Ljava/lang/CharSequence;'], 'setTitle'],
      ['Landroidx/preference/Preference;', 'V', ['Landroidx/preference/Preference$OnPreferenceClickListener;'], 'setOnPreferenceClickListener'],
      ['Ltest/PrefClick;', 'V', ['Landroid/content/Context;'], '<init>'],
      ['Ltest/PrefClick;', 'Z', ['Landroidx/preference/Preference;'], 'onPreferenceClick'],
      ['Ltest/DlgClick;', 'V', ['Landroid/content/Context;'], '<init>'],
      ['Ltest/DlgClick;', 'V', ['Landroid/content/DialogInterface;', 'I'], 'onClick'],
      ['Landroid/app/AlertDialog$Builder;', 'V', ['Landroid/content/Context;'], '<init>'],
      ['Landroid/app/AlertDialog$Builder;', 'Landroid/app/AlertDialog$Builder;', ['Ljava/lang/CharSequence;'], 'setTitle'],
      ['Landroid/app/AlertDialog$Builder;', 'Landroid/app/AlertDialog$Builder;', ['Ljava/lang/CharSequence;'], 'setMessage'],
      ['Landroid/app/AlertDialog$Builder;', 'Landroid/app/AlertDialog$Builder;', ['Ljava/lang/CharSequence;', 'Landroid/content/DialogInterface$OnClickListener;'], 'setPositiveButton'],
      ['Landroid/app/AlertDialog$Builder;', 'Landroid/app/AlertDialog;', [], 'show'],
      ['Landroid/widget/Toast;', 'Landroid/widget/Toast;', ['Landroid/content/Context;', 'Ljava/lang/CharSequence;', 'I'], 'makeText'],
      ['Landroid/widget/Toast;', 'V', [], 'show'],
    ],
    classes: [
      {
        cls: 'Ltest/DialogSource;',
        superCls: 'Leu/kanade/tachiyomi/source/online/HttpSource;',
        ifaces: ['Leu/kanade/tachiyomi/source/ConfigurableSource;'],
        directMethods: ({ mIdx }) => [
          {
            idx: mIdx('Ltest/DialogSource;', '<init>'),
            regs: 1,
            ins: 1,
            outs: 1,
            insns: [
              0x1070, mIdx('Leu/kanade/tachiyomi/source/online/HttpSource;', '<init>'), 0x0000,
              0x000e,
            ],
          },
        ],
        virtualMethods: ({ sIdx, tIdx, mIdx }) => [
          {
            idx: mIdx('Ltest/DialogSource;', 'getName'),
            regs: 2,
            ins: 1,
            outs: 0,
            insns: [0x001a, sIdx('DialogSource'), 0x0011],
          },
          {
            idx: mIdx('Ltest/DialogSource;', 'getLang'),
            regs: 2,
            ins: 1,
            outs: 0,
            insns: [0x001a, sIdx('en'), 0x0011],
          },
          {
            idx: mIdx('Ltest/DialogSource;', 'getBaseUrl'),
            regs: 2,
            ins: 1,
            outs: 0,
            insns: [0x001a, sIdx('https://example.invalid'), 0x0011],
          },
          {
            idx: mIdx('Ltest/DialogSource;', 'getId'),
            regs: 3,
            ins: 1,
            outs: 0,
            insns: [0x0016, 42, 0x0010],
          },
          {
            // setupPreferenceScreen(screen):
            //   ctx = screen.getContext()
            //   ctor = Preference.class.getConstructor(new Class[]{ Context.class })
            //   pref = (Preference) ctor.newInstance(new Object[]{ ctx })
            //   pref.setKey("action_key"); pref.setTitle("Run Action");
            //   pref.setOnPreferenceClickListener(new PrefClick(ctx));
            //   screen.addPreference(pref);
            idx: mIdx('Ltest/DialogSource;', 'setupPreferenceScreen'),
            regs: 7,
            ins: 2,
            outs: 2,
            insns: [
              // v5 = this, v6 = screen
              0x106e, mIdx('Landroidx/preference/PreferenceScreen;', 'getContext'), 0x0006,
              0x000c, // v0 = ctx
              0x1112, // v1 = 1
              0x0212, // v2 = 0
              0x1323, tIdx('[Ljava/lang/Class;'), // v3 = new Class[1]
              0x041c, tIdx('Landroid/content/Context;'), // v4 = Context.class
              0x044d, 0x0203, // v3[0] = v4
              0x041c, tIdx('Landroidx/preference/Preference;'), // v4 = Preference.class
              0x206e, mIdx('Ljava/lang/Class;', 'getConstructor'), 0x0034,
              0x030c, // v3 = ctor
              0x1423, tIdx('[Ljava/lang/Object;'), // v4 = new Object[1]
              0x004d, 0x0204, // v4[0] = ctx
              0x206e, mIdx('Ljava/lang/reflect/Constructor;', 'newInstance'), 0x0043,
              0x010c, // v1 = pref
              0x011f, tIdx('Landroidx/preference/Preference;'),
              0x021a, sIdx('action_key'),
              0x206e, mIdx('Landroidx/preference/Preference;', 'setKey'), 0x0021,
              0x021a, sIdx('Run Action'),
              0x206e, mIdx('Landroidx/preference/Preference;', 'setTitle'), 0x0021,
              0x0222, tIdx('Ltest/PrefClick;'),
              0x2070, mIdx('Ltest/PrefClick;', '<init>'), 0x0002,
              0x206e, mIdx('Landroidx/preference/Preference;', 'setOnPreferenceClickListener'), 0x0021,
              0x206e, mIdx('Landroidx/preference/PreferenceScreen;', 'addPreference'), 0x0016,
              0x000e,
            ],
          },
        ],
      },
      {
        cls: 'Ltest/PrefClick;',
        superCls: 'Ljava/lang/Object;',
        ifaces: ['Landroidx/preference/Preference$OnPreferenceClickListener;'],
        instanceFields: ({ fIdx }) => [{ idx: fIdx('Ltest/PrefClick;', 'ctx') }],
        directMethods: ({ fIdx, mIdx }) => [
          {
            idx: mIdx('Ltest/PrefClick;', '<init>'),
            regs: 2,
            ins: 2,
            outs: 1,
            insns: [
              0x1070, mIdx('Ljava/lang/Object;', '<init>'), 0x0000,
              0x015b, fIdx('Ltest/PrefClick;', 'ctx'), // this.ctx = v1
              0x000e,
            ],
          },
        ],
        virtualMethods: ({ sIdx, tIdx, fIdx, mIdx }) => [
          {
            idx: mIdx('Ltest/PrefClick;', 'onPreferenceClick'),
            regs: 5,
            ins: 2,
            outs: 3,
            insns: [
              // v3 = this, v4 = pref
              0x3054, fIdx('Ltest/PrefClick;', 'ctx'), // v0 = this.ctx
              0x0122, tIdx('Landroid/app/AlertDialog$Builder;'),
              0x2070, mIdx('Landroid/app/AlertDialog$Builder;', '<init>'), 0x0001,
              0x021a, sIdx('Confirm'),
              0x206e, mIdx('Landroid/app/AlertDialog$Builder;', 'setTitle'), 0x0021,
              0x021a, sIdx('Proceed?'),
              0x206e, mIdx('Landroid/app/AlertDialog$Builder;', 'setMessage'), 0x0021,
              0x0222, tIdx('Ltest/DlgClick;'),
              0x2070, mIdx('Ltest/DlgClick;', '<init>'), 0x0002, // new DlgClick(ctx)
              0x001a, sIdx('OK'),
              0x306e, mIdx('Landroid/app/AlertDialog$Builder;', 'setPositiveButton'), 0x0201,
              0x106e, mIdx('Landroid/app/AlertDialog$Builder;', 'show'), 0x0001,
              0x1012, // return true
              0x000f,
            ],
          },
        ],
      },
      {
        cls: 'Ltest/DlgClick;',
        superCls: 'Ljava/lang/Object;',
        ifaces: ['Landroid/content/DialogInterface$OnClickListener;'],
        instanceFields: ({ fIdx }) => [{ idx: fIdx('Ltest/DlgClick;', 'ctx') }],
        directMethods: ({ fIdx, mIdx }) => [
          {
            idx: mIdx('Ltest/DlgClick;', '<init>'),
            regs: 2,
            ins: 2,
            outs: 1,
            insns: [
              0x1070, mIdx('Ljava/lang/Object;', '<init>'), 0x0000,
              0x015b, fIdx('Ltest/DlgClick;', 'ctx'),
              0x000e,
            ],
          },
        ],
        virtualMethods: ({ sIdx, fIdx, mIdx }) => [
          {
            idx: mIdx('Ltest/DlgClick;', 'onClick'),
            regs: 6,
            ins: 3,
            outs: 3,
            insns: [
              // v3 = this, v4 = dialog, v5 = which
              0x3054, fIdx('Ltest/DlgClick;', 'ctx'), // v0 = this.ctx
              0x011a, sIdx('confirmed-toast'),
              0x0212, // Toast.LENGTH_SHORT = 0
              0x3071, mIdx('Landroid/widget/Toast;', 'makeText'), 0x0210,
              0x000c,
              0x106e, mIdx('Landroid/widget/Toast;', 'show'), 0x0000,
              0x000e,
            ],
          },
        ],
      },
    ],
  });

  const vm = await createDexvm({ wasmBytes, http: () => '{}' });
  const { handle } = vm.call('open', { apkBase64: dex.toString('base64') });
  const srcs = vm.call('sources', { handle });
  assert.equal(srcs[0].configurable, true);
  const sid = srcs[0].id;

  const prefs = vm.call('preferences', { handle, sourceId: sid });
  assert.equal(prefs[0].children.length, 1);
  assert.equal(prefs[0].children[0].key, 'action_key');
  assert.equal(prefs[0].children[0].clickable, true);

  const click = vm.call('clickPreference', { handle, sourceId: sid, key: 'action_key' });
  assert.equal(click.dialog.title, 'Confirm');
  assert.equal(click.dialog.message, 'Proceed?');
  assert.deepEqual(click.dialog.fields, []);
  assert.deepEqual(click.dialog.buttons, [{ which: -1, text: 'OK' }]);

  const act = vm.call('dialogAction', { handle, dialogId: click.dialog.id, which: -1, fields: {} });
  assert.equal(act.dismissed, true);
  assert.equal(act.dialog, undefined);
  assert.deepEqual(act.toasts, ['confirmed-toast']);

  vm.call('close', { handle });
});
