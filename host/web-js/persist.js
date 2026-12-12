// Persisted state (LLP 1116 D5) lives in the page's `localStorage`.
// `persist window` uses `sessionStorage` and adds "#window." to the key.
// The encoding is the runner's (runner/src/runner/persist.rs): JSON text, a
// finite number as JSON's (-0 as `-0`), an option as `null` or its value, a
// list as an array. Read as the slot is made, before the first commit; a key
// absent at launch stays absent until a standing commit leaves the slot at
// another storable value, and from then on every standing value is stored.
// Types are the emitter's `surface_type_json`: "n", "s", "b", ["e", members]
// for an enum, ["?", t], ["[", t].
import { After, statePrefix, W, recommit, say, Origin, usePersistCommit, deferForReplacement, Writes } from './rt.js';

const LIMIT = 16384, APP = statePrefix(), WINDOW = APP + '#window.', Kept = [], Initial = new Map(), BootRead = new Map(), PeerEvents = new Map();
// A kept slot's value before its first encoding (`encoding`).
const UNENCODED = Symbol();
const UTF8 = new TextEncoder();
const bytes = text => UTF8.encode(text).length;
// Every UTF-16 code unit encodes to at most 3 UTF-8 bytes, so short strings skip TextEncoder.
const overLimit = text => (text.length * 3 > LIMIT ? bytes(text) : 0);
// A type as the runner's journal names it (`type_name`, runner/src/runner/persist.rs).
const name = t => typeof t === 'string' ? { n: 'number', s: 'string', b: 'bool' }[t]
  : t[0] === 'e' ? `enum<${t[1].map(m => JSON.stringify(m)).join(', ')}>` : t[0] === '?' ? `option<${name(t[1])}>` : `${name(t[1])}[]`;
// Dev-checkpoint metadata (`devPersist`) is carried only outside production:
// 0 = resting at current value, string = resting at earlier rest text, 1 = absent with failed write,
// { r: [area, key], o?: observed, w?: rest } = pending removal, { s: [area, key, saved?] } = last observed stored text.
const isRemoval = v => typeof v === 'object' && v !== null && !!v.r;
const isStored = v => typeof v === 'object' && v !== null && !!v.s;
const hasForeignRemoval = k => isRemoval(k.s.n.devPersist) && (k.s.n.devPersist.r[0] !== k.area || k.s.n.devPersist.r[1] !== k.key);
const devStored = (area, key, text) => ({ s: overLimit(text) > LIMIT ? [area, key] : [area, key, text] });
const setDevState = k => {
  if (isRemoval(k.s.n.devPersist)) return;
  k.s.n.devPersist = k.rest !== undefined
    ? (k.restSize <= LIMIT && encoding(k) !== k.rest ? k.rest : 0)
    : k.last === null ? 1
    : k.saved != null ? devStored(k.area, k.key, k.saved) : undefined;
};
// `saved` is the last observed storage value (null means absent, undefined means unread).
// `last` can also suppress a repeated attempt to store an oversized value.
const leaveRest = k => {
  if (k.rest === undefined) return;
  k.rest = undefined;
  k.restSize = 0;
  k.oversized = null;
  k.unread = false;
  if (!globalThis.__exactProduction && !hasForeignRemoval(k)) {
    k.s.n.devPersist = k.last === null ? 1 : k.saved != null ? devStored(k.area, k.key, k.saved) : undefined;
  }
};

/** `v`, parsed JSON, as a value of type `t`; `undefined` when it is not one. */
function revive(v, t) {
  // Match `Value::conforms` (plan/src/value.rs) and `sig` (resources.js): persisted numbers are finite.
  if (t === 'n') return typeof v === 'number' && Number.isFinite(v) ? v : undefined;
  if (t === 's') return typeof v === 'string' ? v : undefined;
  if (t === 'b') return typeof v === 'boolean' ? v : undefined;
  // A member a later version of the app dropped does not fit, as the runner's `conforms` has it.
  if (t[0] === 'e') return typeof v === 'string' && t[1].includes(v) ? v : undefined;
  if (t[0] === '?') return v === null ? null : revive(v, t[1]);
  if (t[0] !== '[' || !Array.isArray(v)) return undefined;
  const out = v.map(x => revive(x, t[1]));
  return out.includes(undefined) ? undefined : out;
}

function decode(text, t) {
  try { if (overLimit(text) <= LIMIT) return revive(JSON.parse(text), t); } catch {}
}

function encode(v, t) {
  if (t === 'n') return Object.is(v, -0) ? '-0' : JSON.stringify(v);
  if (typeof t === 'string' || t[0] === 'e') return JSON.stringify(v);
  if (t[0] === '?') return v == null ? 'null' : encode(v, t[1]);
  return `[${v.map(x => encode(x, t[1])).join(',')}]`;
}

// A later write in the same commit supersedes an earlier storage operation.
function onCommitted(writes) {
  for (let i = writes.length; writes.persisted?.size && i > 0;) {
    const [n, , publish] = writes[--i];
    if (writes.persisted.delete(n)) publish?.();
  }
  flush();
}

function persistedWrite(k, value, publish) {
  W(k.s, value);
  Writes.at(-1)[2] = publish;
  (Writes.persisted ??= new Set()).add(k.s.n);
}

/** Persisted slot `slot`'s first value: the stored one where it fits type `t`, else `initial`. */
export function stored(slot, initial, t, windowScoped = false) {
  Initial.set(slot, initial);
  const key = (windowScoped ? WINDOW : APP) + slot;
  let text = null;
  BootRead.delete(key);
  try {
    text = windowScoped ? sessionStorage.getItem(key) : localStorage.getItem(key);
    BootRead.set(key, text);
  } catch {}
  if (text == null) return initial;
  const v = decode(text, t);
  if (v !== undefined) return v;
  say(`persisted state ${slot}: the stored value does not fit ${name(t)}: the initial value stands`);
  return initial;
}

/** Keep signal `s` (persisted slot `slot` of type `t`) in the store; a key absent at launch stays absent until it changes. */
export function keep(s, slot, t, windowScoped = false) {
  const area = windowScoped ? 'sessionStorage' : 'localStorage', key = (windowScoped ? WINDOW : APP) + slot;
  const carried = !globalThis.__exactProduction ? s.n.devPersistCarried : undefined;
  if (!globalThis.__exactProduction) delete s.n.devPersistCarried;
  const bootRead = BootRead.get(key);
  BootRead.delete(key);
  let last = null, saved = bootRead, absent = bootRead === null, unread = false;
  try {
    last = saved = globalThis[area].getItem(key) ?? null;
    absent = last == null;
  } catch {
    if (bootRead === undefined) { absent = true; unread = true; }
  }
  if (carried === undefined && bootRead != null && saved === null) s.n.v = Initial.get(slot);
  let rest, restSize = 0;
  if (absent && carried !== 1) {
    const carriedSize = typeof carried === 'string' ? overLimit(carried) : LIMIT + 1;
    rest = carriedSize <= LIMIT ? carried : encode(s.n.v, t);
    restSize = carriedSize <= LIMIT ? carriedSize : overLimit(rest);
  } else {
    unread = false;
  }
  const k = { s, slot, t, area, key, last, saved, rest, restSize, unread, oversized: null, failed: null, encoded: UNENCODED, text: null };
  Kept.push(k);
  if (Kept.length === 1) {
    usePersistCommit(onCommitted);
    After.push(retryPeers);
    globalThis.addEventListener?.('storage', peer);
    globalThis.addEventListener?.('pageshow', e => {
      if (!e.persisted) return;
      for (const k of Kept) (PeerEvents.get(k.area) ?? PeerEvents.set(k.area, new Set()).get(k.area)).add(undefined);
      retryPeers();
    });
  }
  if (!globalThis.__exactProduction) {
    k.s.n.devPersist = rest !== undefined
      ? (restSize <= LIMIT && typeof carried === 'string' && encode(s.n.v, t) !== rest ? rest : 0)
      : last === null && carried === 1 ? 1
      : saved != null ? devStored(area, key, saved) : undefined;
    if (isRemoval(carried)) {
      // The replacement reads the store before deciding whether the old reset still applies.
      const [remArea, remKey] = carried.r;
      const observed = carried.o;
      if (remArea === area && remKey === key) {
        if (saved === undefined || saved === null || saved === observed) {
          const hadOversized = Object.hasOwn(carried, 'w');
          if (!hadOversized) s.n.v = Initial.get(slot);
          rememberAbsent(k);
          if (hadOversized) {
            const carriedRest = typeof carried.w === 'string' ? overLimit(carried.w) : LIMIT + 1;
            if (carriedRest <= LIMIT) { k.rest = carried.w; k.restSize = carriedRest; }
            k.oversized = encoding(k);
            k.s.n.devPersist = k.restSize <= LIMIT && k.oversized !== k.rest ? k.rest : 0;
          }
          if (saved !== null) queueRemoval(k, observed, remArea, remKey, hadOversized ? carried.w : undefined);
        } else {
          const current = decode(saved, t);
          s.n.v = current === undefined ? Initial.get(slot) : current;
          if (current !== undefined) k.last = encode(s.n.v, t);
          k.s.n.devPersist = devStored(area, key, saved);
        }
      } else {
        // The slot moved between `persist` and `persist window`: keep the new target's own state and retry the old key.
        if (saved != null) {
          const current = decode(saved, t);
          s.n.v = current === undefined ? Initial.get(slot) : current;
          if (current !== undefined) k.last = encode(s.n.v, t);
        } else {
          s.n.v = Initial.get(slot);
          if (saved === null) rememberAbsent(k);
          else { k.rest = encode(s.n.v, t); k.restSize = overLimit(k.rest); }
        }
        let oldSaved;
        try { oldSaved = globalThis[remArea].getItem(remKey) ?? null; } catch {}
        if (oldSaved === undefined || (oldSaved !== null && oldSaved === observed))
          queueRemoval(k, observed, remArea, remKey);
      }
    } else if (isStored(carried) && carried.s[0] === area && carried.s[1] === key) {
      if (saved === null) {
        // A peer removed the key after the old tab froze its checkpoint.
        s.n.v = Initial.get(slot);
        rememberAbsent(k);
      } else if (saved != null && carried.s.length > 2 && saved !== carried.s[2]) {
        const current = decode(saved, t);
        s.n.v = current === undefined ? Initial.get(slot) : current;
        if (current !== undefined) k.last = encode(s.n.v, t);
      }
    }
  }
}

function rememberAbsent(k) {
  k.last = k.oversized = k.failed = null;
  k.peerSeen = undefined;
  k.unread = false;
  k.rest = encode(Initial.get(k.slot), k.t);
  k.restSize = overLimit(k.rest);
  if (!globalThis.__exactProduction && !hasForeignRemoval(k)) k.s.n.devPersist = 0;
}

function reset(k, publish) {
  persistedWrite(k, Initial.get(k.slot), () => {
    rememberAbsent(k);
    publish();
  });
}

function remove(k, retry, entry = k) {
  try {
    const area = globalThis[entry.area];
    if (retry) {
      const text = area.getItem(entry.key);
      if (text !== null && text !== entry.observed) return null;
      if (text !== null) area.removeItem(entry.key);
    } else area.removeItem(entry.key);
    if (globalThis.__exactProduction || (entry.area === k.area && entry.key === k.key)) k.saved = null;
    return true;
  } catch (e) {
    if (!retry) say(`persisted state ${k.slot}: removal failed: ${e}`);
    return false;
  }
}

let removals;
function queueRemoval(k, observed, area = k.area, key = k.key, rest) {
  if (!removals) { removals = new Map(); After.push(retryRemovals); }
  removals.set(k, { area, key, observed });
  if (!globalThis.__exactProduction) {
    const marker = { r: [area, key] };
    if (observed !== undefined && (observed === null || overLimit(observed) <= LIMIT)) marker.o = observed;
    if (rest !== undefined) marker.w = rest;
    k.s.n.devPersist = marker;
  }
}

function retryRemovals() {
  for (const [k, entry] of removals) {
    const same = globalThis.__exactProduction || (entry.area === k.area && entry.key === k.key);
    const removed = (same && k.rest === undefined) || remove(k, true, entry);
    if (removed === false) continue;
    removals.delete(k);
    if (!globalThis.__exactProduction && removed && isRemoval(k.s.n.devPersist)) {
      k.s.n.devPersist = undefined;
      setDevState(k);
    }
  }
}

/** Remove the key only if the action's write and settlement stand. */
export function forget(slot) {
  const k = Kept.find(k => k.slot === slot);
  if (!k) throw new Error(`forget ${slot}: missing persisted slot`);
  reset(k, () => {
    if (remove(k, false)) {
      if (globalThis.__exactProduction || !hasForeignRemoval(k)) removals?.delete(k);
    } else queueRemoval(k, k.saved);
  });
}

/** Read the storage area as it stands, since one commit can change several keys (LLP 1030.004 D2). */
function peer(e) {
  const k = Kept.find(k => {
    if (e.key != null && k.key !== e.key) return false;
    try { return globalThis[k.area] === e.storageArea; } catch { return false; }
  });
  if (!k) return;
  if (!PeerEvents.has(k.area)) PeerEvents.set(k.area, new Set());
  PeerEvents.get(k.area).add(e.key);
  reconcile(k.area);
}

function retryPeers() {
  for (const area of [...PeerEvents.keys()]) reconcile(area);
}

function reconcile(area) {
  if (deferForReplacement(() => reconcile(area))) return;
  const events = PeerEvents.get(area);
  if (!events) return;
  const changes = [], rejected = [];
  for (const k of Kept) {
    if (k.area !== area) continue;
    let text;
    try { text = globalThis[area].getItem(k.key); }
    catch (e) {
      say(`persisted state ${k.slot}: peer read failed: ${e}`);
      return;
    }
    const signaled = events.has(null) || events.has(k.key);
    // The key an event names is its own news, though its value was refused before.
    if (k.peerSeen === text && !signaled) { rejected.push([k, text]); continue; }
    k.peerSeen = undefined;
    if (text !== null) {
      if (text === k.saved && (!signaled || (text === k.last && k.failed === null))) continue;
      const value = decode(text, k.t);
      if (value !== undefined) changes.push([k, text, value]);
    } else if (k.saved != null || (signaled &&
        (k.saved === undefined || k.rest === undefined || !Object.is(k.s.n.v, Initial.get(k.slot))))) {
      changes.push([k, null]);
    }
  }
  PeerEvents.delete(area);
  if (!changes.length) return;
  const apply = batch => recommit(() => {
    for (const [k, text, value] of batch) {
      // Remember the observed bytes even if a derive refuses the update.
      k.saved = k.peerSeen = text;
      if (!globalThis.__exactProduction && text !== null && k.rest === undefined && !isRemoval(k.s.n.devPersist))
        k.s.n.devPersist = devStored(k.area, k.key, text);
      if (text === null) reset(k, () => { k.saved = null; });
      else persistedWrite(k, value, () => {
        k.last = encode(value, k.t);
        k.peerSeen = undefined;
        k.failed = null;
        leaveRest(k);
        if (!globalThis.__exactProduction && !hasForeignRemoval(k)) setDevState(k);
      });
    }
  }, "another tab's persisted state");
  // Two changes from one writer can arrive separately and only work together, so a change refused earlier is
  // tried again with every later one before the later ones are tried alone.
  const retried = rejected.map(([k, text]) => [k, text, text === null ? undefined : decode(text, k.t)]);
  Origin.asNone(() => {
    if (!retried.length || apply([...changes, ...retried]) === false) apply(changes);
  });
}

// The slot's value as stored. A value is never changed in place (a write that changes it makes a new one, shape.js
// `eq`), so one a commit left as it was is not encoded again: a long persisted list costs a keystroke nothing.
function encoding(k) {
  if (!Object.is(k.s.n.v, k.encoded)) {
    k.encoded = k.s.n.v;
    k.text = encode(k.encoded, k.t);
  }
  return k.text;
}

function flush() {
  for (const k of Kept) {
    const text = encoding(k);
    if (text === k.failed) {
      // The storage event for a newer choice or removal may still be queued.
      try {
        const current = globalThis[k.area].getItem(k.key) ?? null;
        if (k.saved !== undefined && current !== k.saved && (current === null || decode(current, k.t) !== undefined)) continue;
      }
      catch { continue; }
    } else k.failed = null;
    if (text === k.last) continue;
    if (text === k.oversized) continue;
    k.oversized = null;
    if (k.unread) {
      let existing;
      try { existing = globalThis[k.area].getItem(k.key) ?? null; } catch {
        if (text === k.rest && k.restSize <= LIMIT) continue;
      }
      if (existing !== undefined) {
        k.saved = existing;
        k.unread = false;
        if (existing !== null) leaveRest(k);
      }
    }
    if (!globalThis.__exactProduction && text === k.rest && isRemoval(k.s.n.devPersist)) {
      delete k.s.n.devPersist.w;
      continue;
    }
    if (text === k.rest && k.restSize <= LIMIT) {
      if (!globalThis.__exactProduction) k.s.n.devPersist = 0;
      continue;
    }
    const size = text === k.rest ? k.restSize : overLimit(text);
    if (size > LIMIT) {
      say(`persisted state ${k.slot}: ${size} bytes is over the ${LIMIT} a persisted value may hold: not kept (the store keeps its last value)`);
      // This tab's new value supersedes a peer's refused one.
      k.peerSeen = undefined;
      if (k.rest === undefined) k.last = text;
      else {
        k.oversized = text;
        if (!globalThis.__exactProduction) {
          const rest = k.restSize <= LIMIT && text !== k.rest ? k.rest : 0;
          if (isRemoval(k.s.n.devPersist)) k.s.n.devPersist.w = rest;
          else k.s.n.devPersist = rest;
        }
      }
      continue;
    }
    leaveRest(k);
    try {
      globalThis[k.area].setItem(k.key, text);
      k.last = k.saved = text;
      k.peerSeen = undefined;
      k.failed = null;
      if (!globalThis.__exactProduction && !hasForeignRemoval(k)) setDevState(k);
      say(`store ${k.key}`);
    } catch (e) {
      if (!globalThis.__exactProduction && k.last === null && !hasForeignRemoval(k)) k.s.n.devPersist = 1;
      if (k.failed !== text) { k.failed = text; say(`persisted state ${k.slot}: write failed: ${e}`); }
    }
  }
}
