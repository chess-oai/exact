// @exact/clipboard under the agent (LLP 1133.006 §9 stage 1 item 7, §7):
// the fixture app made outside the repo and driven on each host named. The
// implementation is its own substitute: each write is decoded, bounded and
// sanitized as in production, lands on the session's private pasteboard (in
// memory on the web), and shows in `state.extensions.clipboard`.
//
// usage: bun packages/clipboard/test/agent.mjs [web] [macos] [ios] [android] [--sim <name|udid>]
//   (android: ANDROID_SERIAL names the emulator; the fixture runs as the Canvas reader's APK)
import { basename, resolve } from 'node:path';
import { KINDS, checker, discard, makeFixture, root, run } from './fixture.mjs';

const argv = process.argv.slice(2), sim = argv.includes('--sim') ? argv[argv.indexOf('--sim') + 1] : process.env.EXACT_SIM;
const hosts = argv.filter((a, i) => ['web', 'macos', 'ios', 'android'].includes(a) && argv[i - 1] !== '--sim');
const { app } = makeFixture({ android: hosts.includes('android') }), env = { ...process.env, EXACT_IDENTITY: process.env.EXACT_IDENTITY ?? '-' };
Object.assign(process.env, { EXACT_APP_DIR: app, EXACT: root, HERMES_LEAN_SYS_OFFLINE: '1', ...(sim ? { EXACT_SIM: sim } : {}) });
const { open } = await import(resolve(root, 'scripts/agent.mjs'));
const { check, failed } = checker();

/** Each testId's text in the tree. */
const texts = async (s) => {
  const { nodes } = await s.tree(), byId = new Map(nodes.map((n) => [n.id, n]));
  const text = (n) => n.props?.text ?? n.children.map((c) => text(byId.get(c))).join('');
  return Object.fromEntries(nodes.filter((n) => n.props?.testId).map((n) => [n.props.testId, text(n)]));
};
/** What a `lastWrite` must hold of `want`: its types, text and image size. */
const holds = (got, want) => JSON.stringify(got?.types) === JSON.stringify(want.types) && (want.text === undefined || got?.text === want.text)
  && (!want.image || (got?.image?.width === want.image.width && got?.image?.height === want.image.height && /^[0-9a-f]{64}$/.test(got?.image?.sha256 ?? '')));

for (const host of hosts.length ? hosts : ['web']) {
  if (host === 'web') run('bun', ['exact.mjs', 'web-build'], app, env);
  if (host === 'macos') run('bun', ['exact.mjs', 'mac'], app, env);
  if (host === 'ios') run('bun', ['exact.mjs', 'ios', ...(sim ? ['--sim', sim] : [])], app, env);
  if (host === 'android') {
    if (!process.env.ANDROID_SERIAL) throw new Error('Set ANDROID_SERIAL to the emulator to drive');
    run('bun', [resolve(root, 'scripts/agent-android.mjs'), 'build', basename(app), '--apk'], root, { ...env, EXACT_APP_DIR: app });
    process.env.EXACT_ANDROID_READER = '1';
  }
  const s = await open({ host, app: basename(app), storage: `clipboard-${process.pid}` });
  try {
    await s.clock('data');
    const supports = (await texts(s)).supports;
    const declared = 'image/png=true text/plain=true text/html=true image/svg+xml=false';
    check(host, 'ClipboardItem.supports answers from the declaration', supports === declared, supports);
    const { mount: denied, probe } = await texts(s);
    check(host, 'mount cannot read', denied === 'NotAllowedError: clipboard.readText: NotAllowedError: person-required', denied);
    check(host, 'probe on mount', host === 'web'
      ? probe === 'NotSupportedError | NotSupportedError | NotSupportedError'
      : probe === 'false | false | string', probe);
    let writes = 0, sha = {};
    for (const [kind, answer, landed] of KINDS) {
      await s.tap(kind);
      for (let i = 0; i < 4; i++) await s.clock('data');
      const got = (await texts(s)).wrote;
      check(host, `${kind}: answers ${answer}`, got === answer, got);
      const own = (await s.state()).extensions?.clipboard?.implementation ?? {};
      if (landed) writes++;
      check(host, `${kind}: ${landed ? 'lands' : 'leaves the clipboard as it was'}`, (own.writes ?? 0) === writes && (!landed || holds(own.lastWrite, landed)), JSON.stringify(own));
      if ((kind === 'html' || kind === 'html-only') && landed) {
        for (const id of ['paste', 'open-url']) {
          await s.tap(id);
          await s.clock('data');
          const result = (await texts(s)).wrote;
          check(host, `${kind}: ${id} reads only plain text`, result === (kind === 'html' ? 'Plain fallback' : ''), result);
        }
      }
      if (kind === 'both') {
        if (landed) for (const [id, expected] of [['paste', 'https://example.com/red.png | png 137 80'], ['paste-image', 'png 137 80'], ['open-url', 'https://example.com/red.png'], ['read-pair', 'https://example.com/red.png | https://example.com/red.png']]) {
          await s.tap(id);
          await s.clock('data');
          const seen = (await texts(s)).wrote;
          check(host, id, seen === expected, seen);
        }
        await s.tap('contract-copy');
        await s.tap('open-url');
        await s.clock('data');
        const copied = (await texts(s)).wrote;
        check(host, 'Contract copy and the package share the private board', copied === 'Contract copy', copied);
        const called = await s.op({ op: 'call', tool: 'readClipboard', args: '{}', door: 'agent' });
        await s.clock('data');
        const denied = (await texts(s)).wrote;
        check(host, 'tool cannot read after a press', denied === 'NotAllowedError: clipboard.readText: NotAllowedError: person-required', JSON.stringify({ called, denied }));
      }
      if (landed?.image) sha[kind] = own.lastWrite?.image?.sha256;
    }
    if (host === 'android') {
      // Promised HTML & PNG land cleanly, and ungranted paths never supersede a pending promised write (expo/exact#1588).
      for (const [kind, answer, landed] of [
        ['promised-html', 'ok promised-html', { types: ['text/plain', 'text/html'], text: 'Promised fallback' }],
        ['promised-png', 'ok promised-png', { types: ['text/plain', 'image/png'], text: 'promised-png', image: { width: 8, height: 8 } }],
        ['promised-ungranted-after', 'A ok | NotAllowedError: clipboard.write: NotAllowedError', { types: ['text/plain'], text: 'A-after-ungranted' }],
      ]) {
        await s.type('custom', kind);
        await s.tap('custom-copy');
        await s.clock('+50');
        for (let i = 0; i < 4; i++) await s.clock('data');
        const got = (await texts(s)).wrote;
        check(host, `${kind}: answers ${answer}`, got === answer, got);
        const own = (await s.state()).extensions?.clipboard?.implementation ?? {};
        writes++;
        check(host, `${kind}: lands`, (own.writes ?? 0) === writes && holds(own.lastWrite, landed), JSON.stringify(own));
      }
      // A never-settling promised write is untouched by a refused tool write, and immediately aborts when copyText runs.
      await s.type('custom', 'promise-never');
      await s.tap('custom-copy');
      await s.clock('data');
      await s.op({ op: 'call', tool: 'writeClipboard', args: '{}', door: 'agent' });
      await s.clock('data');
      const beforeCopy = (await texts(s)).wrote;
      check(host, 'promise-never: refused tool write does not supersede awaiting promise', beforeCopy !== 'AbortError: clipboard.write: a later call superseded it', beforeCopy);
      await s.tap('contract-copy');
      for (let i = 0; i < 4; i++) await s.clock('data');
      const aborted = (await texts(s)).wrote;
      check(host, 'promise-never: copyText immediately aborts awaiting promise', aborted === 'AbortError: clipboard.write: a later call superseded it', aborted);
      await s.tap('open-url');
      await s.clock('data');
      const copied = (await texts(s)).wrote;
      check(host, 'promise-never: copyText stays on clipboard', copied === 'Contract copy', copied);
    }
    // The sanitized PNG of the red file and of its bytes are the same; the APNG's frame 0 (green) differs from both.
    check(host, 'a path and bytes of one PNG write the same sanitized image', sha.png && sha.png === sha['png-bytes'] && sha.png === sha.both, JSON.stringify(sha));
    check(host, 'the APNG writes frame 0, not its default image', sha.apng && sha.apng !== sha.png, JSON.stringify(sha));
    await s.tap('expiry');
    await s.clock('data');
    const written = (await texts(s)).wrote;
    check(host, 'a write with a deadline succeeds', written === 'ok expiry', written);
    await s.tap('open-url');
    await s.clock('data');
    const remaining = (await texts(s)).wrote;
    check(host, 'an elapsed deadline expires an iOS copy', remaining === (host === 'ios' ? '' : 'ephemeral note'), remaining);
    const logs = (await s.logs?.()) ?? '';
    const wrote = /clipboard: wrote image\/png 8×8/;
    const refusedLine = /clipboard: write refused: DataError/;
    if (logs) check(host, 'the journal names each write and refusal', wrote.test(JSON.stringify(logs)) && refusedLine.test(JSON.stringify(logs)), String(JSON.stringify(logs)).slice(-600));
  } finally {
    await s.close();
  }
}
discard(app);
console.log(failed() ? `${failed()} failed` : 'all passed');
process.exit(failed() ? 1 : 0);
