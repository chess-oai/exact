// `scrollFollowEnd` on an ordinary scroller on the JS target (follow.js; LLP 1070.000 §15, expo/exact#370), driven
// through the runtime's hooks as a commit runs them: `Before`, the props, `After`, then the commit's commands, the
// follow settling once they have run. Stand-in elements and ResizeObserver; the follower is the web host's own.
import { test, expect, mock } from "bun:test";

mock.module("./rt.js", () => ({ After: [], Before: [], Hosts: {}, PropHooks: {}, clock: { agent: false }, onEnd: () => {}, onMount: f => f() }));
const nav = await import("../web/navigation.js");
mock.module("./navigation.js", () => nav);
globalThis.ResizeObserver = class { constructor(fn) { this.fn = fn; } observe() {} disconnect() {} };
const { endFollow } = await import("./follow.js");
const { scrollFollowers } = await import("../web/navigation.js");

/** A scroller `port` tall over `height` of content at `top`, holding the element `target`, under a fresh runtime. */
function setup({ height = 1000, port = 100, top = 900, smooth = false } = {}) {
  const heard = {}, target = {};
  const el = {
    scrollTop: top, scrollHeight: height, clientHeight: port, isConnected: true, children: [], style: { scrollBehavior: smooth ? "smooth" : "" },
    contains: (e) => e === target,
    addEventListener: (type, fn) => { heard[type] = fn; },
    removeEventListener: (type) => { delete heard[type]; },
  };
  const revealed = [];
  const rt = { After: [], Before: [], Hosts: { scrollIntoView: (...a) => revealed.push(a) }, PropHooks: {}, clock: { agent: false } };
  // A hand-driven clock for the follower's quiet interval.
  const timers = new Map();
  let now = 0, next = 0;
  const schedule = (fn, ms) => { timers.set(++next, [now + ms, fn]); return next; };
  const advance = (ms) => { now += ms; for (const [t, [at, fn]] of [...timers]) if (at <= now) { timers.delete(t); fn(); } };
  const { F } = endFollow(rt, { scrollFollowers, liveById: (id) => (id === "target" ? target : null) }, (e) => e.style, [schedule, (t) => timers.delete(t)]);
  /** One commit: its props, then its commands; resolves once the follow has settled. */
  const commit = async ({ props = {}, grow = 0, commands = [] } = {}) => {
    for (const f of rt.Before) f();
    el.scrollHeight += grow;
    for (const [name, v] of Object.entries(props)) {
      if (!rt.PropHooks[name]?.(el, v) && name === "scrollTop") el.scrollTop = Number(v); // rt.js `drain`, instant
    }
    for (const f of rt.After) f();
    for (const c of commands) rt.Hosts.scrollIntoView(...c);
    await Promise.resolve();
  };
  const scroll = (to) => { el.scrollTop = to; heard.scroll(); };
  return { el, F, commit, scroll, heard, revealed, advance };
}

test("a follower at its end follows content that grows; one away from it does not", async () => {
  const s = setup();
  await s.commit({ props: { scrollFollowEnd: "true" } });
  await s.commit({ grow: 100 });
  expect(s.el.scrollTop).toBe(1000);
  s.scroll(400);
  await s.commit({ grow: 100 });
  expect(s.el.scrollTop).toBe(400);
});

test("turning the follow on with a smooth scrollIntoView does not jump to the end first", async () => {
  const s = setup({ top: 200 });
  await s.commit({ props: { scrollFollowEnd: "true" }, commands: [["target", "end", "nearest", "smooth"]] });
  expect(s.revealed.length).toBe(1);
  expect(s.el.scrollTop).toBe(200);
  // Mid-flight, content arrives: the request's, not the follow's.
  s.scroll(500);
  await s.commit({ grow: 50 });
  expect(s.el.scrollTop).toBe(500);
  // It rests at the end: from there the end is followed.
  s.scroll(950);
  s.heard.scrollend();
  await s.commit({ grow: 100 });
  expect(s.el.scrollTop).toBe(1050);
});

test("an instant scrollTop write in the commit that turns the follow on is where the port rests", async () => {
  const s = setup({ top: 200 });
  await s.commit({ props: { scrollFollowEnd: "true", scrollTop: "300" } });
  expect(s.el.scrollTop).toBe(300);
  await s.commit({ grow: 100 });
  expect(s.el.scrollTop).toBe(300);
});

test("a virtualized list's follow is list.js's", async () => {
  const s = setup();
  s.el.$list = {};
  await s.commit({ props: { scrollFollowEnd: "true" } });
  expect(s.F.followedScrolls.size).toBe(0);
});

test("a smooth scroll that moves nothing releases the scroller after the quiet interval, whatever commits come", async () => {
  const s = setup();
  await s.commit({ props: { scrollFollowEnd: "true" } });
  // Already at its target: the browser scrolls nothing and sends no scrollend.
  await s.commit({ commands: [["target", "end", "nearest", "smooth"]] });
  const followed = s.F.followedScrolls.get(s.el);
  expect(followed.owned).not.toBe(null);
  for (let i = 0; i < 5; i++) { await s.commit(); s.advance(100); }
  expect(followed.owned).toBe(null);
  await s.commit({ grow: 100 });
  expect(s.el.scrollTop).toBe(1000);
});

test("a scroller a commit removed is let go", async () => {
  const s = setup();
  await s.commit({ props: { scrollFollowEnd: "true" } });
  expect(s.F.followedScrolls.size).toBe(1);
  s.el.isConnected = false;
  await s.commit();
  expect(s.F.followedScrolls.size).toBe(0);
});

// A keystroke in a long chat commits with the rows as they were (#3718): the follower lists them only after its
// child list changed, and follows content that grew with no row resized (an image overflowing its row) at every commit.
test("a commit that leaves a follower's child list as it was lists none of its rows and still follows its end", async () => {
  const prior = globalThis.MutationObserver, records = [];
  globalThis.MutationObserver = class { observe() {} disconnect() {} takeRecords() { return records.splice(0); } };
  try {
    const s = setup();
    let listed = 0;
    Object.defineProperty(s.el, "children", { get: () => (listed++, []) });
    await s.commit({ props: { scrollFollowEnd: "true" } });
    expect(listed).toBe(1);
    for (let i = 0; i < 3; i++) await s.commit({ grow: 100 });
    expect([listed, s.el.scrollTop]).toEqual([1, 1200]);
    records.push({ type: "childList" });
    await s.commit();
    expect(listed).toBe(2);
  } finally {
    globalThis.MutationObserver = prior;
  }
});

test("scrollBy(x, y) owns a followed scroll document and yields until the reader returns to the end", async () => {
  const saved = {
    document: globalThis.document,
    addEventListener: globalThis.addEventListener,
    removeEventListener: globalThis.removeEventListener,
  };
  const winHeard = {};
  const docEl = {
    scrollTop: 610, scrollHeight: 1210, clientHeight: 600,
    style: { scrollBehavior: "" },
    hasAttribute: (k) => k === "data-scrolldocument",
    contains: (node) => node === feed || node === inner,
  };
  const doc = { documentElement: docEl, scrollingElement: docEl, body: {}, getElementById: () => null };
  const inner = {
    scrollTop: 0, scrollHeight: 400, clientHeight: 100, isConnected: true, children: [],
    ownerDocument: doc, style: { scrollBehavior: "" },
    getAttribute: () => null, hasAttribute: () => false, contains: () => false,
    addEventListener: () => {}, removeEventListener: () => {},
  };
  const feed = {
    scrollTop: 0, scrollHeight: 1210, clientHeight: 1210, isConnected: true, children: [],
    ownerDocument: doc, style: { scrollBehavior: "" },
    getAttribute: (k) => (k === "data-scrolldocument" ? "true" : null),
    hasAttribute: () => false,
    contains: (node) => node === inner,
    addEventListener: () => {}, removeEventListener: () => {},
  };
  globalThis.document = doc;
  globalThis.addEventListener = (type, fn) => { winHeard[type] = fn; };
  globalThis.removeEventListener = (type) => { delete winHeard[type]; };
  try {
    const rt = {
      After: [], Before: [], PropHooks: {}, clock: { agent: false },
      Hosts: {
        scrollIntoView: () => {},
        scrollBy: (...a) => {
          if (a.length === 2) docEl.scrollTop = Math.max(0, Math.min(docEl.scrollHeight - docEl.clientHeight, docEl.scrollTop + a[1]));
          else if (a[0] === "inner") inner.scrollTop = Math.max(0, Math.min(inner.scrollHeight - inner.clientHeight, inner.scrollTop + a[2]));
        },
      },
    };
    const { scrollPort } = await import("../web/navigation.js");
    const timers = new Map();
    let next = 0;
    const { F } = endFollow(
      rt,
      { scrollFollowers, scrollPort, liveById: (id) => (id === "inner" ? inner : null) },
      (e) => e.style,
      [(fn) => { timers.set(++next, fn); return next; }, (t) => timers.delete(t)],
    );
    const commit = async ({ grow = 0, props = {}, scrollBy = null } = {}) => {
      for (const f of rt.Before) f();
      docEl.scrollHeight += grow;
      for (const [k, v] of Object.entries(props)) rt.PropHooks[k]?.(feed, v);
      for (const f of rt.After) f();
      if (scrollBy) rt.Hosts.scrollBy(...scrollBy);
      await Promise.resolve();
    };

    await commit({ props: { scrollFollowEnd: "true" } });
    // Sibling/document growth is followed on the document port.
    await commit({ grow: 240 });
    expect(docEl.scrollTop).toBe(850);

    // scrollBy(0, -200) in the same commit as growth yields instead of snapping back to the end.
    await commit({ grow: 100, scrollBy: [0, -200] });
    expect(docEl.scrollTop).toBe(650);
    await commit({ grow: 100 });
    expect(docEl.scrollTop).toBe(650);

    // scrollBy(0, 99999) back to the end resumes following.
    await commit({ scrollBy: [0, 99999] });
    expect(docEl.scrollTop).toBe(1050);
    await commit({ grow: 150 });
    expect(docEl.scrollTop).toBe(1200);

    // A nested inner scrollBy("inner", 0, 80) does not disturb the outer followed document.
    await commit({ grow: 100, scrollBy: ["inner", 0, 80] });
    expect([inner.scrollTop, docEl.scrollTop]).toEqual([80, 1300]);

    // Smooth document scrollBy keeps ownership until window scrollend.
    docEl.style.scrollBehavior = "smooth";
    await commit({ grow: 100, scrollBy: [0, -300] });
    const followed = F.followedScrolls.get(feed);
    expect(followed.owned).not.toBe(null);
    docEl.scrollTop = 1000;
    winHeard.scrollend({ target: doc });
    expect([followed.owned, followed.end]).toEqual([null, false]);
    await commit({ grow: 100 });
    expect(docEl.scrollTop).toBe(1000);
  } finally {
    globalThis.document = saved.document;
    globalThis.addEventListener = saved.addEventListener;
    globalThis.removeEventListener = saved.removeEventListener;
  }
});
