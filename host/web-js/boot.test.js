// The JS target's boot refusal names the step it stopped in and the exception's own words, cut, never the journal's
// last line (which the refused commit's own settlement writes past). Run alone, `bun test ./host/web-js/boot.test.js`:
// reorder.test.js mocks rt.js for its process.
import { test, expect, mock } from "bun:test";
import { createDocument } from "./dom.js";

// The build copies navigation.js in from host/web and writes names.js.
const nav = await import("../web/navigation.js");
mock.module("./navigation.js", () => nav);
mock.module("./names.js", () => ({ sourceTypes: {} }));
globalThis.document = createDocument();
globalThis.location ??= { pathname: "/", search: "", href: "http://boot.invalid/", origin: "" };
const { mount, booting, journal, say, Refusal, Failed, sig, memo, effect, onEnd, commit, W, res, data, Resources } = await import("./rt.js");

test("a refused boot says its step and the exception's words, cut, and the journal keeps them whole", () => {
  const value = "x".repeat(1000);
  expect(() => mount(() => { say("a line the refusal is not"); throw new Refusal(`a write does not conform to its slot's type: "${value}"`); }))
    .toThrow(/^boot refused while building the view: a write does not conform to its slot's type: "x{254}… \(747 more characters in the journal\)$/);
  expect(journal.some(l => l.endsWith(`refused boot: a write does not conform to its slot's type: "${value}"`))).toBe(true);
});

test("a boot that throws names the exception's kind", () => {
  expect(() => mount(() => { throw new TypeError("table[name] is not a function"); }))
    .toThrow(/^boot refused while building the view: TypeError: table\[name\] is not a function$/);
});

test("a reason is cut between code points, and counted in them", () => {
  const astral = "😀".repeat(400);
  expect(() => mount(() => { throw new Refusal(astral); }))
    .toThrow(`boot refused while building the view: ${"😀".repeat(300)}… (100 more characters in the journal)`);
});

test("a boot refused during settlement ends its view scope", () => {
  const count = sig(0);
  let ended = 0, effectRuns = 0;
  expect(() => mount(() => {
    onEnd(() => ended++);
    effect(() => { count(); effectRuns++; });
    memo(() => "not a number", "n", "bad");
  })).toThrow(/^boot refused while settling its derives and resources:/);
  expect([ended, effectRuns]).toEqual([1, 1]);
  expect(commit(() => W(count, 1))).toBe(true);
  expect(effectRuns).toBe(1);
});

test('observation commands keep launch handlers and otherwise write the journal', async () => {
  const { Hosts, useCommands } = await import('./rt.js');
  const { observe, observeAttributes, observeError, observeFeedback } = await import('./commands.js');
  const commands = { observe, observeAttributes, observeError, observeFeedback }, seen = [];
  try {
    for (const name in commands) Hosts[name] = value => seen.push([name, value]);
    useCommands(commands);
    Hosts.observe('launch'); Hosts.observeAttributes('attributes'); Hosts.observeError('error'); Hosts.observeFeedback('feedback');
    expect(seen).toEqual([['observe', 'launch'], ['observeAttributes', 'attributes'], ['observeError', 'error'], ['observeFeedback', 'feedback']]);
    for (const name in commands) delete Hosts[name];
    useCommands(commands);
    Hosts.observe('local'); Hosts.observeAttributes('ignored'); Hosts.observeError('local error'); Hosts.observeFeedback('checkout');
    expect(journal.slice(-3).map(line => line.slice(line.indexOf(' ') + 1))).toEqual(['observe local', 'observeError local error', 'observeFeedback checkout']);
  } finally {
    for (const name in commands) delete Hosts[name];
  }
});

test("a required fallback miss while the data module is unready defers mounting until ready", () => {
  const savedAnswer = data.answer, savedFetch = data.fetch, savedQ = data.q.splice(0), savedDefer = data.deferBoot;
  const savedResources = Resources.length;
  let early, fb, shop;
  try {
    data.answer = () => null;
    data.deferBoot = true;
    early = res("early", "early", () => [], undefined, undefined, "s", "early-ph");
    fb = res(
      "shop#else",
      "label",
      () => [0.9623280528348429],
      undefined,
      undefined,
      "s",
      () => { throw new Failed("shop#else answers later and has nothing to show; an `else` source must answer now, or use `else empty(…)`"); },
      1,
    );
    shop = res("shop", "shop", () => [], undefined, undefined, "s", () => fb());
    let resume = null, afterCalls = 0;
    const result = mount(
      root => {
        const el = document.createElement("span");
        root.append(el);
        effect(() => { el.textContent = `${early()}:${shop()}`; });
      },
      () => { afterCalls++; return "done"; },
      fn => { resume = fn; },
    );
    expect(result).toBeNull();
    expect(typeof resume).toBe("function");
    expect(afterCalls).toBe(0);
    expect(data.q.length).toBe(0);
    expect(early.r.waiting).toBe(false);
    // Once the module installs, retrying mount answers with the browser's actual arguments.
    data.deferBoot = false;
    const seenArgs = [];
    data.answer = (source, args) => {
      if (source === "early") return { v: "ready" };
      if (source === "label") { seenArgs.push(args); return { v: `lbl:${args[0]}` }; }
      if (source === "shop") return { req: { method: "GET", url: "http://127.0.0.1:9/shop" } };
      return null;
    };
    data.fetch = () => new Promise(() => {});
    expect(resume()).toBe("done");
    expect(afterCalls).toBe(1);
    expect(seenArgs).toEqual([[0.9623280528348429]]);
    expect(document.getElementById("exact-root").textContent).toBe("ready:lbl:0.9623280528348429");
  } finally {
    for (const r of [early, fb, shop]) if (r) r.n.gone = 1;
    data.answer = savedAnswer;
    data.fetch = savedFetch;
    data.deferBoot = savedDefer;
    data.q.splice(0, data.q.length, ...savedQ);
    Resources.length = savedResources;
  }
});

test("when a store-reading else wakes before its owner and the owner refuses, only the owner fails", () => {
  const savedAnswer = data.answer, savedQ = data.q.splice(0), savedResources = Resources.length;
  let fb, shop;
  try {
    data.answer = () => null;
    fb = res("shop#else", "seed", () => [], "signed-out", undefined, "s", undefined, 1);
    fb.r.store = true;
    shop = res("shop", "shop", () => [], undefined, undefined, "s", () => fb());
    let rendered = "";
    mount(() => {
      effect(() => { rendered = shop(); });
    });
    expect(rendered).toBe("signed-out");
    // Module installs: `seed` updates to `"signed-in"`, while `shop` throws a `refuse: true` DataError::Unavailable.
    data.answer = source => {
      if (source === "seed") return { v: "signed-in", store: true };
      if (source === "shop") throw Object.assign(new Error("shop unavailable"), { refuse: true });
      return null;
    };
    for (const f of data.q.splice(0)) f();
    expect(fb.f()).toBe(false);
    expect(fb()).toBe("signed-in");
    expect(shop.f()).toBe(true);
    expect(rendered).toBe("signed-in");
  } finally {
    for (const r of [fb, shop]) if (r) r.n.gone = 1;
    data.answer = savedAnswer;
    data.q.splice(0, data.q.length, ...savedQ);
    Resources.length = savedResources;
  }
});

test("a preceding argument miss defers boot and skips baked fallbacks on retry", () => {
  const savedAnswer = data.answer, savedFetch = data.fetch, savedQ = data.q.splice(0);
  const savedDefer = data.deferBoot, savedSkip = data.skipBaked, savedResources = Resources.length;
  let rem, fb, shop;
  try {
    data.answer = () => null;
    data.deferBoot = true;
    const bakedWrap = (entries, isElse) => (name, source, args, ...rest) => {
      let r;
      const w = () => {
        const v = args();
        if (!data.skipBaked && booting() && r.value === undefined && r.settled === undefined) {
          const hit = entries.find(([k]) => k.length === v.length && k.every((x, i) => Object.is(x, v[i])));
          if (hit) {
            if (hit.length > 1) { r.value = hit[1]; r.settled = hit[0]; if (!isElse) { r.baked = true; r.stand = "build"; } }
          } else if (data.deferBoot) {
            throw Object.assign(new Failed(`${name} missed build-time arguments`), { deferBoot: true });
          }
        }
        return v;
      };
      const o = res(name, source, w, ...rest);
      r = o.r;
      return o;
    };
    fb = bakedWrap([[[], "0.9623280528348428"]], true)(
      "shop#else", "seedShop", () => [], undefined, undefined, "s",
      () => { throw new Failed("shop#else answers later"); }, 1,
    );
    shop = res("shop", "shop", () => [], undefined, undefined, "s", () => fb());
    rem = bakedWrap([[[0.9623280528348428], "0.9623280528348428"]], false)(
      "rem", "remember", () => [0.9623280528348429], undefined, undefined, "s", "",
    );
    let resume = null;
    const result = mount(
      root => {
        const el = document.createElement("span");
        root.append(el);
        // Even if `shop` runs before `rem`, `rem`'s miss rolls back `shop#else` too.
        effect(() => { el.textContent = `${shop()}|${rem()}`; });
      },
      () => "ok",
      fn => { resume = fn; },
    );
    expect(result).toBeNull();
    expect(typeof resume).toBe("function");
    expect(fb.r.value).toBeUndefined();
    expect(fb.r.settled).toBeUndefined();
    // On retry with Wasm installed, `mount` sets `data.skipBaked = true` so neither `rem` nor `fb` reuses baked values.
    let saved = "", sawSkip = false;
    data.answer = (source, args) => {
      if (source === "remember") { sawSkip = !!data.skipBaked; saved = String(args[0]); return { v: saved }; }
      if (source === "seedShop") { sawSkip = sawSkip && !!data.skipBaked; return { v: saved || "live-empty" }; }
      if (source === "shop") return { req: { method: "GET", url: "http://127.0.0.1:9/shop" } };
      return null;
    };
    data.fetch = () => new Promise(() => {});
    expect(resume()).toBe("ok");
    expect(sawSkip).toBe(true);
    expect(data.skipBaked).toBe(false);
    expect(document.getElementById("exact-root").textContent).toBe("live-empty|0.9623280528348429");
  } finally {
    for (const r of [rem, fb, shop]) if (r) r.n.gone = 1;
    data.answer = savedAnswer;
    data.fetch = savedFetch;
    data.deferBoot = savedDefer;
    data.skipBaked = savedSkip;
    data.q.splice(0, data.q.length, ...savedQ);
    Resources.length = savedResources;
  }
});

test("deferred boot rollback discards mount-time data.ready callbacks while keeping pre-mount ones", () => {
  const savedAnswer = data.answer, savedQ = data.q.splice(0);
  const savedDefer = data.deferBoot, savedSkip = data.skipBaked, savedResources = Resources.length;
  let early, missed;
  try {
    data.answer = () => null;
    data.deferBoot = true;
    // Simulate a pre-mount `data.ready(...)` listener such as `$midi` registered before `mount(...)`.
    let preMountRan = 0;
    data.ready(() => { preMountRan++; });
    // `early` queues a mount-time `data.ready` callback before `missed` triggers `deferBoot`.
    early = res("early", "early", () => [], undefined, undefined, "s", "placeholder");
    missed = res(
      "missed",
      "missed",
      () => {
        if (!data.skipBaked && booting() && data.deferBoot) {
          throw Object.assign(new Failed("missed build-time arguments"), { deferBoot: true });
        }
        return [1];
      },
      undefined,
      undefined,
      "s",
      "",
    );
    let resume = null;
    const result = mount(
      root => {
        const el = document.createElement("span");
        root.append(el);
        effect(() => { el.textContent = `${early()}|${missed()}`; });
      },
      () => "ok",
      fn => { resume = fn; },
    );
    expect(result).toBeNull();
    expect(typeof resume).toBe("function");
    // Only the pre-mount callback remains in `data.q`; the mount-time one was discarded.
    expect(data.q.length).toBe(1);
    data.answer = source => {
      if (source === "early") return { v: "e" };
      if (source === "missed") return { v: "m" };
      return null;
    };
    for (const f of data.q.splice(0)) f();
    expect(preMountRan).toBe(1);
    expect(resume()).toBe("ok");
    expect(document.getElementById("exact-root").textContent).toBe("e|m");
  } finally {
    for (const r of [early, missed]) if (r) r.n.gone = 1;
    data.answer = savedAnswer;
    data.deferBoot = savedDefer;
    data.skipBaked = savedSkip;
    data.q.splice(0, data.q.length, ...savedQ);
    Resources.length = savedResources;
  }
});

test("tree.js lineHeight admits CSS var() in any ASCII case", async () => {
  const { lineHeight } = await import("./tree.js");
  const el = {};
  expect(lineHeight(el, "VAR(--exact-leading, 24px)")).toBe("VAR(--exact-leading, 24px)");
  expect(el.$badLeading).toBeUndefined();
});
