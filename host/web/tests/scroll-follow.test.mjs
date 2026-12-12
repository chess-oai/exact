// An authored scroll owns a followed scroller until it settles (navigation.js
// `scrollFollowers`; LLP 1070.000 §15, expo/exact#370): the end-follow moves
// nothing meanwhile, `scrollFollowEnd` turning true included, and where the
// scroll rests decides whether the end is followed. Run against stand-in
// elements, a stand-in ResizeObserver and a hand-driven timer.
import { expect, test } from 'bun:test';
import { chromium, suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { need } from '../../../scripts/coverage.mjs';
import { hostFixtureFile as readFileSync } from './glue-fixture.mjs';

import { scrollFollowers } from '../navigation/scroll.js';

const check = need('chrome', chromium().unavailable);
const navSource = readFileSync(new URL('../navigation.js', import.meta.url), 'utf8');
const baseSheet = readFileSync(new URL('../index.html', import.meta.url), 'utf8').match(/<style>([\s\S]*?)<\/style>/)[1];

const observers = [];
globalThis.ResizeObserver = class {
  constructor(fn) { this.fn = fn; this.targets = new Set(); observers.push(this); }
  observe(el) { this.targets.add(el); }
  disconnect() { this.targets.clear(); }
};

/** A scroller `port` tall over `height` of content, at `top`, with a follower; the timer is advanced by hand. */
const setup = ({ height = 1000, port = 100, top = 900 } = {}) => {
  const heard = {}, timers = new Map();
  let next = 0;
  const child = {};
  const el = {
    scrollTop: top, scrollHeight: height, clientHeight: port, isConnected: true, children: [],
    contains: (e) => e === child,
    addEventListener: (type, fn) => { heard[type] = fn; },
    removeEventListener: (type) => { delete heard[type]; },
  };
  const f = scrollFollowers(() => {}, (fn) => { timers.set(++next, fn); return next; }, (t) => timers.delete(t));
  const enable = () => {
    observers.length = 0;
    f.followScroll(el, true);
    return f.followedScrolls.get(el);
  };
  // The content grows: the browser's ResizeObserver, then the follow.
  const grow = (by) => { el.scrollHeight += by; for (const o of observers) o.fn(); };
  // The scroll moves the port (a frame of an animation, or its last).
  const scroll = (to) => { el.scrollTop = to; heard.scroll(); };
  const quiet = () => { for (const [t, fn] of [...timers]) { timers.delete(t); fn(); } };
  return { el, child, f, enable, grow, scroll, heard, quiet };
};

test('a follower at its end follows content that grows', () => {
  const s = setup();
  const followed = s.enable();
  s.f.rememberScroll(followed);
  s.grow(100);
  expect(s.el.scrollTop).toBe(1000);
});

test('an authored scroll owns the scroller: growth mid-flight is not followed, and it rests where it lands', () => {
  const s = setup();
  const followed = s.enable();
  s.f.rememberScroll(followed);
  // A smooth reveal of an element in it, away from the end.
  expect(s.f.own(s.child)).toEqual([followed]);
  s.grow(100);
  expect(s.el.scrollTop).toBe(900);
  s.scroll(600);
  s.grow(100);
  s.scroll(300);
  expect(s.el.scrollTop).toBe(300);
  s.heard.scrollend();
  expect(followed.owned).toBe(null);
  expect(followed.end).toBe(false);
  s.grow(100);
  expect(s.el.scrollTop).toBe(300);
});

test('a scroll that rests at the end leaves it followed, and turning the follow on with it does not jump first', () => {
  const s = setup({ top: 200 });
  // `scrollFollowEnd` turns true in the batch that asks for the scroll: a
  // new follower stands at the end, and an authored scroll owns it before
  // the follow settles, so the port is not put at the end ahead of it.
  const followed = s.enable();
  s.f.own(s.el);
  s.f.settleFollow(followed);
  expect(s.el.scrollTop).toBe(200);
  s.scroll(500);
  s.grow(50);
  expect(s.el.scrollTop).toBe(500);
  s.scroll(950);
  s.heard.scrollend();
  expect(followed.end).toBe(true);
  s.grow(100);
  expect(s.el.scrollTop).toBe(1050);
});

test('without a scrollend, the scroll settles once quiet', () => {
  const s = setup();
  const followed = s.enable();
  s.f.rememberScroll(followed);
  s.f.own(s.child);
  s.scroll(900);
  expect(followed.owned).not.toBe(null);
  s.quiet();
  expect(followed.owned).toBe(null);
  expect(followed.end).toBe(true);
  s.grow(100);
  expect(s.el.scrollTop).toBe(1000);
});

test('active touch and upward scroll during growth do not snap back to the end', () => {
  const s = setup();
  const followed = s.enable();
  s.f.rememberScroll(followed);
  s.heard.touchstart();
  s.grow(100);
  expect(s.el.scrollTop).toBe(900);
  // User scrolls up while content grows in the same turn
  s.el.scrollHeight += 50;
  s.scroll(850);
  expect(followed.end).toBe(false);
  s.heard.touchend();
  s.quiet();
  s.grow(100);
  expect(s.el.scrollTop).toBe(850);
});

test('a document-backed follower tracks document port, document targets, own(), and detaches cleanly', () => {
  const saved = {
    document: globalThis.document,
    addEventListener: globalThis.addEventListener,
    removeEventListener: globalThis.removeEventListener,
  };
  const winHeard = new Map();
  const elHeard = new Map();
  const track = (map) => ({
    addEventListener: (type, fn) => { (map.get(type) ?? map.set(type, new Set()).get(type)).add(fn); },
    removeEventListener: (type, fn) => { map.get(type)?.delete(fn); },
  });
  const docAttrs = new Set(['data-scrolldocument']);
  const root = { id: 'exact-root' };
  const body = { tagName: 'BODY' };
  const docEl = {
    scrollTop: 610, scrollHeight: 1210, clientHeight: 600,
    hasAttribute: (k) => docAttrs.has(k),
    contains: (node) => node === feed || node === inner || node === sibling,
  };
  const doc = {
    documentElement: docEl,
    scrollingElement: docEl,
    body,
    getElementById: (id) => (id === 'exact-root' ? root : null),
  };
  const sibling = {};
  const feedAttrs = new Map([['data-scrolldocument', 'true']]);
  const inner = {
    scrollTop: 0, scrollHeight: 400, clientHeight: 100, isConnected: true, children: [],
    ownerDocument: doc,
    getAttribute: () => null,
    hasAttribute: () => false,
    contains: () => false,
    ...track(new Map()),
  };
  const feed = {
    scrollTop: 0, scrollHeight: 1210, clientHeight: 1210, isConnected: true, children: [],
    ownerDocument: doc,
    getAttribute: (k) => feedAttrs.get(k) ?? null,
    hasAttribute: (k) => feedAttrs.has(k),
    contains: (node) => node === inner,
    ...track(elHeard),
  };
  const winTrack = track(winHeard);
  globalThis.document = doc;
  globalThis.addEventListener = winTrack.addEventListener;
  globalThis.removeEventListener = winTrack.removeEventListener;
  try {
    observers.length = 0;
    const f = scrollFollowers(() => {}, () => 1, () => {});
    f.followScroll(feed, true);
    f.followScroll(inner, true);
    const followed = f.followedScrolls.get(feed);
    const innerFollowed = f.followedScrolls.get(inner);
    const obs = observers[0];
    expect(obs.targets.has(feed)).toBe(true);
    expect(obs.targets.has(docEl)).toBe(true);
    expect(obs.targets.has(body)).toBe(true);
    expect(obs.targets.has(root)).toBe(true);
    expect(winHeard.get('scroll')?.size).toBe(1);
    expect(elHeard.get('scroll')?.size ?? 0).toBe(0);

    // Direct document scroll owns only the document follower; direct inner scroll owns only the inner follower.
    expect(f.own(docEl, true)).toEqual([followed]);
    f.release(followed);
    expect(f.own(inner, true)).toEqual([innerFollowed]);
    f.release(innerFollowed);
    // scrollIntoView on a sibling outside the marked scroller still owns the document follower.
    expect(f.own(sibling)).toEqual([followed]);
    f.release(followed);

    // Sibling grows document end from 610 to 850.
    docEl.scrollHeight = 1450;
    obs.fn();
    expect(docEl.scrollTop).toBe(850);

    // Switching offpage drops document observers and moves listeners back to the element.
    feedAttrs.set('data-exact-offpage', '');
    f.settleFollow(followed);
    expect(obs.targets.has(body)).toBe(false);
    expect(obs.targets.has(docEl)).toBe(false);
    expect(obs.targets.has(root)).toBe(false);
    expect(winHeard.get('scroll')?.size).toBe(0);
    expect(elHeard.get('scroll')?.size).toBe(1);

    // Switching back on and then turning off followScroll removes all window listeners and observers.
    feedAttrs.delete('data-exact-offpage');
    f.settleFollow(followed);
    expect(winHeard.get('scroll')?.size).toBe(1);
    expect(obs.targets.has(body)).toBe(true);
    f.followScroll(feed, false);
    expect(winHeard.get('scroll')?.size).toBe(0);
    expect(obs.targets.size).toBe(0);
  } finally {
    globalThis.document = saved.document;
    globalThis.addEventListener = saved.addEventListener;
    globalThis.removeEventListener = saved.removeEventListener;
  }
});

check('Chromium: a followed scroll document stays at its end when a sibling outside it grows, yields to upward scroll, and cleans up', async () => {
  const browser = await suiteBrowser('chromium');
  try {
    const page = await browser.newPage({ viewport: { width: 400, height: 600 } });
    await page.setContent(`<!doctype html><html data-scrolldocument><head><style>${baseSheet}</style></head><body>
      <div id="exact-root">
        <div data-exact-frame>
          <div id="feed" data-scrolldocument="true"><div style="height: 1210px"></div></div>
          <div id="sibling" style="height: 0px"></div>
        </div>
      </div>
      <script type="module">${navSource}
        const feed = document.getElementById('feed');
        const followers = scrollFollowers(() => {});
        followers.followScroll(feed, true);
        const state = followers.followedScrolls.get(feed);
        followers.settleFollow(state);
        window.followers = followers;
        window.feed = feed;
        window.followState = state;
        window.ready = true;
      </script></body></html>`);
    await page.waitForFunction('window.ready === true');
    const settle = () => page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
    const metrics = () => page.evaluate(() => ({
      y: Math.round(window.scrollY),
      max: Math.round(document.scrollingElement.scrollHeight - document.scrollingElement.clientHeight),
      end: window.followState.end,
      docs: window.followState.docs.length,
    }));

    await settle();
    expect(await metrics()).toEqual({ y: 610, max: 610, end: true, docs: 3 });

    // A sibling outside #feed grows the document end from 610 to 850 with no commit settling the follower.
    await page.evaluate(() => { document.getElementById('sibling').style.height = '240px'; });
    await settle();
    expect(await metrics()).toEqual({ y: 850, max: 850, end: true, docs: 3 });

    // Reader scrolls up away from the end: further sibling growth does not snap back.
    await page.evaluate(() => window.scrollTo(0, 300));
    await settle();
    await page.evaluate(() => { document.getElementById('sibling').style.height = '440px'; });
    await settle();
    expect(await metrics()).toEqual({ y: 300, max: 1050, end: false, docs: 3 });

    // Reader returns to the end: sibling growth is followed again.
    await page.evaluate(() => window.scrollTo(0, 1050));
    await settle();
    await page.evaluate(() => { document.getElementById('sibling').style.height = '640px'; });
    await settle();
    expect(await metrics()).toEqual({ y: 1250, max: 1250, end: true, docs: 3 });

    // Going offpage drops document observation so sibling growth no longer moves the document.
    await page.evaluate(() => {
      window.feed.setAttribute('data-exact-offpage', '');
      window.followers.settleFollow(window.followState);
      document.getElementById('sibling').style.height = '840px';
    });
    await settle();
    expect(await metrics()).toEqual({ y: 1250, max: 1450, end: true, docs: 0 });

    // Returning onpage and disabling followScroll stops following completely.
    await page.evaluate(() => {
      window.feed.removeAttribute('data-exact-offpage');
      window.followers.settleFollow(window.followState);
    });
    await settle();
    expect((await metrics()).y).toBe(1450);
    await page.evaluate(() => {
      window.followers.followScroll(window.feed, false);
      document.getElementById('sibling').style.height = '1040px';
    });
    await settle();
    expect(await page.evaluate(() => [Math.round(window.scrollY), window.followers.followedScrolls.size])).toEqual([1450, 0]);
    await page.close();
  } finally {
    await browser.close();
  }
}, 60000);
