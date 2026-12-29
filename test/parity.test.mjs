// Runs test/parity/parity.dex in the VM and compares every check with what the
// same classes print on a JVM with the real libraries (test/parity/expected.txt,
// written by test/parity/build.mjs).
//
// Known differences are listed with a reason in test/parity/known.json. A listed
// check that starts to match has to be removed from there.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { createDexvm } from '../dexvm-host.js';
import { hostHttp, site } from './parity/server.mjs';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const HERE = path.join(ROOT, 'test', 'parity');
const wasmBytes = fs.readFileSync(process.env.DEXVM_WASM || path.join(ROOT, 'dist', 'dexvm_bridge.wasm'));
const dex = fs.readFileSync(path.join(HERE, 'parity.dex')).toString('base64');
const known = JSON.parse(fs.readFileSync(path.join(HERE, 'known.json'), 'utf8'));

const groups = new Map();
for (const line of fs.readFileSync(path.join(HERE, 'expected.txt'), 'utf8').split('\n').filter(Boolean)) {
  const [group, index, kind, label, value] = line.split('\t');
  if (!groups.has(group)) groups.set(group, new Map());
  groups.get(group).set(label, { index: Number(index), result: `${kind} ${value}` });
}

async function run(group, number) {
  const results = new Map();
  const handler = site();
  let skip = 0;
  for (;;) {
    let running;
    const vm = await createDexvm({
      wasmBytes,
      log: () => {},
      sleep: (ms) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms),
      http: hostHttp(handler, (line) => {
        const [, index, kind, label, value] = line.split('\t');
        running = kind === '?' ? { index: Number(index), label } : undefined;
        if (kind !== '?') results.set(label, `${kind} ${value}`);
      }),
    });
    try {
      const { handle } = vm.call('open', { apkBase64: dex, logLevel: 4 });
      const [source] = vm.call('sources', { handle });
      vm.call('popular', { handle, sourceId: source.id, page: number * 1000 + skip });
      return results;
    } catch (error) {
      // The VM gave up inside one check: record it and go on behind it.
      if (!running) throw error;
      results.set(running.label, `VM ${error.message}`);
      skip = running.index + 1;
    }
  }
}

let number = 0;
for (const [group, checks] of groups) {
  const current = number++;
  test(`${group}: ${checks.size} checks behave as on the JVM`, async () => {
    const results = await run(group, current);
    const failures = [];
    for (const [label, { result }] of checks) {
      const actual = results.get(label);
      const listed = known[`${group}/${label}`];
      if (actual === result && listed) failures.push(`${label}: matches now, remove it from known.json`);
      if (actual !== result && !listed) failures.push(`${label}\n    JVM ${result}\n    VM  ${actual}`);
    }
    assert.equal(failures.length, 0, `${failures.length} differences\n  ${failures.join('\n  ')}`);
  });
}
