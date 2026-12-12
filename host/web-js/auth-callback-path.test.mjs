// app.json's `host.web.authCallback`: the JS web build writes the sign-in callback page and its script at the path,
// names the path in routes.json, and serve answers both there as it answers Exact's own; a route at the path is refused.
import { test, expect } from 'bun:test';
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { createServer } from 'node:http';
import { serveBuildTree, serveStatic } from '../web/serve.mjs';
import { publishRoot } from '../../scripts/deploy.mjs';
import { DirectoryOrigin } from '../../scripts/origin.mjs';
import { sitePages } from './render.mjs';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

const root = resolve(import.meta.dir, '../..');
const save = (dir, name, text) => writeFileSync(resolve(dir, name), text);
const manifest = web => ({ name: 'Signed', app: { id: 'test.signed', name: 'Signed', origin: 'https://app.example' }, host: { web } });
const source = 'routes nav\n  home "/" render=build\n\ncomponent App\n  view\n    text "home"\n';
const grants = path => `export const grants = 'auth.session https://login.example.com\\nauth.callback https://app.example${path}';\nexport const answer = () => { throw new Error("no sources"); };\n`;
async function build(dir) {
  const child = Bun.spawn([process.execPath, 'host/web-js/build.mjs', dir, '--out', resolve(dir, 'dist'), '--render', 'js'], { cwd: root, stdout: 'pipe', stderr: 'pipe' });
  const [status, out, err] = await Promise.all([child.exited, new Response(child.stdout).text(), new Response(child.stderr).text()]);
  return { status, output: out + err };
}
async function serving(dist, run, handler = (req, res) => serveBuildTree(dist, req, res, { pages: sitePages(dist) })) {
  const server = createServer(handler);
  await new Promise(ok => server.listen(0, '127.0.0.1', ok));
  try { await run(`http://127.0.0.1:${server.address().port}`); }
  finally { server.closeAllConnections(); await new Promise(ok => server.close(ok)); }
}

test('the callback page and its script land at host.web.authCallback and are served there with no referrer and no store', async () => {
  const dir = mkdtempSync(resolve(root, 'target/auth-callback-path-'));
  try {
    save(dir, 'app.json', JSON.stringify(manifest({ authCallback: '/oauth/return' }))); save(dir, 'app.contract', source); save(dir, 'app.ts', grants('/oauth/return'));
    const made = await build(dir);
    expect(made.status, made.output).toBe(0);
    const dist = resolve(dir, 'dist');
    expect(readFileSync(resolve(dist, 'oauth/return'), 'utf8')).toContain('<script src="./return.js">');
    expect(readFileSync(resolve(dist, 'oauth/return.js'), 'utf8')).toContain("type: 'exact-auth'");
    // Only the client metadata, which names the moved page, stays under Exact's path.
    expect(readdirSync(resolve(dist, '.exact/auth'))).toEqual(['client-metadata.web.json']);
    expect(JSON.parse(readFileSync(resolve(dist, '.exact/auth/client-metadata.web.json'), 'utf8')).redirect_uris).toEqual(['https://app.example/oauth/return']);
    expect(JSON.parse(readFileSync(resolve(dist, 'routes.json'), 'utf8')).authCallback).toBe('/oauth/return');
    expect(readFileSync(resolve(dist, '.gen/ts-data.js'), 'utf8')).toContain('authCall, "/oauth/return");');
    const answersTheCallback = async origin => {
      for (const [path, type] of [['/oauth/return', 'text/html'], ['/oauth/return.js', 'text/javascript']]) {
        const r = await fetch(origin + path + '?code=c&state=s', { headers: { accept: 'text/html' } });
        expect(r.status, path).toBe(200);
        expect(r.headers.get('content-type'), path).toStartWith(type);
        expect(r.headers.get('cache-control'), path).toBe('no-store');
        expect(r.headers.get('referrer-policy'), path).toBe('no-referrer');
      }
    };
    await serving(dist, answersTheCallback);
    // Another spelling of the page's path resolves to its file, which went out as a download with no Referrer-Policy.
    await serving(dist, async origin => {
      for (const path of ['/oauth//return', '/oauth/return/', '/oauth//return.js']) {
        const r = await fetch(origin + path, { headers: { accept: 'text/html' } });
        expect(r.status, path).toBe(200);
        expect(r.headers.get('content-type'), path).toStartWith(path.endsWith('.js') ? 'text/javascript' : 'text/html');
        expect(r.headers.get('referrer-policy'), path).toBe('no-referrer');
      }
    });
    // A published release (`exact serve --origin`) is served by serveStatic, which sent the moved page as
    // application/octet-stream with no-cache and no Referrer-Policy.
    const published = resolve(dir, 'origin');
    await publishRoot({ origin: new DirectoryOrigin(published), row: {}, web: dist });
    await serving(published, answersTheCallback, (req, res) => serveStatic(published, req, res));
    // With no client metadata to write, the build leaves no empty .exact/auth behind.
    save(dir, 'app.json', JSON.stringify({ ...manifest({ authCallback: '/oauth/return' }), app: { id: 'test.signed', name: 'Signed' } }));
    const bare = await build(dir);
    expect(bare.status, bare.output).toBe(0);
    expect(existsSync(resolve(dist, '.exact/auth'))).toBe(false);
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 120000);

test("without host.web.authCallback the page stays at Exact's path and routes.json names none", async () => {
  const dir = mkdtempSync(resolve(root, 'target/auth-callback-path-'));
  try {
    save(dir, 'app.json', JSON.stringify(manifest({}))); save(dir, 'app.contract', source); save(dir, 'app.ts', grants('/.exact/auth/callback'));
    const made = await build(dir);
    expect(made.status, made.output).toBe(0);
    const dist = resolve(dir, 'dist');
    expect(readFileSync(resolve(dist, '.exact/auth/callback'))).toEqual(readFileSync(resolve(root, 'host/web/auth-callback.html')));
    expect(existsSync(resolve(dist, '.exact/auth/callback.js'))).toBe(true);
    expect(JSON.parse(readFileSync(resolve(dist, 'routes.json'), 'utf8'))).not.toHaveProperty('authCallback');
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 120000);

// A routes.json the schema would refuse (hand-edited, or another build's) named any file the callback page.
test("a routes.json authCallback the schema refuses leaves the callback at Exact's path", async () => {
  const dist = mkdtempSync(resolve(root, 'target/auth-callback-path-'));
  try {
    save(dist, '.exact-build.json', JSON.stringify({ target: 'js' }));
    save(dist, 'index.html', '<!doctype html>');
    save(dist, 'robots.txt', 'User-agent: *\n');
    for (const bad of ['/robots.txt', 'robots', '/assets', '/__dev/inspect']) {
      save(dist, 'routes.json', JSON.stringify({ routes: [], files: {}, authCallback: bad }));
      await serving(dist, async origin => {
        const r = await fetch(origin + '/robots.txt');
        expect(r.status, bad).toBe(200);
        expect(r.headers.get('content-type'), bad).toStartWith('text/plain');
        expect(r.headers.get('referrer-policy'), bad).toBeNull();
      });
    }
  } finally { rmSync(dist, { recursive: true, force: true }); }
});

test('a callback path an app route matches, or one that is no plain path, is refused', async () => {
  const dir = mkdtempSync(resolve(root, 'target/auth-callback-path-'));
  try {
    save(dir, 'app.ts', grants('/oauth/return'));
    save(dir, 'app.json', JSON.stringify(manifest({ authCallback: '/oauth/return' })));
    save(dir, 'app.contract', source.replace('  home "/" render=build\n', '  home "/" render=build\n  oauth "/oauth/:step"\n'));
    const routed = await build(dir);
    expect(routed.status).not.toBe(0);
    expect(routed.output).toContain('host.web.authCallback: route oauth ("/oauth/:step") matches /oauth/return');
    // A route under the path needs its file to be a directory: the build wrote the page, then failed with EEXIST.
    save(dir, 'app.json', JSON.stringify(manifest({ authCallback: '/oauth' })));
    save(dir, 'app.contract', source.replace('  home "/" render=build\n', '  home "/" render=build\n  login "/oauth/login" render=build\n'));
    const under = await build(dir);
    expect(under.status).not.toBe(0);
    expect(under.output).toContain('host.web.authCallback: route login ("/oauth/login") lies under /oauth');
    save(dir, 'app.contract', source);
    // A path under a file the build writes failed with ENOTDIR.
    save(dir, 'app.json', JSON.stringify(manifest({ authCallback: '/index.html/return' })));
    const file = await build(dir);
    expect(file.status).not.toBe(0);
    expect(file.output).toContain("host.web.authCallback: the build writes /index.html, so the sign-in callback page's /index.html/return cannot be written");
    // A file extension types and caches the page by its name, and Exact's own trees are cached or hidden as theirs.
    for (const path of ['oauth/callback', '/oauth/return/', '/oauth/return?x=1', '/oauth/../callback', '/oauth//callback', '/oauth/return.html', '/oauth/return.js',
      '/assets/return', '/deck/return', '/.exact/auth/callback', '/.exact/return', '/assets', '/deck', '/.exact', '/__dev/open', '/__dev/inspect', '/__exact/trace',
      // A case-insensitive volume writes these into Exact's trees.
      '/Assets/return', '/DECK/return', '/.Exact/return', '/__Dev/open', '/__Exact/trace']) {
      save(dir, 'app.json', JSON.stringify(manifest({ authCallback: path })));
      const made = await build(dir);
      expect(made.status, path).not.toBe(0);
      expect(made.output, path).toContain('host.web.authCallback');
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 120000);
