// Development-checkpoint edges of persisted state and `forget` (#2792).
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

const PREFIX = "exact.app/test.devcp/state.";
const THEME_KEY = PREFIX + "theme";
const WIN_THEME_KEY = PREFIX + "#window.theme";
const persistSrc = readFileSync(resolve(import.meta.dir, "persist.js"), "utf8");

function makePersistFactory() {
  const rtImport = /^import \{[^}]+\} from '\.\/rt\.js';\n/m;
  expect(rtImport.test(persistSrc)).toBe(true);
  const body = persistSrc
    .replace(rtImport, "")
    .replace(/\bWrites\b/g, "currentWrites()")
    .replace(/\bexport function /g, "function ");
  return new Function(
    "After", "statePrefix", "W", "recommit", "say", "Origin", "usePersistCommit",
    "globalThis", "localStorage", "sessionStorage", "currentWrites", "deferForReplacement",
    body + "\nreturn { stored, keep, forget };\n",
  );
}

const factory = makePersistFactory();

function harness(specs, initialLocal = [], initialSession = []) {
  const local = new Map(initialLocal), session = new Map(initialSession);
  let failRemove = false, failWrite = false;
  const makeArea = map => ({
    getItem: key => (map.has(key) ? map.get(key) : null),
    setItem(key, val) { if (failWrite) throw new Error("quota"); map.set(key, String(val)); },
    removeItem(key) { if (failRemove) throw new Error("removal blocked"); map.delete(key); },
    clear() { map.clear(); },
  });
  const localStorage = makeArea(local), sessionStorage = makeArea(session);
  let tab = null;

  function boot(checkpoint = null, nextSpecs = specs, opts = {}) {
    const After = [], listeners = { storage: [], pageshow: [] }, deferred = [];
    let persistCommit = null, frozen = false, activeWrites = null;
    const fakeGlobal = {
      localStorage, sessionStorage,
      addEventListener: (t, fn) => { listeners[t]?.push(fn); },
    };
    const W = (s, v) => { if (activeWrites) activeWrites.push([s.n, s.n.v]); s.n.v = v; };
    const runCommit = fn => {
      const prev = activeWrites, list = [];
      activeWrites = list;
      try { fn(); } finally { activeWrites = prev; }
      persistCommit?.(list);
      for (const f of After) f();
    };
    const deferForReplacement = fn => {
      if (!frozen) return false;
      deferred.push(fn);
      return true;
    };
    const recommit = fn => (deferForReplacement(() => runCommit(fn)) ? undefined : runCommit(fn));
    const mod = factory(
      After, () => PREFIX, W, recommit, () => {}, { asNone: fn => fn() },
      f => { persistCommit = f; }, fakeGlobal, localStorage, sessionStorage, () => activeWrites, deferForReplacement,
    );
    const slots = {};
    for (const sp of nextSpecs) {
      const fromStore = mod.stored(sp.slot, sp.initial, sp.t, !!sp.window);
      opts.afterStored?.(sp);
      const entry = checkpoint && Object.hasOwn(checkpoint, sp.slot) ? checkpoint[sp.slot] : undefined;
      const hasMeta = entry !== null && typeof entry === "object" && Object.hasOwn(entry, "$carried");
      const n = { v: entry !== undefined ? (hasMeta ? entry.$carried : entry) : fromStore };
      if (hasMeta) n.devPersistCarried = entry.devPersist;
      const s = { n };
      mod.keep(s, sp.slot, sp.t, !!sp.window);
      slots[sp.slot] = s;
    }
    runCommit(() => {});
    tab = {
      slots,
      write: (slot, val) => W(slots[slot], val),
      forget: slot => mod.forget(slot),
      commit: runCommit,
      freeze: () => { frozen = true; },
      thaw: () => { frozen = false; while (deferred.length) deferred.shift()(); },
      pagehide: () => { deferred.length = 0; frozen = false; },
      pageshow: (persisted = true) => { for (const f of listeners.pageshow) f({ persisted }); },
      peer(key, newValue, area = "localStorage", current = newValue) {
        const map = area === "sessionStorage" ? session : local;
        if (key == null) map.clear();
        else if (current == null) map.delete(key);
        else map.set(key, String(current));
        const storageArea = area === "sessionStorage" ? sessionStorage : localStorage;
        for (const f of listeners.storage) f({ key, newValue, storageArea });
      },
      checkpoint() {
        const cp = {};
        for (const sp of nextSpecs) {
          const n = slots[sp.slot].n;
          cp[sp.slot] = n.devPersist !== undefined ? { $carried: n.v, devPersist: n.devPersist } : n.v;
        }
        return JSON.parse(JSON.stringify(cp));
      },
    };
    return tab;
  }

  boot();
  return {
    get tab() { return tab; },
    boot,
    setFailRemove: v => { failRemove = v; },
    setFailWrite: v => { failWrite = v; },
    removeLocal: key => local.delete(key),
    setLocal: (key, val) => local.set(key, val),
    local: () => [...local.entries()].sort(),
    session: () => [...session.entries()].sort(),
  };
}

const theme = { slot: "theme", initial: "default", t: "s" };

test("failed forget retried after switching persist to persist window removes only the shared key", () => {
  const h = harness([theme], [[THEME_KEY, '"dark"']], [[WIN_THEME_KEY, '"dark"']]);
  h.setFailRemove(true);
  h.tab.commit(() => h.tab.forget("theme"));
  const cp = h.tab.checkpoint();
  expect(h.local()).toEqual([[THEME_KEY, '"dark"']]);
  expect(h.session()).toEqual([[WIN_THEME_KEY, '"dark"']]);

  // Reload while removal still fails, write a new value to the window key, then reload once removal works.
  h.boot(cp, [{ ...theme, initial: "system", window: true }]);
  expect(h.tab.slots.theme.n.v).toBe("dark");
  expect(h.local()).toEqual([[THEME_KEY, '"dark"']]);
  expect(h.session()).toEqual([[WIN_THEME_KEY, '"dark"']]);
  h.tab.commit(() => h.tab.write("theme", "light"));
  expect(h.session()).toEqual([[WIN_THEME_KEY, '"light"']]);
  const cp2 = h.tab.checkpoint();

  h.setFailRemove(false);
  h.boot(cp2, [{ ...theme, initial: "system", window: true }]);
  expect(h.local()).toEqual([]);
  expect(h.session()).toEqual([[WIN_THEME_KEY, '"light"']]);
  expect(h.tab.slots.theme.n.v).toBe("light");

  // Reverse direction (`persist window` -> `persist`) when the new key is absent removes only `#window.theme`.
  const rev = harness([{ ...theme, window: true }], [], [[WIN_THEME_KEY, '"dark"']]);
  rev.setFailRemove(true);
  rev.tab.commit(() => rev.tab.forget("theme"));
  const rcp = rev.tab.checkpoint();
  rev.setFailRemove(false);
  rev.boot(rcp, [{ ...theme, initial: "system", window: false }]);
  expect(rev.session()).toEqual([]);
  expect(rev.local()).toEqual([]);
  expect(rev.tab.slots.theme.n.v).toBe("system");
});

test("peer removal arriving after a frozen dev checkpoint restores the replacement's initial value", () => {
  const h = harness([theme], [[THEME_KEY, '"dark"']]);
  h.tab.freeze();
  const cp = h.tab.checkpoint();
  // Peer calls `forget theme` while the old tab is frozen: reconcile defers and is dropped at unload.
  h.tab.peer(THEME_KEY, null);
  expect(h.tab.slots.theme.n.v).toBe("dark");
  h.boot(cp, [{ ...theme, initial: "system" }]);
  expect(h.tab.slots.theme.n.v).toBe("system");
  expect(h.local()).toEqual([]);

  // Peer writing a newer value while frozen is also adopted rather than overwritten.
  const w = harness([theme], [[THEME_KEY, '"dark"']]);
  w.tab.freeze();
  const wcp = w.tab.checkpoint();
  w.tab.peer(THEME_KEY, '"light"');
  w.boot(wcp, [theme]);
  expect(w.tab.slots.theme.n.v).toBe("light");
  expect(w.local()).toEqual([[THEME_KEY, '"light"']]);

  // Changing scope (`persist` -> `persist window`) without a removal does not confuse empty sessionStorage with peer removal.
  const scoped = harness([theme], [[THEME_KEY, '"dark"']]);
  const scp = scoped.tab.checkpoint();
  scoped.boot(scp, [{ ...theme, initial: "system", window: true }]);
  expect(scoped.tab.slots.theme.n.v).toBe("dark");
  expect(scoped.session()).toEqual([]);
});

test("an oversized write to a resting slot preserves a pending removal across dev reload", () => {
  const huge = "x".repeat(16500);
  const h = harness([theme], [[THEME_KEY, '"dark"']]);
  h.setFailRemove(true);
  h.tab.commit(() => h.tab.forget("theme"));
  h.tab.commit(() => h.tab.write("theme", huge));
  const cp = h.tab.checkpoint();
  expect(h.local()).toEqual([[THEME_KEY, '"dark"']]);
  h.setFailRemove(false);
  h.boot(cp, [theme]);
  expect(h.local()).toEqual([]);
  expect(h.tab.slots.theme.n.v).toBe(huge);
  // Returning to the rest value keeps the key absent.
  h.tab.commit(() => h.tab.write("theme", "default"));
  expect(h.local()).toEqual([]);

  // Returning to the rest value before reload clears the oversized marker so an edited initial stands.
  const back = harness([theme], [[THEME_KEY, '"dark"']]);
  back.setFailRemove(true);
  back.tab.commit(() => back.tab.forget("theme"));
  back.tab.commit(() => back.tab.write("theme", huge));
  back.tab.commit(() => back.tab.write("theme", "default"));
  const bcp = back.tab.checkpoint();
  back.setFailRemove(false);
  back.boot(bcp, [{ ...theme, initial: "system" }]);
  expect(back.local()).toEqual([]);
  expect(back.tab.slots.theme.n.v).toBe("system");
});

test("boundary peer removals at boot, after failed write checkpoint, and during frozen POST stay aligned", () => {
  // 1. Key removed between `stored()` and `keep()` at boot resets the slot to its initial value and stays absent.
  const bootRemoved = harness([theme], [[THEME_KEY, '"dark"']]);
  bootRemoved.boot(null, [theme], { afterStored: () => bootRemoved.removeLocal(THEME_KEY) });
  expect(bootRemoved.tab.slots.theme.n.v).toBe("default");
  expect(bootRemoved.local()).toEqual([]);
  // Moving away from initial writes cleanly once a real choice happens.
  bootRemoved.tab.commit(() => bootRemoved.tab.write("theme", "light"));
  expect(bootRemoved.local()).toEqual([[THEME_KEY, '"light"']]);

  // 2. Write fails on a stored key, checkpoint is captured, peer removes the key: replacement restores initial and leaves key absent.
  const failThenRemove = harness([theme], [[THEME_KEY, '"old"']]);
  failThenRemove.setFailWrite(true);
  failThenRemove.tab.commit(() => failThenRemove.tab.write("theme", "dark"));
  const cp = failThenRemove.tab.checkpoint();
  failThenRemove.removeLocal(THEME_KEY);
  failThenRemove.setFailWrite(false);
  failThenRemove.boot(cp, [theme]);
  expect(failThenRemove.tab.slots.theme.n.v).toBe("default");
  expect(failThenRemove.local()).toEqual([]);

  // 3. Peer removal during a frozen dev checkpoint POST followed by thaw resets without storing the initializer.
  const frozenRemove = harness([theme], [[THEME_KEY, '"dark"']]);
  frozenRemove.tab.freeze();
  frozenRemove.tab.peer(THEME_KEY, null);
  expect(frozenRemove.tab.slots.theme.n.v).toBe("dark");
  frozenRemove.tab.thaw();
  expect(frozenRemove.tab.slots.theme.n.v).toBe("default");
  expect(frozenRemove.local()).toEqual([]);
});

test("concurrent peer events reread getItem and bfcache pageshow reconciles missed or dropped peer updates", () => {
  // Concurrent two-tab writes: stale StorageEvent.newValue does not overwrite the store's newer value.
  const h = harness([theme], [[THEME_KEY, '"dark"']]);
  h.tab.commit(() => h.tab.write("theme", "tab-b"));
  h.tab.peer(THEME_KEY, '"tab-a"', "localStorage", '"tab-b"');
  expect(h.tab.slots.theme.n.v).toBe("tab-b");
  expect(h.local()).toEqual([[THEME_KEY, '"tab-b"']]);

  // Peer change while hidden in bfcache (no storage event) reconciles on persisted pageshow.
  h.tab.pagehide();
  h.setLocal(THEME_KEY, '"from-peer"');
  h.tab.pageshow(true);
  expect(h.tab.slots.theme.n.v).toBe("from-peer");
  expect(h.local()).toEqual([[THEME_KEY, '"from-peer"']]);

  // Peer removal while frozen then pagehide drops deferred callbacks: persisted pageshow still reconciles it.
  h.tab.freeze();
  h.tab.peer(THEME_KEY, null);
  expect(h.tab.slots.theme.n.v).toBe("from-peer");
  h.tab.pagehide();
  h.tab.pageshow(true);
  expect(h.tab.slots.theme.n.v).toBe("default");
  expect(h.local()).toEqual([]);
});
