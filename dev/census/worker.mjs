// One extension's VM. Everything the VM asks its host for (`http`, `webview`)
// is a message to the main thread and an Atomics.wait for the answer.
import fs from 'node:fs';
import nodeVm from 'node:vm';
import { parentPort, receiveMessageOnPort, workerData } from 'node:worker_threads';
import { pathToFileURL } from 'node:url';

const { host, wasm, port, signal, webview } = workerData;
const { createDexvm } = await import(pathToFileURL(host).href);
const cell = new Int32Array(signal);
const idle = new Int32Array(new SharedArrayBuffer(4));

function ask(kind, json) {
  const seen = Atomics.load(cell, 0);
  port.postMessage({ kind, json });
  for (;;) {
    Atomics.wait(cell, 0, seen);
    const reply = receiveMessageOnPort(port);
    if (reply) return reply.message;
  }
}

function evalJs(source) {
  try {
    const value = nodeVm.runInNewContext(source, {}, { timeout: 5000 });
    return JSON.stringify({ ok: true, value: value === undefined ? null : value });
  } catch (error) {
    return JSON.stringify({ ok: false, error: String(error?.message ?? error) });
  }
}

const warnings = new Map();
const vm = await createDexvm({
  wasmBytes: fs.readFileSync(wasm),
  http: (json) => ask('http', json),
  sleep: (ms) => void Atomics.wait(idle, 0, 0, ms),
  evalJs,
  log: (level, message) => {
    if (level >= 3) warnings.set(message, (warnings.get(message) ?? 0) + 1);
  },
  ...(webview ? { webview: (json) => ask('webview', json) } : {}),
});

parentPort.on('message', ({ op, args }) => {
  let reply;
  try {
    reply = { value: vm.call(op, args) };
  } catch (error) {
    reply = { error: { kind: error.kind ?? 'host', message: String(error.message), javaStack: error.javaStack } };
  }
  reply.warnings = [...warnings.keys()];
  warnings.clear();
  parentPort.postMessage(reply);
});
parentPort.postMessage({ ready: true });
