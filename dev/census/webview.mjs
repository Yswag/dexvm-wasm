// The `webview` operations of the README on Playwright's WebKit.
import path from 'node:path';
import { createRequire } from 'node:module';

/** Playwright from this repo's node_modules, or from $PLAYWRIGHT_DIR. */
export async function launchWebKit() {
  for (const dir of [process.env.PLAYWRIGHT_DIR, process.cwd()].filter(Boolean)) {
    try {
      const { webkit } = createRequire(path.join(path.resolve(dir), 'package.json'))('playwright');
      return await webkit.launch();
    } catch (error) {
      if (process.env.PLAYWRIGHT_DIR === dir) console.error(`WebKit is not available: ${error.message.split('\n')[0]}`);
    }
  }
  return null;
}

const toPlaywright = (c) => ({
  name: c.name,
  value: c.value,
  domain: c.hostOnly ? c.domain : `.${c.domain.replace(/^\./, '')}`,
  path: c.path || '/',
  secure: !!c.secure,
  httpOnly: !!c.httpOnly,
  expires: c.expires ?? -1,
});
const fromPlaywright = (c) => ({
  name: c.name,
  value: c.value,
  domain: c.domain.replace(/^\./, ''),
  hostOnly: !c.domain.startsWith('.'),
  path: c.path,
  secure: c.secure,
  httpOnly: c.httpOnly,
  expires: c.expires > 0 ? Math.floor(c.expires) : null,
});
const cookieKey = (c) => `${c.name};${c.domain.replace(/^\./, '')};${c.path}`;

/** Every page one VM opens. */
export function webViews(browser) {
  const views = new Map();
  let nextId = 0;

  async function applyCookies(view, cookies = []) {
    for (const cookie of cookies) {
      if (cookie.expires === 0) {
        await view.context.clearCookies({ name: cookie.name, domain: toPlaywright(cookie).domain }).catch(() => {});
      } else {
        await view.context.addCookies([toPlaywright(cookie)]).catch(() => {});
      }
    }
    if (cookies.length) view.known = await snapshot(view);
  }
  async function snapshot(view) {
    const cookies = await view.context.cookies().catch(() => []);
    return new Map(cookies.map((c) => [cookieKey(c), c]));
  }
  /** What the page changed since the last look. */
  async function cookieEvents(view) {
    const now = await snapshot(view);
    const changed = [...now].filter(([k, c]) => view.known.get(k)?.value !== c.value).map(([, c]) => fromPlaywright(c));
    const gone = [...view.known].filter(([k]) => !now.has(k)).map(([, c]) => ({ ...fromPlaywright(c), value: '', expires: 0 }));
    view.known = now;
    const cookies = [...changed, ...gone];
    return cookies.length ? [{ type: 'cookies', cookies }] : [];
  }

  const ops = {
    async create({ userAgent, blockImages, intercept, cookies }) {
      const context = await browser.newContext({ ignoreHTTPSErrors: true, ...(userAgent ? { userAgent } : {}) });
      const page = await context.newPage();
      const view = { context, page, events: [], wake: null, requests: new Map(), nextRequest: 0, known: new Map(), html: null };
      const push = (event) => {
        view.events.push(event);
        view.wake?.();
      };
      view.push = push;
      const main = (request) => request.isNavigationRequest() && request.frame() === page.mainFrame();
      page.on('request', (request) => {
        if (main(request) && !request.redirectedFrom()) push({ type: 'pageStarted', url: request.url() });
      });
      page.on('load', () => push({ type: 'pageFinished', url: page.url() }));
      page.on('requestfailed', (request) => {
        // A navigation that replaces another is not an error.
        const message = request.failure()?.errorText ?? 'failed';
        if (/cancel/i.test(message)) return;
        push({ type: 'error', url: request.url(), code: -1, message, isForMainFrame: main(request) });
      });
      page.on('crash', () => push({ type: 'gone', didCrash: true }));
      await context.route('**/*', async (route, request) => {
        if (view.html && main(request)) {
          const body = view.html;
          view.html = null;
          return route.fulfill({ status: 200, contentType: 'text/html; charset=utf-8', body });
        }
        if (blockImages && request.resourceType() === 'image') return route.abort();
        if (!intercept) return route.continue();
        // Playwright turns the page's cache off while it routes requests, which
        // shows up as these two headers. A real WebView does not send them.
        const headers = Object.entries(await request.allHeaders().catch(() => request.headers()))
          .filter(([name, value]) => !(/^(cache-control|pragma)$/i.test(name) && value === 'no-cache'));
        const requestId = ++view.nextRequest;
        view.requests.set(requestId, route);
        push({
          type: 'request',
          requestId,
          url: request.url(),
          method: request.method(),
          headers,
          isForMainFrame: main(request),
        });
      });
      const id = ++nextId;
      views.set(id, view);
      await applyCookies(view, cookies);
      return { id };
    },
    async load(view, { url, headers, baseUrl, html, cookies }) {
      await applyCookies(view, cookies);
      if (html !== undefined) view.html = html;
      await view.context.setExtraHTTPHeaders(Object.fromEntries(headers ?? []));
      view.page.goto(url ?? baseUrl, { timeout: 60_000 }).catch(() => {});
      return {};
    },
    async eval(view, { callId, script, cookies }) {
      await applyCookies(view, cookies);
      view.page
        .evaluate(`JSON.stringify((0, eval)(${JSON.stringify(script)})) ?? 'null'`)
        .catch(() => 'null')
        .then((json) => view.push({ type: 'evalResult', callId, json }));
      return {};
    },
    async wait(view, { timeoutMs }) {
      if (!view.events.length) {
        await new Promise((resolve) => {
          const timer = setTimeout(resolve, Math.min(timeoutMs, 5000));
          view.wake = () => {
            clearTimeout(timer);
            resolve();
          };
        });
        view.wake = null;
      }
      return { events: [...(await cookieEvents(view)), ...view.events.splice(0)] };
    },
    async reply(view, { requestId, response, cookies }) {
      await applyCookies(view, cookies);
      const route = view.requests.get(requestId);
      view.requests.delete(requestId);
      if (!route) return {};
      if (!response) await route.continue().catch(() => {});
      else if (response.bodyBase64 === null) await route.abort().catch(() => {});
      else {
        const headers = {};
        for (const [name, value] of response.headers ?? []) {
          const key = name.toLowerCase();
          headers[key] = key in headers ? `${headers[key]}\n${value}` : value;
        }
        if (response.mimeType && !headers['content-type']) {
          headers['content-type'] = response.mimeType + (response.encoding ? `; charset=${response.encoding}` : '');
        }
        await route
          .fulfill({ status: response.status, headers, body: Buffer.from(response.bodyBase64, 'base64') })
          .catch(() => {});
      }
      return {};
    },
    async destroy(view, { id }) {
      views.delete(id);
      await view.context.close().catch(() => {});
      return {};
    },
  };

  return {
    async call(json) {
      const request = JSON.parse(json);
      if (request.op === 'create') return ops.create(request);
      const view = views.get(request.id);
      if (!view) return { error: `no page ${request.id}` };
      return ops[request.op](view, request);
    },
    async close() {
      await Promise.all([...views.values()].map((view) => view.context.close().catch(() => {})));
      views.clear();
    },
  };
}
