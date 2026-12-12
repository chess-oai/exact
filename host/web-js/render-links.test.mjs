import { expect, test } from 'bun:test';
import { createDocument } from './dom.js';
import { renderer } from './render.mjs';

// A page rendered ahead of time has a placeholder base (`render.invalid`, render.mjs); a Markdown link to an app path
// was written resolved against it, and a click on the page as served went there. It is written as authored.
test('a Markdown link to an app path is written as authored on a rendered page', async () => {
  const document = createDocument();
  Object.assign(document, { baseURI: 'http://render.invalid/' });
  const saved = globalThis.document;
  globalThis.document = document;
  try {
    const { renderMarkup } = await import('../web/navigation/markup.js');
    const el = document.createElement('div');
    renderMarkup(el, JSON.stringify([['the other page', 1, 0, 8, '/other'], [' and ', 1, 0, 0, ''], ['out', 1, 0, 8, 'https://example.com/a'], ['bad', 1, 0, 8, 'javascript:alert(1)']]));
    const links = el.childNodes.filter((n) => n.localName === 'a').map((a) => [a.getAttribute('href'), a.getAttribute('target')]);
    expect(links).toEqual([['/other', null], ['https://example.com/a', '_blank']]);
  } finally { globalThis.document = saved; }
});

test('a render resolves relative fetches against the first effective shell base', async () => {
  const hits = [];
  const api = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    hits.push(path);
    return new Response(path);
  } });
  const server = `globalThis.__start = async () => ({
    path: await (await fetch('data.json', { credentials: 'omit' })).text(),
    credentialed: await fetch('private.json').then(() => false, error => error.renderDeferred),
  });`;
  try {
    for (const [head, expected] of [
      ['', '/guides/data.json'],
      ['<base href="/">', '/data.json'],
      ['<base href="/guides&#47;">', '/guides/data.json'],
      ['<base href="/guides&sol;release&#x2f">', '/guides/release/data.json'],
      ["<svg><base href='/svg/'></base></svg><math><base href='/math/'/></math><base href='/right&#47;'>", '/right/data.json'],
      ["<!-- <base href='/ignored/'> --><template><base href='/ignored/'></template><base target='_blank'><BASE HREF = ../release/><base href=/ignored/>", '/release/data.json'],
    ]) {
      const shell = `<!doctype html><html>${head}<title>Site</title>\n<meta name="viewport" content="width=device-width">\n<style></style><div id="exact-root"></div><script type="module" data-entry src="./app.js"></script>`;
      const render = renderer('', { buildOrigin: api.url.origin, read(path) {
        if (path === 'shell.html') return Buffer.from(shell);
        if (path === '.gen/server.js') return Buffer.from(server);
        if (path === '.gen/page-style.json') return Buffer.from('[]');
        throw Object.assign(new Error(path), { code: 'ENOENT' });
      } });
      const page = await render.begin('/guides/one');
      try {
        expect(page.path).toBe(expected);
        expect(page.credentialed).toBe(true);
      } finally { page.dispose(); }
    }
    expect(hits).toEqual(['/guides/data.json', '/data.json', '/guides/data.json', '/guides/release/data.json', '/right/data.json', '/release/data.json']);
  } finally { api.stop(true); }
});

test('a render sends an anonymous public POST and exposes its response', async () => {
  const requests = [];
  const api = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(request) {
    requests.push([request.method, await request.text(), request.headers.get('cookie')]);
    return new Response('public result');
  } });
  const shell = '<!doctype html><html><title>Site</title>\n<meta name="viewport" content="width=device-width">\n<style></style><div id="exact-root"></div><script type="module" data-entry src="./app.js"></script>';
  const server = `globalThis.__start = async () => ({ value: await (await fetch('/graphql', {
    method: 'POST', credentials: 'omit', body: 'query',
  })).text() });`;
  const render = renderer('', { buildOrigin: api.url.origin, read(path) {
    if (path === 'shell.html') return Buffer.from(shell);
    if (path === '.gen/server.js') return Buffer.from(server);
    if (path === '.gen/page-style.json') return Buffer.from('[]');
    throw Object.assign(new Error(path), { code: 'ENOENT' });
  } });
  try {
    const page = await render.begin('/');
    try {
      expect(page.value).toBe('public result');
      expect(requests).toEqual([['POST', 'query', null]]);
    } finally { page.dispose(); }
  } finally { api.stop(true); }
});
