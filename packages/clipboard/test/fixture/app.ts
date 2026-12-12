import type { Answer, Sources } from './app.contract.d.ts';
import { changeCount, has, read, readText, write, writeText, ClipboardItem } from '@exact/clipboard';

// The suite writes the id `exact new` gave the app.
export const appId = '__APP_ID__';
export const grants = 'clipboard.read\nclipboard.probe\nfs.read app:/tmp\nfs.write app:/tmp/copy';

// An 8×8 red PNG carrying a `tEXt` chunk the sanitized write drops; an APNG whose default image (red) is not
// part of its animation, frame 0 green and frame 1 blue; a PNG whose header declares 9000×9000 pixels; and the
// 33 bytes of a header that declares 2³²−1 × 2³²−1, past the PNG specification's 2³¹−1.
const RED = 'iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAAKHRFWHRDb21tZW50AG1ldGFkYXRhIGEgc2FuaXRpemVkIHdyaXRlIGRyb3BzdXr2SAAAABFJREFUeNpj+M/AgBUxDC0JACj/P8HOd8hPAAAAAElFTkSuQmCC';
const APNG = 'iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAACGFjVEwAAAACAAAAAPONk3AAAAARSURBVHjaY/jPwIAVMQwtCQAo/z/BznfITwAAABpmY1RMAAAAAAAAAAgAAAAIAAAAAAAAAAAAAQAKAADyTrpiAAAAFGZkQVQAAAABeNpjYPjPgB0NLQkA6TA/wSwJCQUAAAAaZmNUTAAAAAIAAAAIAAAACAAAAAAAAAAAAAEACgAAH9hpiwAAABRmZEFUAAAAA3jaY2Bg+I8DDSkJAKlwP8EZfwA/AAAAAElFTkSuQmCC';
const HUGE_HEADER = 'iVBORw0KGgoAAAANSUhEUv//////////CAIAAABdlLlp';
const BIG = 'iVBORw0KGgoAAAANSUhEUgAAIygAACMoCAIAAADit+XtAAAAC0lEQVR4nGNggAEAAAoAAX+AdF4AAAAASUVORK5CYII=';

// Android's bound on one clipboard item's strings (expo/exact#1588): each string weighs the larger of its UTF-8 bytes
// and two bytes for each UTF-16 unit.
const BOUND = 256 * 1024;
const weight = (s: string) => Math.max(new TextEncoder().encode(s).length, 2 * s.length);
/** `unit` repeated, then ASCII, to weigh at most `target`, or one step past it when `over`. */
const fill = (unit: string, target: number, over: boolean) => {
  let s = unit.repeat(Math.floor(target / weight(unit)));
  while (weight(s + 'a') <= target) s += 'a';
  return over ? s + 'a' : s;
};
const sleep = (ms: number) => new Promise<void>(r => setTimeout(r, ms));

const bytes = (b64: string) => Uint8Array.from(atob(b64), c => c.charCodeAt(0));
const said = (e: unknown) => { const x = e as { name?: string; message?: string }; return `${x.name}: ${x.message}`; };

const sources: Sources = {
  pasteText: async () => ({ text: await readText() }),
  readOnMount: async () => {
    try { await readText(); return { text: 'read on mount' }; } catch (e) { return { text: said(e) }; }
  },
  probeOnMount: async () => {
    const answers = await Promise.allSettled([has('image/png'), has('text/plain'), changeCount()]);
    return { text: answers.map((r, i) => r.status === 'rejected' ? r.reason.name : i === 2 ? typeof r.value : String(r.value)).join(' | ') };
  },
  supports: async () => ({ text: ['image/png', 'text/plain', 'text/html', 'image/svg+xml'].map(t => `${t}=${ClipboardItem.supports(t)}`).join(' ') }),
  copy: async ([kind], _store, storage, native) => {
    const file = async (name: string, b64: string) => { const path = `app:/tmp/copy/${name}`; await storage.fs.mkdir('app:/tmp/copy').catch(() => {}); await storage.fs.writeFile(path, bytes(b64)); return path; };
    try {
      switch (kind) {
        case 'pair': {
          const [items, text] = await Promise.all([read(), readText()]);
          return { text: [await items[0].getType('text/plain'), text].join(' | ') };
        }
        case 'readText': return { text: await readText() };
        // The device's own clip, read by the fixture's Kotlin module (android-device.mjs): its HTML, which `read()`
        // does not return, and its raw Files provider image URI and pixels.
        case 'android-html': {
          if (!native?.available) throw new Error('the Android clipboard receiver is unavailable');
          return await native.later({ representation: 'text/html' }) as { text: string };
        }
        case 'android-image': {
          if (!native?.available) throw new Error('the Android clipboard receiver is unavailable');
          return await native.later({ representation: 'image/png' }) as { text: string };
        }
        case 'has-image': return { text: String(await has('image/png')) };
        case 'has-text': return { text: String(await has('text/plain')) };
        case 'token': return { text: await changeCount() };
        case 'read':
        case 'read-image': {
          const items = await (kind === 'read-image' ? read({ types: ['image/png'] }) : read());
          const parts = [];
          for (const item of items) {
            for (const type of item.types) {
              const value = await item.getType(type);
              if (type === 'image/png') {
                const bytes = new Uint8Array(await storage.fs.readFile(value));
                parts.push(`png ${bytes[0]} ${bytes[1]}`);
              } else parts.push(value);
            }
          }
          return { text: parts.sort().join(' | ') };
        }
        case 'png': await write([new ClipboardItem({ 'image/png': await file('red.png', RED) })]); break;
        case 'png-bytes': await write([new ClipboardItem({ 'image/png': bytes(RED) })]); break;
        case 'apng': await write([new ClipboardItem({ 'image/png': await file('anim.png', APNG) })]); break;
        case 'html-only': await write([new ClipboardItem({ 'text/html': '<html><body hidden><b>private draft</b></body></html>' })]); break;
        case 'html': await write([new ClipboardItem({
          'text/html': '<p><b onclick="void 0">Résumé</b> <a href="javascript:void(0)">note</a><script type="application/json">discard</script></p>',
          'text/plain': 'Plain fallback',
        })]); break;
        case 'later': await sleep(4000); await writeText('written after Home'); break;
        case 'expiry':
          // January 2000 in milliseconds would be in the future if read as seconds.
          await write([new ClipboardItem({ 'text/plain': 'ephemeral note' })], { apple: { localOnly: true, expirationDate: Date.UTC(2000, 0, 1) } });
          break;
        case 'text': await writeText('Copied from the fixture'); break;
        case 'both': await write([new ClipboardItem({ 'image/png': await file('red.png', RED), 'text/plain': 'https://example.com/red.png' })]); break;
        case 'bad': await write([new ClipboardItem({ 'image/png': new TextEncoder().encode('not a png') })]); break;
        case 'large': await write([new ClipboardItem({ 'image/png': await file('big.png', BIG) })]); break;
        case 'big-bytes': await write([new ClipboardItem({ 'image/png': new Uint8Array(2 * 1024 * 1024 + 1) })]); break;
        case 'overflow': await write([new ClipboardItem({ 'image/png': bytes(HUGE_HEADER) })]); break;
        case 'long-text': await write([new ClipboardItem({ 'text/plain': 'x'.repeat(1024 * 1024 + 1) })]); break;
        case 'empty': await write([]); break;
        case 'two': await write([new ClipboardItem({ 'text/plain': 'a' }), new ClipboardItem({ 'text/plain': 'b' })]); break;
        case 'jpeg': await write([new ClipboardItem({ 'image/jpeg': bytes(RED) })]); break;
        case 'nested': return { text: (() => { try { new ClipboardItem({}); return 'constructed'; } catch (e) { return said(e); } })() };
        case 'race': {
          // A's data resolves after B is written: B is what the clipboard holds, and A is superseded (D2).
          let late: (v: string) => void = () => {};
          const a = write([new ClipboardItem({ 'text/plain': new Promise<string>(r => { late = r; }) })]).then(() => 'A ok', said);
          const b = write([new ClipboardItem({ 'text/plain': 'B' })]).then(() => 'B ok', said);
          const second = await b;
          late('A');
          return { text: `${await a} | ${second}` };
        }
        case 'promise-never': await write([new ClipboardItem({ 'text/plain': new Promise<string>(() => {}) })]); break;
        case 'promised-html':
          await write([new ClipboardItem({
            'text/plain': Promise.resolve('Promised fallback'),
            'text/html': sleep(10).then(() => '<b>Promised HTML</b>'),
          })]);
          break;
        case 'promised-png': {
          const p = await file('red.png', RED);
          await write([new ClipboardItem({
            'image/png': sleep(10).then(() => p),
            'text/plain': Promise.resolve('promised-png'),
          })]);
          break;
        }
        case 'promised-ungranted-after': {
          let late: (v: string) => void = () => {};
          const a = write([new ClipboardItem({ 'text/plain': new Promise<string>(r => { late = r; }) })]).then(() => 'A ok', said);
          const denied = await write([new ClipboardItem({ 'image/png': 'app:/elsewhere/red.png' })]).then(() => 'denied ok', said);
          late('A-after-ungranted');
          return { text: `${await a} | ${denied}` };
        }
        case 'png-ungranted': await write([new ClipboardItem({ 'image/png': 'app:/elsewhere/red.png' })]); break;
        case 'refused-first': {
          // A write refused before it is sent supersedes nothing: A, still awaiting its data, lands.
          let late: (v: string) => void = () => {};
          const a = write([new ClipboardItem({ 'text/plain': new Promise<string>(r => { late = r; }) })]).then(() => 'A ok', said);
          const refused = await write([new ClipboardItem({ 'image/png': new Uint8Array(2 * 1024 * 1024 + 1) })]).then(() => 'refused ok', said);
          late('A');
          return { text: `${await a} | ${refused}` };
        }
        default: {
          // `fill:<ascii|cjk|emoji|html>:<the label's weight>[:over]` fills Android's bound beside the clip's label.
          const [word, unit, label, over] = kind.split(':');
          if (word !== 'fill') return { text: `no kind ${kind}` };
          const target = BOUND - Number(label);
          if (unit === 'html') {
            // The text differs over the bound, so a paste after the refused write shows that nothing of it landed.
            const text = fill(over === 'over' ? 'b' : 'a', Math.floor(target / 2), false);
            const html = fill('é', target - weight(text), over === 'over');
            await write([new ClipboardItem({ 'text/plain': text, 'text/html': html })]);
            return { text: `ok ${kind} ${weight(text) + weight(html)}` };
          }
          const text = fill({ ascii: 'a', cjk: '語', emoji: '🍋' }[unit] ?? 'a', target, over === 'over');
          await writeText(text);
          return { text: `ok ${kind} ${weight(text)}` };
        }
      }
      return { text: `ok ${kind}` };
    } catch (e) {
      return { text: said(e) };
    }
  },
};

export const answer: Answer = (source, args, store, storage, native) => sources[source](args, store, storage, native);
