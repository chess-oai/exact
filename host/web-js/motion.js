// The JS target's motion capability (LLP 1071 §7): springs, holds, swipes
// and a pan's release velocity. A chunk fetched after the first painted
// frame by a plan that uses motion, as the wasm host's motion piece is:
// the engine is `motion.wasm` (host/web-js/motion, the one `exact_motion`
// Engine), the page's half is the web host's own `motion-glue.js`, unchanged,
// and this file is the runner's half between them: the kernel's motion seam
// (each registered node's targets and `transition` at every commit, rt.js
// `mo`), the holds `motion-glue.js` asks for, and the actions they end in.
import { carry, inertAncestor, readRootFontSize, watchRootFontSize } from './navigation.js';
import { motionController } from './motion-glue.js';
import { transformDrags } from './transform.js';
import { arrangeDrags } from './arrange.js';
import { dragTarget } from './drag-target.js';

export async function engine({ clock, wall, views, viewId, hooks, say, inflight }) {
  const bytes = globalThis.__files ? globalThis.__files('motion.wasm') : await fetch(new URL('motion.wasm', document.baseURI)).then(r => r.arrayBuffer());
  const made = await WebAssembly.instantiate(bytes, {}), w = (made.instance ?? made).exports;
  const enc = new TextEncoder();
  const put = text => { const b = enc.encode(text), p = w.m_in(b.length); new Uint8Array(w.memory.buffer, p, b.length).set(b); return b.length; };
  // The page's clock: the driver's under the agent, else the runtime's wall.
  const now = () => clock.agent ? clock.now : Math.max(clock.now, wall());
  const PROPS = ['translate', 'scale', 'rotate', 'opacity', 'height'];
  // A spring a commit begins waits for the browser's ready time, on the
  // page's clock (LLP 1003.001 D9); none waits while the page is hidden or
  // frozen, when nothing is presented.
  if (!clock.agent) {
    w.m_start_on_frame(1);
    let frozen = false;
    const presentable = () => { w.m_presentable(document.visibilityState !== 'hidden' && !frozen ? 1 : 0); applyBatch(ops(lower())); };
    document.addEventListener('visibilitychange', presentable);
    for (const name of ['freeze', 'resume']) document.addEventListener(name, () => { frozen = name === 'freeze'; presentable(); });
    if (document.visibilityState === 'hidden') w.m_presentable(0);
  }
  // The engine's lowered ops (Motion::lower's numbers) as the wasm host's
  // batch writes them: a spring's frames (`animate` with `at`, ms), a held
  // spring's (`held`, with its release's `due`, ms), or a cancel.
  const lower = () => {
    const n = w.m_lower(now() / 1000), f = new Float64Array(w.memory.buffer, w.m_out(), n), out = [];
    for (let i = 0; i < n;) {
      const [kind, id, p] = [f[i], f[i + 1], PROPS[f[i + 2]]];
      if (kind === 2) { out.push({ op: 'animate', id, property: p, delay: 0, duration: 0, values: [] }); i += 3; continue; }
      const k = f[i + 6], values = [];
      // Four numbers per frame: translation lengths/percentages or rotation angle/axis.
      for (let j = 0, at = i + 7; j < k; j++, at += 4) values.push(p === 'translate' ? (f[at + 2] || f[at + 3] ? [f[at], f[at + 1], f[at + 2], f[at + 3]] : [f[at], f[at + 1]]) : p === 'scale' ? [f[at], f[at + 1]] : p === 'rotate' ? [f[at], f[at + 1], f[at + 2], f[at + 3]] : f[at]);
      out.push(kind === 3 ? { op: 'animate', id, property: p, held: true, due: f[i + 3] * 1000, delay: f[i + 4] * 1000, duration: f[i + 5] * 1000, values } : { op: 'animate', id, property: p, at: f[i + 3] * 1000, delay: f[i + 4] * 1000, duration: f[i + 5] * 1000, values });
      i += 7 + 4 * k;
    }
    return out;
  };
  // Each registered node's last facts: its transition text and targets, and
  // the authored inline style while motion-glue holds it (`authored`).
  const nodes = new Map(), authored = new Map(), holds = new Map();
  const held = view => [...holds.values()].includes(view);
  const ended = serial => { const view = holds.get(serial); holds.delete(serial); if (!held(view)) authored.delete(view); };
  // `[translate, scale, rotate, opacity, transition, velocity, height?, drag?]` as the plan binds them:
  // translate is lengths in px, rem, viewport units, and percentages of the box,
  // CSS math included (`exact_motion::length`), rotate angle and axis; a value
  // the row refuses is the row's initial one.
  const num = (v, d) => { const n = typeof v === 'number' ? v : parseFloat(v); return Number.isFinite(n) ? n : d; };
  function pixelHeight(value) {
    if (typeof value === 'string') {
      const token = /^([+-]?(?:\d*\.\d+|\d+))((?:e[+-]?\d+)?)(px)?$/i.exec(value.trim());
      if (!token || (!token[3] && /[1-9]/.test(token[1]))) return null;
      value = Number(token[1] + token[2]);
    }
    return Number.isFinite(value) && value >= 0 && value <= 3.4028234663852886e38 ? Math.fround(value) : null;
  }
  const rootPx = () => readRootFontSize();
  const vpDim = v => (Number.isFinite(v) && v >= 0 ? v : 0);
  const vpSize = () => [vpDim(globalThis.innerWidth), vpDim(globalThis.innerHeight)];
  let lastRootPx = rootPx(), [lastVpW, lastVpH] = vpSize(), stopRem = null, watchingVp = false;
  const notifyAgentMotion = () => {
    if (clock.agent) (globalThis.exact.onMotionUpdate ?? globalThis.exact.holdEarly)?.();
  };
  const syncEnv = () => {
    const nextRoot = rootPx(), [nextW, nextH] = vpSize();
    let any = false;
    for (const [id, n] of nodes) {
      if (!n.envFlags) continue;
      const remMoved = (n.envFlags & 2) && n.envRoot !== nextRoot;
      const vpMoved = (n.envFlags & 4) && (n.envW !== nextW || n.envH !== nextH);
      if (remMoved || vpMoved) {
        observe(id, n.envArgs, nextRoot, nextW, nextH);
        any = true;
      }
    }
    if (any) {
      applyBatch(ops(lower()));
      notifyAgentMotion();
    }
    if (nextRoot !== lastRootPx || nextW !== lastVpW || nextH !== lastVpH) {
      lastRootPx = nextRoot;
      lastVpW = nextW;
      lastVpH = nextH;
      api.followTimelines();
    }
  };
  const watchRem = () => {
    if (!stopRem) stopRem = watchRootFontSize(syncEnv);
  };
  const stopRemWatch = () => {
    for (const n of nodes.values()) if (n.envFlags & 2) return;
    stopRem?.();
    stopRem = null;
  };
  const watchVp = () => {
    if (!watchingVp && typeof addEventListener === 'function') {
      watchingVp = true;
      addEventListener('resize', syncEnv);
    }
  };
  const stopVpWatch = () => {
    if (!watchingVp) return;
    for (const n of nodes.values()) if (n.envFlags & 4) return;
    watchingVp = false;
    removeEventListener('resize', syncEnv);
  };
  const observe = (id, args, resolvedRoot = null, resolvedW = null, resolvedH = null) => {
    let n = nodes.get(id);
    if (!n) nodes.set(id, n = {});
    const rPx = resolvedRoot ?? rootPx();
    const vpW = resolvedW ?? vpDim(globalThis.innerWidth);
    const vpH = resolvedH ?? vpDim(globalThis.innerHeight);
    let mediaFlag = 0;
    const val = a => (typeof a === 'function' ? (mediaFlag = 4, a(vpW)) : a);
    const tr = val(args[0]), scale = val(args[1]), rotate = val(args[2]), opacity = val(args[3]), transition = val(args[4]), velocity = val(args[5]), height = val(args[6]), drag = args[7];
    const trKind = typeof tr === 'string' ? w.m_translate(put(tr), rPx, vpW, vpH) : 0;
    const [x, y, px, py] = trKind ? [0, 1, 2, 3].map(i => w.m_scratch(i)) : [0, 0, 0, 0];
    const prevFlags = n.envFlags ?? 0;
    const envFlags = (trKind & 6) | mediaFlag;
    n.envFlags = envFlags;
    if (envFlags) {
      n.envArgs = args;
      n.envRoot = rPx;
      n.envW = vpW;
      n.envH = vpH;
      if (envFlags & 2) watchRem();
      if (envFlags & 4) watchVp();
    } else if (prevFlags) {
      n.envArgs = null;
      n.envRoot = null;
      n.envW = null;
      n.envH = null;
    }
    if ((prevFlags & 2) && !(envFlags & 2)) stopRemWatch();
    if ((prevFlags & 4) && !(envFlags & 4)) stopVpWatch();
    const [sx, sy] = w.m_scale(put(String(scale ?? 1))) ? [w.m_scratch(0), w.m_scratch(1)] : [1, 1];
    if (n.transition !== transition) { n.transition = transition; if (!w.m_transitions(id, put(transition ?? '')) && transition) say(`motion: transition ${JSON.stringify(transition)} refused`); }
    if (height !== undefined || heights.has(id)) {
      const px = pixelHeight(height);
      const h = heights.get(id);
      if (h) h.px = px;
      else {
        const h = { px, drag, sent: null };
        heights.set(id, h);
        syncHeight(id, h);
      }
    }
    const speed = typeof velocity === 'string' ? velocity.trim().split(/\s+/).map(v => /^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i.test(v) ? Math.fround(Number(v)) : NaN) : [];
    const supplied = speed.length === 2 && speed.every(Number.isFinite);
    const cleared = velocity == null || typeof velocity === 'string' && (!velocity.trim() || velocity.trim().toLowerCase() === 'unset');
    if (!cleared && !supplied && n.velocity !== velocity) say(`motion: -exact-translate-velocity ${JSON.stringify(velocity)} refused`);
    n.velocity = velocity;
    if (!w.m_observe(id, x, y, px, py, sx, sy, put(String(rotate ?? 0)), num(opacity, 1), supplied ? 1 : 0, supplied ? speed[0] : 0, supplied ? speed[1] : 0, now() / 1000)) say(`motion: targets for #${id} refused`);
  };
  const ops = list => ({ ops: list, timers: false });
  const applyBatch = batch => {
    for (const op of batch?.ops ?? []) {
      if (op.op === 'animate') api.animate(op);
      else if (op.op === 'retire-motion') api.retire(op.id, op.property, op.token, op.runtime);
      else if (op.op === 'reorder-state') A.controller.state(op);
    }
  };
  const serial = token => Number(token ?? 0);
  const replyEnd = (facts, mode) => {
    const r = w.m_end(serial(facts.token), facts.x ?? 0, facts.y ?? 0, mode, facts.now / 1000);
    if (r === 2) return { error: 'invalid release' };
    if (r !== 2) { ended(serial(facts.token)); T.ended(serial(facts.token)); }
    return { accepted: r === 1, batch: ops(lower()) };
  };
  // What `motion-glue.js` asks (`host/web/src/abi.rs` `motion`, answered here).
  const request = facts => {
    switch (facts.op) {
      case 'gesture': return { knee: w.m_gesture(0), resistance: w.m_gesture(1), edge: w.m_gesture(2), slop: w.m_gesture(3) };
      case 'begin': {
        const p = PROPS.indexOf(facts.property), el = views.get(facts.view);
        if (facts.property === 'height' && facts.view !== owner) return { accepted: false };
        if (el && !authored.has(facts.view)) authored.set(facts.view, el.style.cssText);
        const s = w.m_begin(facts.view, p, facts.x, facts.y, facts.now / 1000);
        if (!s) { if (!held(facts.view)) authored.delete(facts.view); return { accepted: false }; }
        holds.set(s, facts.view);
        if (facts.property === 'height') heights.get(owner).hold = s;
        // Taking over cancels whatever played the property (Host::begin_hold).
        return { token: String(s), value: [w.m_scratch(0), w.m_scratch(1)], batch: ops([...lower(), { op: 'animate', id: facts.view, property: facts.property, delay: 0, duration: 0, values: [] }]) };
      }
      case 'move': return w.m_update(serial(facts.token), facts.x, facts.y, facts.now / 1000) ? { accepted: true, batch: ops(lower()) } : { accepted: false };
      case 'track': return { accepted: !!w.m_track(serial(facts.token), facts.x, facts.y, facts.now / 1000) };
      case 'live': return { accepted: w.m_held(serial(facts.token)) > 0 };
      case 'release': return replyEnd(facts, 0);
      case 'cancel': return replyEnd(facts, 1);
      case 'release-measured': return replyEnd(facts, 2);
      // A swipe past the knee: the held node's `swiperight`, or `swipeleft`
      // for an offset `x` to the left, while its hold still owns the
      // presentation (Host::dispatch_held).
      case 'action': {
        const node = w.m_held(serial(facts.token));
        if (!node || w.m_scratch(0) !== 0 || !(facts.now >= 0)) return { accepted: false };
        const swipe = facts.x > 0 ? views.get(node)?.$swipe : facts.x < 0 ? views.get(node)?.$swipeleft : null;
        if (!swipe) return { accepted: false };
        swipe();
        return { accepted: true, committed: true, batch: ops(lower()) };
      }
      // A height drag (host/web/src/height_drag.rs): the handle's binding
      // names the owner it holds; its action runs at the height shown and
      // the engine's velocity over the heights shown (LLP 1057.001 §3).
      case 'height-begin': {
        const b = handles.get(facts.view);
        if (!b || b.target == null || b.target !== owner) return { accepted: false };
        const el = views.get(b.target);
        if (el && !authored.has(b.target)) authored.set(b.target, el.style.cssText);
        const s = w.m_begin(b.target, 4, facts.x, 0, facts.now / 1000);
        if (!s) { if (!held(b.target)) authored.delete(b.target); return { accepted: false }; }
        holds.set(s, b.target);
        heights.get(owner).hold = s;
        return { token: String(s), target: b.target, value: [w.m_scratch(0), w.m_scratch(1)], batch: ops([...lower(), { op: 'animate', id: b.target, property: 'height', delay: 0, duration: 0, values: [] }]) };
      }
      case 'height-action': {
        const b = handles.get(facts.view), s = serial(facts.token);
        if (!b || w.m_held(s) !== b.target || w.m_scratch(0) !== 4 || !b.el.$heightrelease) return { accepted: false };
        if (!w.m_update(s, facts.x, 0, facts.now / 1000)) return { accepted: false };
        w.m_measured(s, facts.now / 1000);
        b.el.$heightrelease(facts.x, w.m_scratch(0));
        return { accepted: true, batch: ops(lower()) };
      }
      case 'height-owner': case 'clear-height-owner': return { accepted: false };
      case 'transform-geometry': case 'transform-invalidate': case 'transform-begin': case 'transform-move': case 'transform-action': return T.request(facts);
      case 'reorder-begin': case 'reorder-preview': case 'reorder-terminal': case 'reorder-cancel': case 'reorder-rebase': case 'reorder-finish': return A.request(facts);
      // A held spring's ready time (`x`, ms) and the deadline's release (LLP 1003.001 D9).
      case 'present': return w.m_present(facts.view, PROPS.indexOf(facts.property), facts.x / 1000) ? { accepted: true, batch: ops(lower()) } : { accepted: false };
      case 'release-overdue': w.m_release_overdue(facts.now / 1000); return { accepted: true, batch: ops(lower()) };
      case 'pan-sample': w.m_pan_sample(facts.view, facts.token ? 1 : 0, facts.x, facts.y, facts.now); return { accepted: true };
      case 'pan-velocity': w.m_pan_release(facts.view, facts.now); return { vx: w.m_scratch(0), vy: w.m_scratch(1) };
      default: return { error: `${facts.op} is not in the JS target's motion` };
    }
  };
  // Height drags: each handle and the owner its `heightDragFor` names, and
  // the one owner a drag may hold (Host::reconcile_height_drags: the
  // first valid target, never stolen by a second).
  const handles = new Map(), heights = new Map();
  let owner = null;
  const eligible = el => el?.isConnected && !inertAncestor(el) && !el.closest('[disabled]') && el.getClientRects().length > 0;
  function reconcileHeights() {
    for (const b of handles.values()) {
      const target = dragTarget(b.el, 'heightdragfor');
      b.target = target ? viewId(target) : null;
    }
    const valid = t => heights.get(t)?.drag && heights.get(t).px != null && eligible(views.get(t)) && getComputedStyle(views.get(t)).boxSizing === 'border-box';
    const targets = [...handles.values()].filter(b => eligible(b.el)).map(b => b.target).filter(t => t != null && valid(t));
    const next = owner != null && targets.includes(owner) ? owner : targets[0] ?? null;
    if (next !== owner) {
      const h = heights.get(owner);
      if (h && (h.hold || h.drag === 'drag')) {
        if (w.m_unheight(owner)) api.retire(owner, 'height');
        h.sent = null; h.hold = 0;
      }
      owner = next;
    }
    for (const [id, h] of heights) syncHeight(id, h);
    for (const [id, b] of handles) {
      const target = b.target != null && b.target === owner && eligible(b.el) ? b.target : null;
      if (b.published !== target) { b.published = target; api.heightBinding({ id, target, handleKey: id, targetKey: target }); }
    }
  }
  function syncHeight(id, h) {
    const el = views.get(id);
    const shown = h.px != null && (id === owner || h.drag !== 'drag' && el?.getClientRects().length &&
      (getComputedStyle(el).display !== 'inline' || el.matches('img,video,canvas,iframe,input,select,textarea,button,svg')));
    const px = shown ? h.px : null;
    if (px === h.sent) return;
    h.sent = px;
    if (h.hold && !w.m_held(h.hold)) h.hold = 0;
    if (px != null) w.m_height(id, px, now() / 1000);
    else if (w.m_unheight(id)) api.retire(id, 'height');
  }
  const api = motionController({ views, now, generation: () => 0, request, applyBatch, inert: inertAncestor, carry });
  const T = transformDrags({ w, put, views, viewId, api, lower, ops, now, authored, holds, held, eligible, inflight, say });
  const A = arrangeDrags({ w, views, viewId, api, lower, ops, now, applyBatch, authored, holds, held, hooks, After: globalThis.exact.After });
  // A list's wrappers during a preview are motion nodes too (list.js).
  hooks.observe = observe;
  // A dynamic style row on a held node goes to the authored text the hold
  // restores, as the wasm host's `style` op does (motion-glue `style`).
  hooks.style = (e, prop, v) => {
    const id = viewId(e);
    if (!authored.has(id)) return false;
    const s = document.createElement('div').style;
    s.cssText = authored.get(id);
    s.removeProperty(prop); if (v != null) s.setProperty(prop, v);
    authored.set(id, s.cssText);
    api.style(id, s.cssText);
    return true;
  };
  globalThis.exact.settleAt = () => { const t = w.m_settle(); return t < 0 ? null : t * 1000; };
  globalThis.exact.synced = () => api.followTimelines();
  const prevOnRoot = globalThis.exact.onRootFontSize;
  globalThis.exact.onRootFontSize = () => {
    prevOnRoot?.();
    syncEnv();
  };
  // The tree this piece arrives after is followed now, not at the next
  // commit: a scroll or view timeline's name is handed to the browser
  // (LLP 1057.003 D5), a drag timeline's consumer held where its source is.
  api.followTimelines();
  return {
    api, request, now,
    observe,
    // After each commit's tree: lower what it changed, then retire what no
    // longer qualifies (glue.js `applyBatch`'s tail).
    flush() { A.before(); reconcileHeights(); applyBatch(ops([...T.reconcile(), ...lower()])); api.commit(); api.followTimelines(); A.reconcile(); notifyAgentMotion(); },
    reorderHandle(el) { A.handle(el); A.reconcile(); },
    transformDrag(el) { T.attach(el); T.reconcile(); },
    heightDrag(el) {
      const id = viewId(el);
      handles.set(id, { el, target: null, published: undefined });
      api.attachHeightDrag(el, id, (t, g) => el.addEventListener(t, g));
    },
    gone(id) { T.gone(id); A.gone(id); handles.delete(id); heights.delete(id); const prevFlags = nodes.get(id)?.envFlags ?? 0; nodes.delete(id); if (prevFlags & 2) stopRemWatch(); if (prevFlags & 4) stopVpWatch(); authored.delete(id); for (const [k, v] of holds) if (v === id) holds.delete(k); w.m_remove(id); api.destroy(id); },
    swipe(el) { if (el.$swiping) return; el.$swiping = true; const id = viewId(el); api.attachSwipe(el, id, (t, g) => el.addEventListener(t, g)); }, // once for `swiperight` and `swipeleft` both
    pan: { sample: (id, x, y, t, first) => w.m_pan_sample(id, first ? 1 : 0, x, y, t), velocity: (id, t) => (w.m_pan_release(id, t), [w.m_scratch(0), w.m_scratch(1)]) },
  };
}
