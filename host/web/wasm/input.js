import { traversed, host, root, views, authoredDisabled, motion, focusAutofocus, messageFrames, retiredViews, writeIn, now, moduleReady, messageViews, focus, compositionFlush, composing, heldValues, markupPending, iframeLoading, frameNav, loadAfterPaint, log, track, documentsGlue, agentMode, picker, inflight, encoder, keyChord, notifyKeyboardGeometry } from "../glue.js";
import { guestMessageAuthorized, scrollDrag, pageScroller, scrollPort, scrollValues, sourceField, fieldSelection, controlEvent, compositionSession, onSelection, inertAncestor, pressPointerType, moveDialogExitLast, syncVirtualRow, virtualRowFor } from "../navigation.js";
import { send, sendBatch, applyBatch } from "./commit.js";
import { writeValue, syncMarkup, imageEvents } from "./views.js";
import { loadOnce, pasteFiles } from '../load-once.js';
import { guardFileDrops } from '../drag-input.js';
import { EARLY_STATE, earlyDragLine, earlyDeliverDrop, earlyStateOf, guardEarlyRefusal } from "./early-drag.js";

// An exiting view can still be shown after its id leaves views.
const isDropView = el => views.get(Number(el.dataset?.view)) === el || retiredViews.has(el) || !!el.exactNative;

export function setInputReady(ready) {
  host.inputReady = ready;
  root.setAttribute("aria-busy", String(!ready));
  if (ready) {
    for (const el of views.values()) {
      if (authoredDisabled.has(el)) {
        el.disabled = authoredDisabled.get(el);
        authoredDisabled.delete(el);
        const w = virtualRowFor(el);
        if (w) syncVirtualRow(w);
      }
    }
  }
  if (ready) {
    motion.commit();
    focusAutofocus();
    notifyKeyboardGeometry();
  }
}
function ensureMessageListener() {
  if (host.messageListening) {
    return;
  }
  host.messageListening = true;
  window.addEventListener("message", (event) => {
    for (const el of messageFrames) {
      if (event.source !== el.contentWindow) {
        continue;
      }
      if (!guestMessageAuthorized(el, event.origin)) {
        return;
      }
      let payload = event.data;
      if (typeof payload !== "string") {
        try {
          payload = JSON.stringify(payload);
        } catch {
          return;
        }
      }
      if (typeof payload !== "string") {
        return;
      }
      const id = Number(el.dataset.view);
      const go = () => {
        if (views.get(id) === el && !retiredViews.has(el) && messageFrames.has(el) && guestMessageAuthorized(el, event.origin)) {
          send(host.wasm.exact_dispatch(id, 9, writeIn(payload), now()));
        }
      };
      if (host.inputReady) {
        go();
      } else {
        moduleReady.then(() => host.inputReady && go());
      }
      return;
    }
  });
}
/** The first root hears a key and the clipboard with nothing focused (`atBody`), so the stop `attach` gave it for those
 * alone goes: as a stop it would take the focus at every click on the page's text (src/element_semantic.rs `tab_stop`).
 * A root that is no longer the first has its stop again. */
export function rootStop(el, first) {
  if (!el.exactBodyStop || el.exactAuthoredTabIndex != null) return;
  if (first) el.removeAttribute("tabindex");
  else el.tabIndex = 0;
}
function trackResize(pending) {
  host.mediaAttaching.add(pending);
  host.sizes.add(pending);
  pending.then(() => {
    host.mediaAttaching.delete(pending);
    host.sizes.delete(pending);
  });
}

// The next node on the runner's event path: a moved view's declaration parent (LLP 1013.002 D1), else the DOM's. A walk
// may start at any element of the page (a focus event's `relatedTarget`), where a `<form>`'s controls shadow its
// `parentNode` and any expando by name, so it reads the DOM's own getter and the declaration only of a view this host made.
const parentNode = Object.getOwnPropertyDescriptor(Node.prototype, "parentNode").get;
const eventParent = node => (views.get(Number(node.dataset?.view)) === node && node.exactPortalParent) || parentNode.call(node);
/** DOM's `el.contains(node)` on the runner's tree as it stands: along its event paths, with a view it removed (one an
 * exit keeps on the page) inside nothing. A rendered page's replay reads it too (boot.js `main`). */
export function within(el, node) {
  for (; node; node = eventParent(node)) {
    if (retiredViews.has(node)) {
      return false;
    }
    if (node === el) {
      return true;
    }
  }
  return false;
}

// Run work due by now before a cancelable input dispatches, applying each batch
// where the runner yields (such as a `change()` task), so the input's own
// action answers inside this DOM listener without a second dispatch path
// (LLP 1021 §4, §5.1, #2778). All drained work runs under no event, so none of
// it can cancel or stop the arriving one.
function drainDue(label) {
  let at = now();
  const outerKey = host.keyEvent, outerPointer = host.pointerEvent;
  host.keyEvent = null;
  host.pointerEvent = null;
  try {
    for (let yields = 0; host.wasm?.exact_advance && host.inputReady; ) {
      const before = at, { batch } = sendBatch(host.wasm.exact_advance(at, 0));
      if (typeof batch.clock === "number" && batch.clock > at) at = batch.clock;
      if (batch.error) break;
      const due = typeof batch.timers === "number" && batch.timers <= at;
      if (!batch.needsApply && !(due && at > before)) break;
      // The runner's own bound on the work one advance runs (`TIMER_FIRE_LIMIT`)
      if (++yields === 4096) {
        log(`${label}: the work due before it yielded 4096 times, so its action waits behind the rest`);
        break;
      }
    }
  } finally {
    host.keyEvent = outerKey;
    host.pointerEvent = outerPointer;
  }
  return at;
}

// Focus events are not copied to a moved view's declaration, since a copy would tell the page's own focus listeners
// that focus moved to the declaration parent. The views on the event path from the target whose handlers hear it (each
// `exactFocus`) are read as the event is first heard, before one can change the tree, and each is heard once, in that
// order. One is heard where the dispatch reaches it if that is its turn, so a listener on the way that stops the event
// (an exit's, presence-glue.js) stops it there; one the dispatch has passed or never reaches is heard at the next
// listener after. The JS target's is portal.js `focus`.
function focusPath(e, kind) {
  let path = e.exactFocusPath;
  if (!path) {
    const heard = [];
    for (let n = e.target; n && n !== root; n = eventParent(n)) {
      if (n.exactFocus?.[kind]) {
        heard.push(n);
      }
    }
    path = e.exactFocusPath = { heard, dispatch: e.composedPath(), next: 0 };
  }
  const at = path.dispatch.indexOf(e.currentTarget);
  while (path.next < path.heard.length && !e.exactStopped) {
    const n = path.heard[path.next];
    if (path.dispatch.indexOf(n) > at) {
      return;
    }
    path.next++;
    n.exactFocus[kind](e);
  }
}

/** `el` is a `portal` mover declared under `parent`, or shown at its declaration (null). Its focus events reach the
 * views on its declaration path that the DOM's dispatch does not (`focusPath`). */
export function declare(el, parent) {
  el.exactPortalParent = parent;
  // What a rendered page said of it before this host held it (document-glue.js `chain`).
  delete el.dataset.exactDeclared;
  if (el.exactFocusForwarded) return;
  el.exactFocusForwarded = true;
  for (const kind of ["focusin", "focusout"]) {
    el.addEventListener(kind, (e) => focusPath(e, kind));
  }
}

export function attach(el, id, handlers) {
  el.dataset.view = String(id);
  el.exactHandlers = handlers;
  if (handlers.length) {
    el.dataset.exactOn = handlers.join(" ");
  } else {
    delete el.dataset.exactOn;
  }
  el.exactFlowEvents = [...new Set(handlers.flatMap((k) => ({
    press: ["click"],
    hover: ["pointerenter", "pointerleave"],
    focus: ["focus"],
    blur: ["blur"],
    focusin: ["focusin"],
    focusout: ["focusout"],
    key: ["keydown"],
    keycapture: ["keydown"],
    keyup: ["keyup"]
  })[k] ?? []))];
  if (el.exactMedia) {
    el.exactMedia.handlers = handlers;
  }
  if (handlers.includes("message")) {
    messageViews.add(id);
  }
  // `handle`, where this view hears `event`. A blur's detaching is asked once for each element (`focus.detached`).
  const heeding = (event, handle) => (e) => {
    if ((views.get(id) === el && !retiredViews.has(el) || event === "focusout" && focus.detached(el, e)) && (host.inputReady || event === "load" || event === "error" && el instanceof HTMLIFrameElement) && !(host.page?.restoringFocus && [
      "focus",
      "blur",
      "focusin",
      "focusout"
    ].includes(event))) {
      handle(e);
    }
  };
  const on = (event, handle, capture = false) => {
    const heard = heeding(event, handle);
    el.addEventListener(event, heard, capture);
    return heard;
  }, atBody = (kind, heard) => {
    (el.exactBody ??= {})[kind] = heard;
    host.bodyHeard ??= [
      "keydown",
      "keyup",
      "copy",
      "cut",
      "paste"
    ].map((t) => document.documentElement.addEventListener(t, (e) => {
      const h = root.firstElementChild?.exactBody;
      if (!h || e.target !== document.body && e.target !== document.documentElement) {
        return;
      }
      if (t === "keydown") {
        h.keycapture?.(e);
        h.key?.(e);
      } else {
        h[t]?.(e);
      }
    }));
  };
  let heldEnded;
  // with nothing focused a key or a clipboard event targets `<body>`, outside the app, where the DOM's `window` listeners hear it: the first root's handlers hear any event whose target is `<body>` or `<html>` (never a node a flow forwards a copy to, detached), on `<html>` as it bubbles, so after the shortcuts and before the document's defaults, its `keycapture` before its `key` (rt.js `atBody`)
  if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
    if (el.exactComposing) {
      composing.add(el);
    }
    // A `compositionstart` handler that takes the focus hands the composition to the field that took it (Chromium),
    // and no `compositionend` reaches this one: a field composes only while it holds the focus. One that takes the
    // field's editing ends the hold (`compositionSession`'s `release`).
    heldEnded = () => {
      clearTimeout(compositionFlush.get(el));
      compositionFlush.set(el, setTimeout(() => {
        composing.delete(el);
        if (views.get(id) !== el || retiredViews.has(el)) {
          return;
        }
        if (heldValues.has(el)) {
          writeValue(el, ...heldValues.get(el));
        }
        markupPending.delete(el);
        syncMarkup(el);
      }, 0));
    };
    on("compositionstart", () => {
      clearTimeout(compositionFlush.get(el));
      if (el === document.activeElement) {
        composing.add(el);
      }
    });
    on("compositionend", heldEnded);
    on("blur", () => {
      if (composing.has(el)) {
        heldEnded();
      }
    });
  }
  if (el.localName === "img" && (handlers.includes("load") || handlers.includes("error"))) {
    imageEvents(el, (failure, size) => {
      // kind 8 with the natural size, or a media `error` (kind 19) with its message
      const go = () => {
        if (views.get(id) === el && !retiredViews.has(el) && handlers.includes(failure == null ? "load" : "error")) {
          send(failure == null ? host.wasm.exact_dispatch(id, 8, writeIn(size.join(",")), now()) : host.wasm.exact_dispatch(id, 19, writeIn("error\n" + failure), now()));
        }
      };
      if (host.inputReady) {
        go();
      } else {
        moduleReady.then(() => host.inputReady && go());
      }
      // an image that lands before the data executor is heard once it is
    });
  }
  if (el instanceof HTMLIFrameElement) {
    if (!iframeLoading.has(el)) {
      iframeLoading.set(el, true);
    }
    const arrived = (failure) => {
      iframeLoading.set(el, false);
      const source = el.exactAppFrame, go = () => {
        if (views.get(id) === el && !retiredViews.has(el) && el.exactAppFrame === source && handlers.includes(failure == null ? "load" : "error")) {
          send(failure == null ? host.wasm.exact_dispatch(id, 8, 0, now()) : host.wasm.exact_dispatch(id, 19, writeIn("error\n" + failure), now()));
        }
      };
      if (host.inputReady) {
        go();
      } else {
        moduleReady.then(() => host.inputReady && go());
      }
    };
    on("error", (ev) => arrived(ev.detail ?? "iframe did not load"));
    on("load", () => {
      if (el.exactAppFrame && !el.exactAppFrame.url) {
        return;
      }
      arrived(null);
    });
    if (handlers.includes("capture")) {
      on("exactcapture", (ev) => {
        if (views.get(id) === el && !retiredViews.has(el)) {
          send(host.wasm.exact_dispatch(id, 58, writeIn("capture\n" + JSON.stringify(ev.detail)), now()));
        }
      });
    }
    /* a capture's refusal (LLP 1020.002 D7) */
    if (handlers.some((h) => /^(navigate|currententrychange|navigatesuccess|navigateerror)$/.test(h))) {
      frameNav().then((m) => m.watch(el, (name, r) => {
        const go = () => {
          if (views.get(id) === el && !retiredViews.has(el) && handlers.includes(name)) {
            send(host.wasm.exact_dispatch(id, 58, writeIn(name + "\n" + JSON.stringify(r)), now()));
          }
        };
        if (host.inputReady) {
          go();
        } else {
          moduleReady.then(() => host.inputReady && go());
        }
      }));
    }
    // a same-origin guest's navigation records, kind 58 (frame-navigation.js)
    if (handlers.includes("message")) {
      messageFrames.add(el);
      ensureMessageListener();
    }
  }
  // element hears these.
  // A pressable takes the focus too, as natively (chat F14); input-glue.js activates it by key.
  if (handlers.some((k) => [
    "focus",
    "blur",
    "key",
    "keyup",
    "press",
    "copy",
    "cut",
    "paste"
  ].includes(k)) && !el.matches("input, button, select, textarea, a[href], summary") && !el.exactMarkup && !el.hasAttribute("tabindex")) {
    el.tabIndex = 0;
    // a stop for a key or the clipboard alone, which `rootStop` takes from the first root
    el.exactBodyStop = !handlers.some((k) => ["focus", "blur", "press"].includes(k));
  }
  for (const kind of handlers) {
    if (kind === "press") {
      // A link inside a pressable node is the innermost activation, as a
      // nested press is: the link navigates and the outer press stays out.
      on("click", (e) => {
        const a = e.target.closest?.("a[href]");
        if (a && a !== el && el.contains(a)) {
          return;
        }
        for (let n = e.target; n && n !== el.parentNode; n = n.parentNode) {
          if (n.nodeType === 1 && n.hasAttribute("disabled")) {
            e.stopPropagation();
            return;
          }
        }
        const held = (e.shiftKey ? "Shift+" : "") + (e.ctrlKey ? "Control+" : "") + (e.altKey ? "Alt+" : "") + (e.metaKey ? "Meta+" : "");
        const payload = `${e.clientX},${e.clientY},${held},${e.detail ?? 0},${pressPointerType(e)}`, t = e.exactTraversal;
        // A press of a Back control carries the Back it stands for (navigation.js `capturePress`)
        focus.press(e, el, () => t ? (applyBatch(traversed(id, 0, payload, t)), t.done || (t.held = true)) : send(host.wasm.exact_dispatch(id, 0, writeIn(payload), now())));
      });
    } else if (kind === "pan") {
      let pan;
      on("pointerdown", (e) => (pan ??= host.inputHandlers?.pan(el, id, on))?.(e));
      el.exactPanRetire = () => pan?.retire?.();
    } else if (kind === "scroll") {
      // The offsets, then the extents an action's `ScrollEvent` reads (chat F4).
      const sendScroll = () => {
        const n = writeIn(scrollValues(scrollPort(el)).join(","));
        send(host.wasm.exact_dispatch(id, 13, n, now()));
      };
      on("scroll", () => { if (!pageScroller(el)) sendScroll(); });
      (el.exactDocScroll ??= new Set()).add(() => {
        if (views.get(id) === el && !retiredViews.has(el) && host.inputReady) sendScroll();
      });
    } else if (kind === "swiperight" || kind === "swipeleft") {
      // one recognizer for either or both ways (motion-glue.js)
      if (!el.exactSwipe) {
        el.exactSwipe = true;
        motion.attachSwipe(el, id, on);
      }
    } else if (kind === "scrolldragstart" || kind === "scrolldragend") {
      if (!el.exactScrollDrag) {
        el.exactScrollDrag = true;
        const wants = (k) => el.exactHandlers.includes(k);
        const onDoc = scrollDrag(
          el,
          on,
          () => wants("scrolldragstart") && send(host.wasm.exact_dispatch(id, 62, 0, now())),
          (vx, vy) => wants("scrolldragend") && send(host.wasm.exact_dispatch(id, 63, writeIn(`${vx},${vy}`), now())),
        );
        (el.exactDocScroll ??= new Set()).add(() => {
          if (views.get(id) === el && !retiredViews.has(el) && host.inputReady) onDoc();
        });
      }
    } else if (kind === "heightrelease") {
      motion.attachHeightDrag(el, id, on);
    } else if (kind === "transformrelease") {
      motion.attachTransformDrag(el, id, on);
    } else if (kind === "resize") {
      let landed;
      const first = new Promise((r) => {
        landed = r;
      });
      trackResize(first);
      el.exactResize = landed;
      (loadOnce(host, "resizes", () => Promise.all([loadAfterPaint("./resize-glue.js", "observeResize"), host.geometryLoading?.catch(() => {})]).then(([o]) => o))).then((observe) => {
        if (views.get(id) !== el || retiredViews.has(el)) {
          landed();
          return;
        }
        const watched = (host.watchedResizes ??= new Set());
        watched.add(el);
        const stop = observe(el, (r) => {
          host.reportingResize = el;
          try {
            if (views.get(id) === el && !retiredViews.has(el)) {
              send(host.wasm.exact_dispatch(id, 39, writeIn(`${r.x},${r.y},${r.width},${r.height}`), now()));
            }
          } finally {
            host.reportingResize = null;
            landed();
          }
        }, log, trackResize);
        el.exactResize = () => {
          watched.delete(el);
          host.ownResizes?.delete(el);
          stop();
          landed();
        };
        if (!el.isConnected || !el.getClientRects().length) {
          landed();
        } else {
          const bound = setTimeout(landed, globalThis.__exactFirstSizeBound ?? 2e3);
          first.then(() => clearTimeout(bound));
        }
      }).catch((e) => {
        log(`resize: ${e.message}`);
        landed();
      });
    } else if (kind === "intersect") {
      let landed;
      const first = new Promise((r) => {
        landed = r;
      });
      host.mediaAttaching.add(first);
      host.sizes.add(first);
      first.finally(() => {
        host.mediaAttaching.delete(first);
        host.sizes.delete(first);
      });
      el.exactIntersect = landed;
      // (a view retired before it is observed lets go at once)
      (loadOnce(host, "intersects", () => loadAfterPaint("./intersect-glue.js", "observeIntersect"))).then((observe) => {
        if (views.get(id) !== el || retiredViews.has(el)) {
          landed();
          return;
        }
        const stop = observe(el, (r) => {
          try {
            if (views.get(id) === el && !retiredViews.has(el)) {
              send(host.wasm.exact_dispatch(id, 45, writeIn(`${Number(r.isIntersecting)},${r.intersectionRatio}`), now()));
            }
          } finally {
            landed();
          }
        });
        el.exactIntersect = () => {
          stop();
          landed();
        };
        const bound = setTimeout(landed, globalThis.__exactFirstSizeBound ?? 2e3);
        first.then(() => clearTimeout(bound));
      }).catch((e) => {
        log(`intersect: ${e.message}`);
        landed();
      });
    } else if ((kind === "pointerdown" || kind === "pointerup" || kind === "pointercancel" || kind === "pointermove") && !el.exactPointer) {
      let p;
      el.exactPointer = true;
      const own = () => p ??= host.inputHandlers?.pointer(el, on, (k, r, e) => {
        if (views.get(id) !== el || retiredViews.has(el)) {
          return;
        }
        const at = k === 31 ? now() : drainDue(k === 29 ? "pointerdown" : "pointer");
        if (k !== 31 && (!host.inputReady || !el.isConnected || views.get(id) !== el || retiredViews.has(el) || e.exactStopped || k === 29 && (el.matches(":disabled") || el.hasAttribute("disabled") || inertAncestor(el)))) {
          return;
        }
        const outer = [host.pointerEvent, host.pointerDepth];
        host.pointerEvent = k === 31 ? null : e;
        host.pointerDepth = host.sending + 1;
        try {
          send(host.wasm.exact_dispatch(id, k, writeIn(r), at));
        } finally {
          [host.pointerEvent, host.pointerDepth] = outer;
        }
      });
      el.exactPointerDown = (e, hold) => own()?.(e, hold);
      on("pointerover", () => own());
    } else if (kind === "toggle") {
      on(kind, (e) => send(host.wasm.exact_dispatch(id, 50, writeIn(`${e.oldState},${e.newState}`), now())));
    } else if (kind === "atompress") {
      on(kind, (e) => {
        const [k, source, href, start, end, ...held] = e.detail;
        send(host.wasm.exact_dispatch(id, 59, writeIn(`${start},${end},${[
          "Shift+",
          "Control+",
          "Alt+",
          "Meta+"
        ].filter((_, i) => held[i]).join("")}\n${k}\n${href}\n${source}`), now()));
      });
    } else if ((kind === "compositionstart" || kind === "compositionend") && !el.$compose) {
      const live = () => el.isConnected && views.get(id) === el && !retiredViews.has(el);
      const has = (k) => el.exactHandlers?.includes(k);
      const s = el.$compose = compositionSession(el, {
        has,
        live,
        deliver: (k, value) => {
          if (has(k) && host.inputReady && live()) {
            send(host.wasm.exact_dispatch(id, k === "compositionstart" ? 74 : 75, writeIn(value), now()));
          }
        },
        release: () => {
          if (composing.has(el)) heldEnded();
          el.exactMarkup?.releaseComposition?.();
        },
      });
      el.exactComposeClear = () => {
        s.clear();
        s.open = s.pre = false;
      };
    } else if (kind === "beforeinput" || kind === "selectionchange" && sourceField(el)) {
      controlEvent(el, kind, on, (k, text, e) => {
        const at = k === 53 ? drainDue("beforeinput") : now();
        if (k === 53 && (!host.inputReady || !el.isConnected || views.get(id) !== el || retiredViews.has(el) || el.matches(":disabled") || inertAncestor(el))) {
          return;
        }
        const payload = k === 53
          ? `${e.inputType ?? ""},${+e.cancelable},${+!!e.isComposing},${e.data == null ? -1 : encoder.encode(e.data).length},${e.data ?? ""}${fieldSelection(el)}${el.value}`
          : text;
        const outer = host.keyEvent;
        host.keyEvent = e;
        try {
          send(host.wasm.exact_dispatch(id, k, writeIn(payload), at));
        } finally {
          host.keyEvent = outer;
        }
      });
    } else if (kind === "selectionchange") {
      // its part of the page's selection (navigation.js `onSelection`): kind 35, offsets, rectangle count and coordinates, then text
      el.exactSelection = onSelection(el, (text, a, b, rects) => {
        if (views.get(id) === el && !retiredViews.has(el)) {
          send(host.wasm.exact_dispatch(id, 35, writeIn([
            a,
            b,
            rects.length,
            ...rects.flatMap((r) => r.slice(0, 4)),
            text
          ].join(",")), now()));
        }
      });
    } else if (kind === "copy" || kind === "cut" || kind === "paste") {
      // the clipboard's events at the focused node, the nearest handler's (spreadsheet F4); a field's own paste proceeds; a paste's files are `[path, name, type, size]` records minted at once (57: JSON `[files, text]`; `pasteFiles` via documents-glue.js or early synchronous minting), the driver's standing in under the agent
      if (kind === "paste") {
        documentsGlue()?.catch?.(() => {});
      }
      atBody(kind, on(kind, (e) => {
        const at = drainDue(kind);
        if (!host.inputReady || !el.isConnected || views.get(id) !== el || retiredViews.has(el) || el.matches(":disabled") || inertAncestor(el)) {
          return;
        }
        e.stopPropagation();
        const outer = host.keyEvent;
        host.keyEvent = e;
        try {
          // Well-formed, as `TextEncoder` makes a text-only paste: JSON keeps a lone surrogate that serde refuses
          const raw = e.clipboardData?.getData("text/plain") ?? "", text = raw.toWellFormed?.() ?? raw, driver = agentMode ? globalThis.exact.agentPaste : null;
          globalThis.exact.agentPaste = null;
          const files = kind === "paste"
            ? pasteFiles(e.clipboardData, driver, text, globalThis.exact?.documents, log, host.grantSet)
            : [];
          if (!files) return;
          send(host.wasm.exact_dispatch(id, files.length ? 57 : 32 + [
            "copy",
            "cut",
            "paste"
          ].indexOf(kind), writeIn(files.length ? JSON.stringify([files, text]) : text), at));
        } finally {
          host.keyEvent = outer;
        }
      }));
    } else if ([
      "contextmenu",
      "dblclick",
      "wheel",
      "drop",
      "beforeunload",
      "dragenter",
      "dragover",
      "dragleave"
    ].includes(kind)) {
      // with their records (input-glue `mouse`; studio diary R22, R3, R19, R17); a running wheel or beforeunload is the event its `preventDefault()` prevents, and a `contextmenu` answers through `batch.prevented` alone unless queued behind an existing hold (LLP 1021 §5.1)
      const fire = (n, line, e) => {
        const cancelable = n === 10 || n === 11 || n === 36 || n === 37;
        const at = cancelable ? drainDue(kind) : now();
        if (cancelable && (!host.inputReady || !el.isConnected || !live() || n !== 36 && (el.matches(":disabled") || inertAncestor(el)))) {
          return;
        }
        const outer = host.keyEvent;
        host.keyEvent = n === 10 ? null : e;
        try {
          const { batch, queued } = sendBatch(host.wasm.exact_dispatch(id, n, writeIn(line), at), (b) => {
            if (n === 10 && b.prevented === true) e.preventDefault();
          });
          if (n === 10 && (queued || batch.prevented !== false)) e.preventDefault();
          return batch.error == null;
        } finally {
          host.keyEvent = outer;
        }
      };
      const live = () => views.get(id) === el && !retiredViews.has(el);
      const disabled = () => el.matches(":disabled") || (el.hasAttribute("disabled") && el.getAttribute("disabled") !== "false");
      const dragLine = (e) => host.inputHandlers?.dragLine(el, e) ?? globalThis.exact?.documents?.dragLine?.(el, e);
      const go = (k, e) => {
        if (host.inputHandlers) return host.inputHandlers.mouse(el, k, e, (n, line) => live() ? fire(n, line, e) : true);
        if ((k === "drop" || k === "dragenter" || k === "dragover-heard") && host.inputReady && !disabled() && !inertAncestor(el)) {
          if (globalThis.exact?.documents?.dragEvent) {
            return globalThis.exact.documents.dragEvent(k, el, e, {
              fire: (n, line) => live() ? fire(n, line, e) : true,
              line: (_el, ev) => dragLine(ev),
              live,
              track,
              glue: () => documentsGlue(),
              say: log,
            });
          } else if (k === "drop" && e.exactEarlyDrop?.el === el) {
            earlyDeliverDrop(el, e, e.exactEarlyDrop, {
              fire: (n, line) => { if (live()) fire(n, line, e); },
              live,
              track,
              glue: () => documentsGlue(),
              say: log,
            });
          }
        }
      };
      if (kind === "beforeunload") {
        el.exactUnload = new AbortController();
        addEventListener(kind, (e) => go(kind, e), { signal: el.exactUnload.signal });
      } else if (kind === "dragenter" || kind === "dragleave" || kind === "dragover") {
        const generation = host.incarnation;
        const current = () => generation === host.incarnation;
        const line = (e) => dragLine(e) ?? earlyDragLine(el, e);
        const allowed = () => live() && host.inputReady && !disabled() && !inertAncestor(el);
        // An exit animation keeps the element after the runner has removed its view.
        const retain = (entering) => { if (current()) host.wasm.exact_drag_visit(id, Number(entering)); };
        const leave = (e) => current() ? fire(56, `${e.exactLine ?? line(e)}\n${JSON.stringify(e.exactTypes ?? [])}`, e) : true;
        // LLP 1094.000 D18: dragover comes from the tracker at a display frame.
        const hover = (e) => {
          if (host.inputHandlers || globalThis.exact?.documents?.dragEvent) return go(kind === "dragover" ? "dragover-heard" : kind, e);
          if (allowed()) {
            return fire(kind === "dragover" ? 71 : 55, kind === "dragover"
              ? `${e.exactLine ?? line(e)}\n${e.exactAnswer}\n${JSON.stringify(e.exactTypes ?? [])}`
              : `${e.exactLine ?? line(e)}\n${JSON.stringify(e.exactTypes ?? [])}`, e);
          }
        };
        const ending = kind === "dragleave";
        const handler = ending ? leave : hover;
        if (globalThis.exact?.documents?.hearDrags) {
          globalThis.exact.documents.hearDrags(el, kind, allowed, handler, line, ending ? retain : undefined);
        } else {
          (el.exactEarlyDrags ??= { kinds: new Map(), allowed, capture: line }).kinds.set(kind, handler);
          if (ending) el.exactEarlyDrags.retainLeave = retain;
          host.hasDropTarget = true;
          const targetDoc = el.ownerDocument ?? globalThis.document;
          if (host.inputHandlers?.guardDrop) host.inputHandlers.guardDrop(targetDoc);
          else guardEarlyRefusal(targetDoc);
          if (kind === "dragover" && targetDoc) earlyStateOf(targetDoc).hovering.add(new WeakRef(el));
          targetDoc?.[EARLY_STATE]?.owe?.(true);
          documentsGlue().then(() => globalThis.exact.documents.hearDrags(el, kind, allowed, handler, line, ending ? retain : undefined));
        }
      } else {
        on(kind, (e) => go(kind, e));
      }
      if (kind === "drop") {
        // The single document-level owner in documents-glue.js owns dragenter/dragover/drop verdicts (LLP 1094.002 D3).
        // Before documents-glue.js loads, input-glue.js's full guard (or the zero-import early guard) blocks dropAccept="none".
        el.exactDrop = {
          allowed: () => live() && host.inputReady && !disabled() && !inertAncestor(el),
          capture: (e) => dragLine(e),
          retire: guardFileDrops(root, isDropView, () => el.isConnected && live(),
            node => node.exactPortalParent, () => host.hatchWords),
        };
        host.hasDropTarget = true;
        if (globalThis.exact?.documents?.registerDrop) globalThis.exact.documents.registerDrop(el);
        else {
          const targetDoc = el.ownerDocument ?? globalThis.document;
          if (host.inputHandlers?.guardDrop) host.inputHandlers.guardDrop(targetDoc);
          else guardEarlyRefusal(targetDoc);
          targetDoc?.[EARLY_STATE]?.owe?.(true);
          documentsGlue().then(() => globalThis.exact.documents.registerDrop(el));
        }
      }
    } else if (kind === "dragstart" || kind === "dragend") {
      // A drag of the node itself, which drag-out.js tells a node so marked (LLP 1094.000 D16): the point it began at,
      // and at its end what it did
      el.exactDragEvents = true;
      on(`exact${kind}`, ({ detail: d }) => {
        if (views.get(id) !== el || retiredViews.has(el)) {
          return;
        }
        const line = `${d.x},${d.y},${d.cx},${d.cy},${d.shift ? "Shift+" : ""}${d.ctrl ? "Control+" : ""}${d.alt ? "Alt+" : ""}${d.meta ? "Meta+" : ""}`;
        send(host.wasm.exact_dispatch(id, kind === "dragstart" ? 69 : 70, writeIn(kind === "dragend" ? `${line}\n${d.effect}` : line), now()));
      });
    } else if ((kind === "change" || kind === "cancel") && el.type === "file") {
      // a picker's files, or its dismissal (LLP 1069.002 D2, D3)
      on(kind, () => {
        const p = picker().then((m) => kind === "change" ? m.change(el, id) : m.cancel(id));
        inflight.add(p);
        p.finally(() => inflight.delete(p));
      });
    } else if (kind === "input" || kind === "change" || kind === "select" && !el.exactMarkup) {
      // navigation.js `controlEvent`: a control's value, a text field's selection
      controlEvent(el, kind, on, (k, text) => {
        const outer = host.inputField;
        if (kind === "input") host.inputField = el;
        try { return send(host.wasm.exact_dispatch(id, k, writeIn(text), now())); }
        finally { host.inputField = outer; }
      });
    } else if (kind === "hover") {
      // pointerenter/pointerleave: the element's own, not a bubbling mouseover or an SVG <use> shadow copy
      // (LLP 1055.000 D17). A finger has no hover, as on iOS (LLP 1008): its tap sends both around itself.
      on("pointerenter", (e) => e.pointerType === "touch" || e.target !== el || send(host.wasm.exact_dispatch(id, 2, 0, now())));
      on("pointerleave", (e) => e.pointerType === "touch" || e.target !== el || send(host.wasm.exact_dispatch(id, 3, 0, now())));
    } else if (kind === "focusin" || kind === "focusout") {
      // Heard in its turn on the event's path, which each listener the dispatch reaches advances (`focusPath`).
      (el.exactFocus ??= {})[kind] = heeding(kind, (e) => {
        if (e.exactStopped) {
          return;
        }
        const target = e.target?.exactExitId ?? e.target?.id ?? "", related = e.relatedTarget?.exactExitId ?? e.relatedTarget?.id, outer = host.keyEvent;
        // `Event::focus_payload`: the related element's mark is 2 when it is this element or inside it.
        const mark = related === undefined ? "0" : `${within(el, e.relatedTarget) ? 2 : 1}${related}`;
        host.keyEvent = e;
        try {
          send(host.wasm.exact_dispatch(id, kind === "focusin" ? 46 : 47, writeIn(`${encoder.encode(target).length}:${target}${mark}`), now()));
        } finally {
          host.keyEvent = outer;
        }
      });
      el.addEventListener(kind, (e) => focusPath(e, kind));
    } else if (kind === "cancel" && el.localName === "dialog") {
      // The dialog's own `cancel` runs its action inside the browser's dispatch, and the action's `preventDefault()`
      // cancels it, which keeps the dialog open while the event is cancelable (LLP 1021 §4). The work due by then runs
      // first, here, each batch applied where the runner yields for one (a `change()` task), so the runner need not
      // hold the action past this dispatch; all of it runs under no event, so none of it prevents this event or a later
      // one. A descendant's (a file input's) bubbles here and refuses nothing.
      on(kind, (e) => {
        const at = drainDue("a dialog's cancel");
        if (!host.inputReady || !el.isConnected || views.get(id) !== el || retiredViews.has(el)) return;
        const outer = host.keyEvent;
        host.keyEvent = null;
        try {
          sendBatch(host.wasm.exact_dispatch(id, 27, 0, at), (b) => {
            if (e.target === el && b.prevented === true) e.preventDefault();
          });
        } finally {
          host.keyEvent = outer;
        }
      });
      moveDialogExitLast(el);
    } else if (kind === "close") {
      on(kind, () => send(host.wasm.exact_dispatch(id, 49, 0, now())));
    } else if (kind === "cancel") {
      on(kind, (e) => {
        if (e.target === el) send(host.wasm.exact_dispatch(id, 27, 0, now()));
      });
    } else if (kind === "scrollend") {
      const sendEnd = () => {
        if (el.isConnected && views.get(id) === el && !retiredViews.has(el) && host.inputReady) {
          send(host.wasm.exact_dispatch(id, 51, 0, now()));
        }
      };
      on(kind, () => { if (!pageScroller(el)) sendEnd(); });
      (el.exactDocScrollEnd ??= new Set()).add(sendEnd);
    } else if (kind === "focus" || kind === "blur") {
      on(kind, (e) => {
        if (e.target !== el) return;
        const dispatch = () => send(host.wasm.exact_dispatch(id, kind === "focus" ? 4 : 5, 0, now()));
        kind === "blur" ? focus.blur(el, dispatch) : dispatch();
      });
    } else if (kind === "key" || kind === "keycapture" || kind === "keyup") {
      // `keycapture` (kind 44) hears keydown outermost first; `key` (6) and `keyup` (43) bubble with the web's key name (`e.key`).
      atBody(kind, on(kind === "keyup" ? "keyup" : "keydown", (e) => {
        if (e.exactStopped || kind === "keycapture" && e.exactFlowCapture && !e.exactFlowCapture.includes(el)) {
          return;
        }
        const cancelable = kind !== "keyup";
        const at = cancelable ? drainDue(kind) : now();
        if (cancelable && (e.exactStopped || !host.inputReady || !el.isConnected || views.get(id) !== el || retiredViews.has(el) || el.matches(":disabled") || inertAncestor(el))) {
          return;
        }
        const outer = host.keyEvent;
        host.keyEvent = e;
        try {
          const n = writeIn(keyChord(e));
          send(host.wasm.exact_dispatch(id, kind === "keycapture" ? 44 : kind === "key" ? 6 : 43, n, at));
        } finally {
          host.keyEvent = outer;
        }
      }, kind === "keycapture"));
    }
    if (kind === "submit" && el.tagName !== "TEXTAREA" && !el.exactMarkup) {
      // The web's implicit submission: Enter in a text input submits — here
      // to the node's `submit` handler, no form needed (and no reload). It is Enter's default: after every `key` handler on the path (the window's listener is last), unless one prevented it.
      on("keydown", (e) => {
        if (e.key === "Enter" && !e.isComposing && e.keyCode !== 229 && !e.exactSubmit) {
          e.exactSubmit = true;
          addEventListener("keydown", (w) => {
            if (w !== e || e.defaultPrevented) {
              return;
            }
            const run = () => {
              if (run.done) {
                return;
              }
              run.done = true;
              el.removeEventListener("keydown", run, true);
              el.removeEventListener("beforeinput", run, true);
              if (views.get(id) === el) {
                send(host.wasm.exact_dispatch(id, 7, 0, now()));
              }
            };
            el.addEventListener("keydown", run, true);
            if (e.target.localName !== "textarea" && !e.target.isContentEditable) {
              el.addEventListener("beforeinput", run, true);
            }
            setTimeout(run);
          }, { once: true });
        }
      });
    }
  }
}
