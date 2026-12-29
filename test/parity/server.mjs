// The scripted site behind the parity checks. The JVM talks to it over a real
// socket; for the VM the same handler is called directly.
import http from 'node:http';

export function site() {
  const counts = new Map();
  return ({ method, url, headers, body }) => {
    const { origin, pathname, searchParams: q } = new URL(url);
    const header = (name) => headers.filter(([k]) => k.toLowerCase() === name).map(([, v]) => v).join(', ');
    const text = (content, extra = [], status = 200) => ({
      status,
      headers: [['Content-Type', 'text/plain; charset=utf-8'], ...extra],
      body: Buffer.from(content),
    });
    if (pathname === '/redirect') return text('', [['Location', origin + q.get('to')]], 302);
    if (pathname === '/fail') return null;
    if (pathname.startsWith('/count/')) {
      const count = (counts.get(pathname) ?? 0) + 1;
      counts.set(pathname, count);
      const etag = q.get('etag') === 'changing' ? `v${count}` : q.get('etag');
      const extra = [['X-Count', String(count)]];
      if (q.has('cc')) extra.push(['Cache-Control', q.get('cc')]);
      if (q.has('vary')) extra.push(['Vary', q.get('vary')]);
      if (etag) extra.push(['ETag', `"${etag}"`]);
      if (etag && header('if-none-match') === `"${etag}"`) return { status: 304, headers: extra, body: Buffer.alloc(0) };
      return text(`#${count}`, extra, Number(q.get('status') ?? 200));
    }
    if (pathname === '/cookies') {
      return text(`cookie=${header('cookie')}`, q.has('set') ? [['Set-Cookie', q.get('set')]] : []);
    }
    if (pathname === '/auth') {
      return header('authorization') ? text(header('authorization')) : text('who?', [['WWW-Authenticate', 'Basic']], 401);
    }
    if (pathname === '/body') return text(`${method} ${header('content-type')} ${body.toString('latin1')}`);
    if (pathname === '/headers') return text('', [['X-Multi', 'a'], ['X-Multi', 'b'], ['X-One', 'c']]);
    if (pathname === '/gbk') {
      return { status: 200, headers: [['Content-Type', 'text/html; charset=gbk']], body: Buffer.from([0xd6, 0xd0]) };
    }
    if (pathname.startsWith('/html/')) return text('<a href="next">x</a>');
    return text(`${method} ${pathname}`);
  };
}

export function listen(handler) {
  const server = http.createServer(async (req, res) => {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const headers = [];
    for (let i = 0; i < req.rawHeaders.length; i += 2) headers.push([req.rawHeaders[i], req.rawHeaders[i + 1]]);
    const url = `http://${req.headers.host}${req.url}`;
    const reply = handler({ method: req.method, url, headers, body: Buffer.concat(chunks) });
    if (!reply) return req.socket.destroy();
    res.sendDate = false;
    res.writeHead(reply.status, reply.headers.flat());
    res.end(reply.body);
  });
  return new Promise((resolve) => {
    server.listen(0, '127.0.0.1', () => resolve(server));
  });
}

/** `http` for createDexvm: follows redirects itself, like Vesper. */
export function hostHttp(handler, onLine) {
  return (json) => {
    const request = JSON.parse(json);
    let { url, method } = request;
    let body = Buffer.from(request.bodyBase64 ?? '', 'base64');
    if (new URL(url).pathname === '/__line') {
      onLine(body.toString());
      return JSON.stringify({ status: 200, headers: [], bodyBase64: '' });
    }
    for (;;) {
      const reply = handler({ method, url, headers: request.headers, body });
      if (!reply) return JSON.stringify({ error: 'connection closed' });
      const location = reply.headers.find(([k]) => k === 'Location')?.[1];
      if (!location) {
        return JSON.stringify({
          status: reply.status,
          headers: reply.headers,
          bodyBase64: reply.body.toString('base64'),
          finalUrl: url,
        });
      }
      url = new URL(location, url).href;
      method = 'GET';
      body = Buffer.alloc(0);
    }
  };
}
