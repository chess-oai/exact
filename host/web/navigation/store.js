export const WINDOW_STATE = "exact.state.#window.";

// Release Wasm builds bind `EXACT_RELEASE_STATE` (`exact.app/<id>/state.`) via Rolldown define so persisted state,
// window state, scheme, and locale are app-scoped in browser storage while runner wire names stay `exact.state.*`.
export const statePrefix = () =>
  typeof EXACT_RELEASE_STATE === "string" && EXACT_RELEASE_STATE ? EXACT_RELEASE_STATE : "exact.state.";

// The runner's name for key `key` of `localStorage` (the app's persisted states and kept secrets) or, `windowScoped`,
// of `sessionStorage` (its `persist window` states); null for a key that is not the runner's there.
export function storeName(
  key,
  windowScoped,
  prefix = typeof EXACT_RELEASE_STATE === "string" && EXACT_RELEASE_STATE ? EXACT_RELEASE_STATE : "exact.state.",
) {
  if (typeof key !== "string") return null;
  const windowPrefix = prefix + "#window.";
  if (windowScoped) return key.startsWith(windowPrefix) ? WINDOW_STATE + key.slice(windowPrefix.length) : null;
  if (key.startsWith("exact.secret.")) {
    const name = key.slice("exact.secret.".length);
    return name.startsWith(WINDOW_STATE) ? null : name;
  }
  if (key.startsWith(prefix)) {
    const rest = key.slice(prefix.length);
    return rest.startsWith("#window.") ? null : "exact.state." + rest;
  }
  return null;
}

// `text` as the runner reads it in JSON (src/abi/store.rs `page_snapshot`): each lone surrogate, which serde_json
// refuses, as U+FFFD, as `TextEncoder` encodes it. `toWellFormed` needs Safari 16.4 or Firefox 119.
export const wellFormed = (text) =>
  text.toWellFormed?.() ?? text.replace(/[\ud800-\udbff][\udc00-\udfff]|[\ud800-\udfff]/g, (c) => (c.length === 2 ? c : "\ufffd"));

// What `localStorage` or, `windowScoped`, `sessionStorage` holds for the runner as `[name, value]` pairs, with each
// write still `owed` (`pageStore`) in place of what the area holds (LLP 1018 D2, D6), each `wellFormed`. Throws when
// the area cannot be read.
export function pageEntries(windowScoped, owed = [], prefix) {
  const area = windowScoped ? sessionStorage : localStorage, entries = new Map();
  for (let i = 0; i < area.length; i++) {
    const key = area.key(i), name = storeName(key, windowScoped, prefix), value = name == null ? null : area.getItem(key);
    if (value != null && !value.startsWith("exact.key:mem:")) entries.set(name, value);
  }
  for (const [name, value] of owed) value == null ? entries.delete(name) : entries.set(name, value);
  return Array.from(entries, ([name, value]) => [wellFormed(name), wellFormed(value)]);
}

// A store write in the page (LLP 1018 D6, LLP 1116 D5, LLP 1027 D4): a secret or state the quota refuses sets the kept answers aside, a cache the runner bounds together, and is tried once more, the kept answers put back if it fails again; a kept answer it refuses leaves the older one, which the next launch may still match, and is said.
export function storeInPage(
  storage,
  name,
  value,
  warn = console.warn,
  prefix = typeof EXACT_RELEASE_STATE === "string" && EXACT_RELEASE_STATE ? EXACT_RELEASE_STATE : "exact.state.",
) {
  const key = name.startsWith("exact.state.") ? prefix + name.slice("exact.state.".length) : "exact.secret." + name,
    write = () => value == null || String(value).startsWith("exact.key:mem:") ? storage.removeItem(key) : storage.setItem(key, value);
  try {
    try {
      write();
    } catch (e) {
      if (name.startsWith("exact.kept.") || name.startsWith(WINDOW_STATE) || !/quota/i.test(e?.name ?? "")) {
        throw e;
      }
      const aside = Array.from({ length: storage.length }, (_, i) => storage.key(i)).filter((k) => k?.startsWith("exact.secret.exact.kept.")).map((k) => [k, storage.getItem(k)]);
      for (const [k] of aside) {
        storage.removeItem(k);
      }
      try {
        write();
      } catch (again) {
        for (const [k, v] of aside) {
          try {
            storage.setItem(k, v);
          } catch {}
        }
        throw again;
      }
    }
  } catch (e) {
    warn("exact: store", name, String(e));
    return false;
  }
  return true;
}
/** Failed writes retry under the shared lease, against their original durable value. */ export function pageStore(
  load,
  storage = name => name.startsWith(WINDOW_STATE) ? sessionStorage : localStorage,
  warn = console.warn,
  locks = globalThis.navigator?.locks,
  prefix = typeof EXACT_RELEASE_STATE === "string" && EXACT_RELEASE_STATE ? EXACT_RELEASE_STATE : "exact.state.",
) {
  const pending = new Map(), ephemeral = new Map();
  const storageKey = name => name.startsWith("exact.state.") ? prefix + name.slice("exact.state.".length) : "exact.secret." + name;
  const track = (name, value) => {
    if (!name.startsWith(WINDOW_STATE) && typeof value === "string" && value.startsWith("exact.key:mem:")) ephemeral.set(name, value);
    else ephemeral.delete(name);
  };
  return {
    discard(name, value) {
      pending.delete(name);
      if (arguments.length > 1) track(name, value);
    },
    // Another tab or frame wrote `name` in `localStorage` or, `windowScoped`, `sessionStorage`, or with a null `name`
    // cleared it. That write is newer than a failed one of this page's to the same key, which is let go with its retry
    // whatever the key holds now: `owed` cannot tell when the other tab put back the value seen at the failure.
    heard(name, windowScoped) {
      if (!windowScoped) {
        if (name == null) ephemeral.clear();
        else ephemeral.delete(name);
      }
      for (const [pendingName, entry] of pending) {
        const named = name == null ? pendingName.startsWith(WINDOW_STATE) === windowScoped : pendingName === name;
        if (named && Object.hasOwn(entry, "before")) pending.delete(pendingName);
      }
    },
    // The writes to `localStorage` or, `windowScoped`, `sessionStorage` that failed and are owed still, as
    // `[name, value]` (a null value removes): each while its key holds what it held at the failure, as `flush` retries
    // it, so another tab's write to some other key leaves the choice on screen. A newer value there supersedes it, and
    // its retry is let go. Unpersisted in-memory key handles stay live in this page across unrelated peer events.
    owed(windowScoped) {
      const owed = [];
      if (!windowScoped) for (const [name, value] of ephemeral) owed.push([name, value]);
      for (const [name, entry] of pending) {
        if (name.startsWith(WINDOW_STATE) !== windowScoped || !Object.hasOwn(entry, "before")) continue;
        const key = storageKey(name);
        if (storage(name).getItem(key) === entry.before) owed.push([name, entry.value]);
        else pending.delete(name);
      }
      return owed;
    },
    set(name, value) {
      track(name, value);
      pending.set(name, {
        value,
        warned: false
      });
    },
    flush() {
      const jobs = [];
      for (const [name, entry] of pending) {
        const key = storageKey(name), live = () => pending.get(name) === entry;
        const report = (...line) => {
          if (!entry.warned) {
            entry.warned = true;
            warn(...line);
          }
        }, failed = (e) => {
          if (live()) {
            if (!Object.hasOwn(entry, "before")) {
              pending.delete(name);
            }
            report("exact: store", name, String(e));
          }
        };
        const write = () => {
          try {
            const disk = storage(name), before = disk.getItem(key);
            if (Object.hasOwn(entry, "before") && entry.before !== before) {
              pending.delete(name);
              return;
            }
            entry.before = before;
            if (storeInPage(disk, name, entry.value, report, prefix)) {
              pending.delete(name);
            }
          } catch (e) {
            failed(e);
          }
        };
        if (Object.hasOwn(entry, "before")) {
          entry.retry ??= load("./storage-environment.js", "retrySecretWrite").then((retry) => retry(key, live, write, locks)).catch(failed).finally(() => {
            delete entry.retry;
          });
          jobs.push(entry.retry);
        } else {
          write();
        }
      }
      return Promise.all(jobs);
    }
  };
}
