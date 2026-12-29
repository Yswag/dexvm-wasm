// `http` the way Vesper answers it: follows redirects, reports `finalUrl` and
// the last hop's headers with each Set-Cookie on its own, gives up after 15 s.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

let next = 0;

function curl(args, input) {
  return new Promise((resolve) => {
    const child = spawn('curl', args, { stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true });
    const out = [];
    const err = [];
    child.stdout.on('data', (chunk) => out.push(chunk));
    child.stderr.on('data', (chunk) => err.push(chunk));
    child.stdin.on('error', () => {});
    child.on('error', (error) => resolve({ code: -1, out: '', err: error.message }));
    child.on('close', (code) => resolve({ code, out: Buffer.concat(out).toString(), err: Buffer.concat(err).toString() }));
    child.stdin.end(input);
  });
}

/** One request; `work` is a scratch directory. */
export async function send({ url, method = 'GET', headers = [], bodyBase64 }, work, userAgent) {
  const id = path.join(work, `r${next++}`);
  const args = [
    '-sS', '-g', '--compressed', '--max-time', '15', '-L', '--max-redirs', '20',
    '-D', `${id}.h`, '-o', `${id}.b`, '-w', '%{http_code} %{url_effective}',
  ];
  if (method === 'HEAD') args.push('-I');
  else if (method !== 'GET' && method !== 'POST') args.push('-X', method);
  if (!headers.some(([k]) => k.toLowerCase() === 'user-agent')) args.push('-A', userAgent);
  const body = bodyBase64 === undefined ? undefined : Buffer.from(bodyBase64, 'base64');
  if (body || method === 'POST') args.push('--data-binary', '@-');
  if (!headers.some(([k]) => k.toLowerCase() === 'content-type') && (body || method === 'POST')) args.push('-H', 'Content-Type:');
  for (const [name, value] of headers) {
    // curl negotiates and decodes the encodings itself.
    if (/^(accept-encoding|content-length|host)$/i.test(name)) continue;
    args.push('-H', value === '' ? `${name};` : `${name}: ${value}`);
  }
  args.push('--', url);
  const started = performance.now();
  const { code, out, err } = await curl(args, body);
  const ms = Math.round(performance.now() - started);
  const read = (suffix) => {
    try {
      return fs.readFileSync(id + suffix);
    } catch {
      return Buffer.alloc(0);
    } finally {
      fs.rmSync(id + suffix, { force: true });
    }
  };
  const [head, content] = [read('.h').toString('latin1'), read('.b')];
  if (code !== 0) return { ms, reply: { error: err.trim().split('\n').pop() || `curl exited with ${code}` } };
  const split = out.indexOf(' ');
  const block = head.split(/\r?\n\r?\n/).filter((b) => b.startsWith('HTTP/')).pop() ?? '';
  const pairs = block.split(/\r?\n/).slice(1).filter((l) => l.includes(':')).map((line) => {
    const at = line.indexOf(':');
    return [line.slice(0, at).trim(), line.slice(at + 1).trim()];
  });
  return {
    ms,
    reply: {
      status: Number(out.slice(0, split)),
      headers: pairs.filter(([k]) => !/^(content-encoding|content-length|transfer-encoding)$/i.test(k)),
      bodyBase64: content.toString('base64'),
      finalUrl: out.slice(split + 1),
    },
  };
}
