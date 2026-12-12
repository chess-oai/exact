import { symbolSize, symbolPlaceholder, symbolMask, syncSymbolPlaceholder, symbolFit, tintFits, naturalSize, completeFailed } from "../symbol-geometry.js";
import { downForDrag, dragPathFrom, elementOf, observeDragInput, pressedAt } from "../drag-input.js";
import { picker, documentsGlue, track, iframeLoading, localAssetURL, host, agentMode, pageFacts, pageNative, loadAfterPaint, moduleReady, views, writeIn, now, afterNativePaint, log, retiredViews, lists, root, encoder, readOut, imageProbes, inflight, IMAGE_ERROR, CORS_ERROR, heldValues, composing, loadDecorations, markupPending, scrollDocs, followScroll, pendingScrolls, DATA_LIMIT, authoredDisabled, holdWake, holdOrientation } from "../glue.js";
import { resolveShortcuts, pageGivenFiles, commitGuestOrigin, frameURL, refuseURL, fieldText, replaceFieldText, valuedControl, renderMarkup, editMenu, inertAncestor, contextAt, liveById, navigates, navigableURL, linkHref, htmlAnchor, writeLinkHref, dataURL, settleValue, fitVisualViewport, authorRole, projectedRole } from "../navigation.js";
import { send } from "./commit.js";
import { attach, declare } from "./input.js";
import { loadOnce } from '../load-once.js';
import { openPopover } from '../navigation.js';

export function appSource(el, name, value, then) {
  const unwatchKey = `exactAppUnwatch-${name}`;
  el[unwatchKey]?.();
  el[unwatchKey] = null;
  const apply = (url) => {
    if (el[`exactApp-${name}`] !== value) {
      el[unwatchKey]?.();
      el[unwatchKey] = null;
      return false;
    }
    const media = el instanceof HTMLMediaElement && name === "src", to = url || (media ? value : null);
    if (el.getAttribute(name) !== to) {
      to ? el.setAttribute(name, to) : el.removeAttribute(name);
    }
    if (media) {
      then?.();
      syncMedia(el, { src: to });
    }
    return true;
  };
  const p = picker().then((m) => m.appURL(value).then((url) => {
    const current = m.watchAppURL && m.appURLCached ? (m.appURLCached(value) ?? "") : url;
    if (!apply(current)) return;
    if (m.watchAppURL && el.isConnected) {
      el[unwatchKey]?.();
      const unwatch = m.watchAppURL(value, (next) => {
        if (el[`exactApp-${name}`] !== value || !el.isConnected) {
          unwatch();
          if (el[unwatchKey] === unwatch) el[unwatchKey] = null;
          return;
        }
        apply(next);
      });
      el[unwatchKey] = unwatch;
    }
  }));
  track(p.catch(() => {}));
  return el.getAttribute(name);
}
function appFrameSource(el, value) {
  el.exactSource = value;
  if (el.exactAppFrame?.path === value) {
    return true;
  }
  el.exactAppFrame?.dispose();
  el.exactAppFrame = null;
  if (!value?.startsWith("app:/") && !pageGivenFiles(value ?? "")) {
    return false;
  }
  /* an app file, or a page of the app's origin whose query may name one (LLP 1020.001 D7; picker-glue.js decides) */ const state = el.exactAppFrame = {
    path: value,
    live: true,
    url: null,
    dispose() {
      this.live = false;
      if (this.url) {
        URL.revokeObjectURL(this.url);
      }
    }
  };
  el.removeAttribute("src");
  iframeLoading.set(el, true);
  track(picker().then((m) => m.appFrame(el, state, () => commitGuestOrigin(el), (u) => frameURL(u, el.getAttribute("sandbox")) ? el.setAttribute("src", localAssetURL(u)) : refuseURL(el, "src", u))));
  return true;
}
export function syncMedia(el, set = {}, clear = []) {
  if (!(el instanceof HTMLMediaElement)) {
    return;
  }
  el.exactMedia ??= {
    props: {},
    handlers: []
  };
  Object.assign(el.exactMedia.props, set);
  for (const name of clear) {
    delete el.exactMedia.props[name];
  }
  loadOnce(host, "mediaModule", () => new Promise((resolve) => requestAnimationFrame(() => resolve(loadAfterPaint("./media-glue.js", "installMedia")))));
  const attach = Promise.all([host.mediaModule, moduleReady]).then(([install]) => {
    if (el.isConnected) {
      install(el, (payload) => {
        if (views.get(Number(el.dataset.view)) !== el || !host.inputReady) {
          return false;
        }
        send(host.wasm.exact_dispatch(Number(el.dataset.view), 19, writeIn(payload), now()));
      });
      const held = !el.exactMediaHeld && globalThis.exact.mediaHold(el);
      if (held) {
        el.exactMediaHeld = true;
        host.mediaAttaching.add(held.done);
        held.done.finally(() => {
          el.exactMediaHeld = false;
          host.mediaAttaching.delete(held.done);
        });
      }
    }
  }).catch(console.error);
  host.mediaAttaching.add(attach);
  attach.finally(() => host.mediaAttaching.delete(attach));
  // Attached once the data executor settles (a report before then is dropped), reporting what the element has then; `clock settle` waits for it, not `inflight`, which a module replacement drains during activation. A load or a seek in flight then holds a settle too, as on the JS target (media-glue.js `mediaHold`; `removeMedia` lets it go).
}
export function nativeCreate(el, id) {
  const pkg = HAS_PACKAGE_VIEWS && Object.hasOwn(PACKAGE_VIEW_OWNERS, el.localName)
    && PACKAGE_VIEW_OWNERS[el.localName] === host.packageViewOwners?.[el.localName];
  const generation = pkg && host.incarnation;
  const st = el.exactNative = {
    id,
    name: el.localName,
    state: "loading",
    status() {
      return {
        name: this.name,
        state: this.state,
        ...this.error ? { error: this.error } : {}
      };
    },
    destroy() {
      this.destroyed = true;
      if (pkg) host.packageNative?.then(h => h.destroy(el), () => {});
      else host.nativeHost?.then((h) => h.destroy(el));
    }
  };
  const owners = host.packageViewOwners;
  if (owners && Object.hasOwn(owners, st.name)) {
    const owner = owners[st.name] || "the declaring package";
    st.missingFactory = `the web wasm target cannot load the view factory for <${st.name}> from ${owner}`;
    // A bare plan can name a package the page did not build. An app artifact may supply that tag (LLP 1024 D2).
    if (!pageNative && !pkg) {
      st.state = "error";
      st.error = st.missingFactory;
      log(`native ${st.name} #${id}: error: ${st.error}`);
      return;
    }
  }
  (loadOnce(host, pkg ? "packageNative" : "nativeHost", () => afterNativePaint().then(() => pkg
    ? loadAfterPaint("./packages/views.js", "wasmViewHost").then(bind => options => bind({
      host, generation, agentMode, now, foreground: () => !(pageFacts.bits() & 1), changed: topic => send(host.wasm.exact_changed(writeIn(topic)))
    }, options))
    : loadAfterPaint("./native-glue.js", "nativeHost")).then((make) => make({
    log,
    dispatch(el, kind, text) {
      const id = Number(el.dataset.view);
      if (host.inputReady && views.get(id) === el && !retiredViews.has(el)) {
        send(host.wasm.exact_dispatch(id, kind, text == null ? 0 : writeIn(text), now()));
      }
    }
  })))).then((h) => h.attach(el), (e) => {
    if (pkg && host.incarnation !== generation) return;
    st.state = st.missingFactory ? "error" : "unavailable";
    st.error = pkg ? `${st.missingFactory}: ${e?.message ?? e}` : st.missingFactory ?? String(e?.message ?? e);
    log(`native ${st.name} #${id}: ${st.state}: ${st.error}`);
  });
}
// A virtualized list has logical rows; its (`collection`) feedback is navigation.js's.
export function listView(el, id, collection) {
  if (!collection) {
    return;
  }
  lists.set(el, { id });
  loadOnce(host, "listSelectionLoading", () => new Promise((resolve) => requestAnimationFrame(() => resolve(loadAfterPaint("./list-selection.js", "installListSelection")))).then((install) => {
    host.listSelection = install({
      root,
      lists,
      index: (el, key) => host.wasm.exact_list_index(Number(el.dataset.view), writeIn(key)),
      text: (el, a, b) => {
        const first = encoder.encode(a?.key ?? "").length, len = writeIn((a?.key ?? "") + (b?.key ?? ""));
        const fixed = p => p?.fixed == null ? 0xffffffff : Number(p.fixed);
        return readOut(host.wasm.exact_list_text(Number(el.dataset.view), first, len, a?.paragraph ?? 0, a?.offset ?? 0, b?.paragraph ?? 0, b?.offset ?? 0, fixed(a), fixed(b)));
      }
    });
    host.listSelection.sync();
  }), console.error);
}
export function syncLists() {
  host.listSelection?.sync();
}
export function forgetList(el) {
  host.listSelection?.forget(el);
  lists.delete(el);
}
export function imageEvents(el, fire) {
  const probe = (src, cors) => {
    const key = `${cors}\0${src}`;
    if (!imageProbes.has(key)) {
      const p = new Promise((ok) => {
        Object.assign(new Image(), cors ? { crossOrigin: "anonymous" } : {}, {
          onload: () => ok(true),
          onerror: () => ok(false)
        }).src = src;
      });
      inflight.add(p);
      p.finally(() => inflight.delete(p));
      imageProbes.set(key, p);
    }
    return imageProbes.get(key);
  };
  const settle = (failed) => {
    const src = el.currentSrc;
    if (el.hasAttribute("data-symbol-path") || el.exactSettled === src) {
      return;
    }
    const cors = el.crossOrigin === "anonymous";
    const away = el.hasAttribute("data-exact-tinted") && !/^(data|blob):/.test(src) && new URL(src, location.href).origin !== location.origin;
    (away && failed === cors ? probe(src, !cors) : Promise.resolve(null)).then((probed) => {
      if (el.currentSrc !== src || el.exactSettled === src) {
        return;
      }
      el.exactSettled = src;
      const loaded = !failed && probed !== false;
      fire(loaded ? null : failed && !probed ? IMAGE_ERROR : CORS_ERROR, loaded ? naturalSize(el) : null);
    });
  };
  el.addEventListener("load", () => settle(false));
  el.addEventListener("error", () => settle(true));
  if (el.complete && el.getAttribute("src")) {
    setTimeout(() => {
      const src = el.currentSrc;
      if (el.complete) completeFailed(el).then((failed) => el.currentSrc === src && settle(failed));
    });
  }
}
/** Whether an adopted element's served `style` already matches the batch's CSS,
 * including a served symbol's `--exact-symbol-mask` tail (`document_symbol`). */
export function adoptedStyleMatches(el, opCss, css) {
  const cur = el.getAttribute("style") ?? "";
  if (cur === css) return true;
  const servedBase = el.hasAttribute("data-action") ? `${opCss}touch-action:none;` : opCss;
  if (cur === servedBase) return true;
  if (!el.hasAttribute("data-symbol-path") || !cur.startsWith(servedBase)) return false;
  const tail = cur.slice(servedBase.length);
  return /^--exact-symbol-mask:url\("data:image\/svg\+xml,[^"]*"\);(?:--exact-(?:symbol|tint)-fit:[^;]+;)?$/.test(
    tail.startsWith(";") ? tail.slice(1) : tail,
  );
}
export function refreshSymbols() {
  const rasters = [], symbols = [...views.values()].filter((el) => {
    if (!(el instanceof HTMLImageElement)) {
      return false;
    }
    if (el.hasAttribute("data-symbol-path")) {
      return true;
    }
    rasters.push(el);
    return false;
  });
  // Batch reads before writes; computed styles are live, so keep only scalar values.
  const titles = symbols.flatMap((el) => {
    const title = el.parentElement?.matches("button[data-button-style]") && el.parentElement.querySelector(":scope > [data-exact-text]");
    if (!title) {
      return [];
    }
    const own = getComputedStyle(el), font = getComputedStyle(title), style = { color: font.color };
    for (const [axis, prop] of [["size", "fontSize"], ["weight", "fontWeight"]]) {
      if (own.getPropertyValue(`--exact-symbol-${axis}-authored`).trim() !== "1") {
        style[prop] = font[prop];
      }
    }
    return [[el, style]];
  });
  for (const [el, style] of titles) {
    Object.assign(el.style, style);
  }
  const configs = symbols.map((el) => {
    const cs = getComputedStyle(el);
    return {
      el,
      point: parseFloat(cs.fontSize) * (parseFloat(cs.getPropertyValue("--exact-symbol-scale")) || 1),
      weight: Number(cs.fontWeight),
      objectFit: cs.objectFit,
      position: cs.objectPosition || "50% 50%",
      rtl: cs.direction === "rtl"
    };
  });
  for (const { el, point, weight, rtl } of configs) {
    const path = el.getAttribute("data-symbol-path"), filled = el.hasAttribute("data-symbol-fill"), nonzero = el.hasAttribute("data-symbol-nonzero"), mirror = rtl && el.hasAttribute("data-symbol-mirror"), box = el.getAttribute("data-symbol-viewbox") || "0 0 24 24", source = el.getAttribute("data-symbol-source"), key = `${path}:${filled}:${point}:${weight}:${box}:${nonzero}:${mirror}:${source}`;
    if (!path && !el.dataset.symbolSource?.startsWith("symbol:sf/") && el.dataset.symbolSource !== "symbol:" && el.symbolRefusal !== el.dataset.symbolSource) {
      log(`image ${el.dataset.symbolSource} refused: unknown symbol role`);
      el.symbolRefusal = el.dataset.symbolSource;
    }
    if (el.symbolKey !== key) {
      el.symbolKey = key;
      const [width, height] = symbolSize(box, point, source);
      el.symbolMask = symbolMask(path, filled, nonzero, box, width, height, weight, mirror);
      el.symbolPlaceholder = symbolPlaceholder(width, height);
    }
    syncSymbolPlaceholder(el, refreshSymbols);
    if (el.style.getPropertyValue("--exact-symbol-mask").trim() !== el.symbolMask) {
      el.style.setProperty("--exact-symbol-mask", el.symbolMask);
    }
  }
  // Sources can set intrinsic size synchronously; percentage padding must resolve against the resulting layout.
  const fits = configs.map(({ el, point, objectFit, position }) => [el, symbolFit(el,
    ...symbolSize(el.getAttribute("data-symbol-viewbox") || "0 0 24 24", point, el.getAttribute("data-symbol-source")), objectFit), position]);
  for (const [el, fit, position] of fits) {
    if (el.style.getPropertyValue("--exact-symbol-fit").trim() !== fit) el.style.setProperty("--exact-symbol-fit", fit);
    if (el.style.getPropertyValue("--exact-symbol-position").trim() !== position) el.style.setProperty("--exact-symbol-position", position);
  }
  for (const [el, writes] of rasters.map((el) => [el, tintFits(el)[1]])) for (const [name, value] of writes) el.style.setProperty(name, value);
}
export function writeValue(el, value, filtered = host.inputField === el) {
  host.page?.wrote?.(el);
  // A focused control a batch disables keeps its text until it has lost the focus (`blurDisabledFocus`): a value written
  // meanwhile, by its blur's handlers too, waits for that, and a later write replaces it.
  if (host.disabledFocus?.has(el)) {
    if (el === document.activeElement || blurring) {
      host.disabledFocus.set(el, [value, filtered]);
      return;
    }
    host.disabledFocus.set(el, undefined);
  }
  // An option's value getter falls back to its label, so a bound value equal to the label is written still: the
  // attribute holds it when the label changes.
  if (el.localName === "option") {
    if (el.getAttribute("value") !== value) {
      el.value = value;
    }
    return;
  }
  if (el.exactMarkup) {
    el.exactMarkup.setValue(value, filtered);
    return;
  }
  if (el instanceof HTMLTextAreaElement) {
    el.exactSourceValue = String(value);
  }
  value = fieldText(el, value);
  const old = el.value;
  if (old === value) {
    heldValues.delete(el);
    return;
  }
  if (composing.has(el)) {
    heldValues.set(el, [value, filtered]);
    return;
  }
  heldValues.delete(el);
  replaceFieldText(el, value, filtered);
}
// A focused control a batch disables (`applyProps`) loses the focus once the batch is applied (commit.js `apply`): its
// blur's handlers, and a composition's end, dispatch actions whose batches must not land among this one's ops. Until
// the blurs are over it keeps the text it holds, so the `change` its blur fires carries what was typed, and a value a
// batch wrote (`writeValue`) lands after them. The batches those handlers apply call this again: the outer call blurs
// the controls they disable too, as the iteration reaches them, and then writes every held value.
let blurring = false;
export function blurDisabledFocus() {
  if (blurring) {
    return;
  }
  blurring = true;
  try {
    for (const el of host.disabledFocus.keys()) {
      if (el === document.activeElement && (el.matches(":disabled") || el.hasAttribute("disabled"))) {
        el.blur();
      }
    }
  } finally {
    blurring = false;
  }
  for (const [el, held] of host.disabledFocus) {
    host.disabledFocus.delete(el);
    if (held) {
      writeValue(el, ...held);
    }
  }
}
export function syncMarkup(el, ariaDisabledAuthored = false) {
  if (el.exactMarkup) {
    el.exactMarkup.sync(ariaDisabledAuthored);
    return;
  }
  if (el.exactDecorations) {
    el.exactDecorations.sync();
  } else if (el instanceof HTMLTextAreaElement && el.hasAttribute("data-decorations")) {
    loadDecorations(el);
  }
  if (!(el instanceof HTMLTextAreaElement) || (el.getAttribute("markup") !== "markdown" && !el.hasAttribute("data-atoms")) || markupPending.has(el)) {
    return;
  }
  markupPending.add(el);
  (loadOnce(host, "markupModule", () => moduleReady.then(() => loadAfterPaint("./markup-editor.js", "installMarkupEditor")))).then((install) => {
    const id = Number(el.dataset.view), live = (node) => views.get(id) === node && node.isConnected && !retiredViews.has(node);
    if (composing.has(el)) {
      return;
    }
    // Keep the native marked range until its final input has committed.
    markupPending.delete(el);
    if (!live(el) || (el.getAttribute("markup") !== "markdown" && !el.hasAttribute("data-atoms"))) {
      return;
    }
    install(el, {
      live,
      replace(node) {
        const from = views.get(id);
        from?.exactDrop?.retire();
        from?.exactUnload?.abort();
        from?.exactIntersect?.();
        from?.exactComposeClear?.();
        views.set(id, node);
        attach(node, id, el.exactHandlers);
        // A moved field's editor is moved in its place, and its events go through the field's declaration.
        if (from && "exactPortalParent" in from) {
          declare(node, from.exactPortalParent);
        }
        if (from?.$exactHatch) node.$exactHatch = true;
      },
      // (the old node's first entry lets go: the new one is observed)
      select(node, payload) {
        if (live(node) && host.inputReady && node.exactHandlers.includes("select")) {
          send(host.wasm.exact_dispatch(id, 21, writeIn(payload), now()));
        }
      }
    });
  }).catch((error) => {
    markupPending.delete(el);
    console.error("exact: Markdown editor:", error);
  });
}
// @ref LLP 1094.000 D6 — the first node that turns draggable loads the drag-out glue, which then hears every drag from
// the app's live views. Until it listens, a node the app made draggable waits, written `false`, and a drag that begins
// in it, or at an element around it where the down's point is in it, as a link's around its image pressed on the image,
// is cancelled, a field's drag of text too, so no drag begins without the node's data. Another script's draggable keeps
// its own drag. The presses followed from the glue's load are the listener's once it listens, so a field held then
// keeps its node off. A load that fails, or a listener that fails as it starts, is logged and tried again on one timer
// while a live node waits. Each retry uses a fresh URL for the entire module, including its bundled input helper,
// since the browser keeps failures by URL.
const liveView = (el) => views.get(Number(el.dataset?.view)) === el && !retiredViews.has(el);
const dragOutWait = new AbortController();
const waitingInput = typeof document === "object" ? observeDragInput(document, dragOutWait.signal) : undefined;

/** Whether `el` waits; a node no longer a live view stops waiting. */
function waitingView(el) {
  if (!host.dragOutWaiting?.has(el)) return false;
  if (liveView(el)) return true;
  host.dragOutWaiting.delete(el);
  return false;
}

export function loadDragOut() {
  if (host.dragOutTimer) return;
  const tries = host.dragOutTries ?? 0;
  loadOnce(host, "dragOutModule", () => loadAfterPaint(tries ? `./drag-out.js?try=${tries}` : "./drag-out.js", "listenDragOut").then((listen) => {
    const controller = new AbortController(), live = new Set([...(host.dragOutWaiting ?? [])].filter(waitingView));
    try {
      listen(document, liveView, { signal: controller.signal, input: waitingInput, waiting: live });
      for (const el of live) globalThis.exact.writeDraggable(el, el.exactDraggable);
    } catch (e) {
      // Nothing of a listener that failed stays: its listeners go, the nodes wait again, and the next try loads anew.
      controller.abort();
      for (const el of live) el.setAttribute("draggable", "false");
      delete globalThis.exact.listenDragOut;
      throw e;
    }
    host.dragOutListening = true;
    dragOutWait.abort();
    host.dragOutWaiting = null;
  }), (e) => {
    host.dragOutTries = tries + 1;
    log(`drag-out module: ${e}`);
    host.dragOutTimer = setTimeout(() => {
      host.dragOutTimer = null;
      for (const el of host.dragOutWaiting ?? []) waitingView(el);
      if (host.dragOutWaiting?.size) loadDragOut();
    }, Math.min(30000, 1000 * 2 ** tries));
  });
}

function* ancestorElements(el) {
  for (let at = elementOf(el); at; at = at.parentElement) yield at;
}

/** Whether the nearest draggable in `ancestors` waits. The listener also ignores SVG draggable marks. */
function waits(ancestors) {
  for (const at of ancestors) {
    if (waitingView(at)) return true;
    if (at.namespaceURI !== "http://www.w3.org/2000/svg" && at.matches('[draggable="true" i]')) return false;
  }
  return false;
}
/** Cancels a waiting view's drag even when the browser starts it at an ancestor, such as a link around a pressed
 * image. Another script's draggable keeps its own drag, including an SVG drag in Chromium or WebKit. */
function waitingDrag(event) {
  // A script's `dragstart` is no drag.
  if (event.isTrusted === false) return;
  const target = event.target;
  if (target.matches?.('[draggable="true" i]') && !waitingView(target)) return;
  if (target.localName === "img") {
    const path = dragPathFrom(waitingInput, event);
    if (path.length) {
      if (waits(path)) event.preventDefault();
      return;
    }
  }
  const element = elementOf(target);
  const down = downForDrag(waitingInput, event, element);
  const at = (element && pressedAt(down, event, element)) ?? document.elementFromPoint?.(event.clientX, event.clientY);
  if (waits(ancestorElements(target)) || (at && target.contains?.(at) && waits(ancestorElements(at)))) event.preventDefault();
}

/** Writes `el`'s `draggable` through the drag-out glue, which keeps the app's value on the node (drag-out.js). Until
 * the glue listens, a node made draggable waits, `false`, which a link or an image needs to drag nothing of its own,
 * and any other value is written as it is. */
export function writeDraggable(el, value) {
  if (host.dragOutListening) return void globalThis.exact.writeDraggable(el, value);
  el.exactDraggable = value;
  if (value === "true") {
    if (!host.dragOutWaiting) document.addEventListener("dragstart", waitingDrag, { capture: true, signal: dragOutWait.signal });
    (host.dragOutWaiting ??= new Set()).add(el);
    el.setAttribute("draggable", "false");
    loadDragOut();
    return;
  }
  host.dragOutWaiting?.delete(el);
  if (value == null) el.removeAttribute("draggable");
  else el.setAttribute("draggable", value);
}

export function applyProps(el, set, clear, adopting = false) {
  const writeText = (value) => {
    if (el.childElementCount === 0) {
      if (el.textContent !== value) el.textContent = value;
      return;
    }
    // Keep child run elements intact: a valued text's own text is its leading text node.
    const n = el.firstChild;
    if (n?.nodeType !== 3) {
      if (value) el.prepend(value);
    } else if (!value) {
      n.remove();
    } else if (n.data !== value) {
      n.data = value;
    }
  };
  // A focused control this batch disables loses the focus once the batch is applied (`blurDisabledFocus`).
  if (set?.disabled === "true" && el === document.activeElement && !host.disabledFocus?.has(el)) {
    (host.disabledFocus ??= new Map()).set(el, undefined);
  }
  syncMedia(el, set, clear);
  const row = set?.["data-listitemkey"] !== undefined || el.$listPosition !== undefined;
  if (row && (!el.$listPosition || set?.["aria-posinset"] !== undefined || set?.["aria-setsize"] !== undefined)) {
    const [position, count] = el.$listPosition ?? [];
    el.$listPosition = [set?.["aria-posinset"] ?? position, set?.["aria-setsize"] ?? count];
  }
  if (set && "data-scrolldocument" in set) {
    scrollDocs.add(el);
  }
  if (set && "data-hatch" in set && (!host.hatchWords || host.hatchWords.includes(set["data-hatch"]))) {
    el.$exactHatch = true;
  }
  let sandboxChanged = false;
  for (const name of clear || []) {
    if (name === "draggable") {
      writeDraggable(el, null);
      continue;
    }
    if (name === "tabindex") {
      el.exactAuthoredTabIndex = null;
      if (
        el.exactHandlers?.some((k) => ["focus", "blur", "press"].includes(k)) &&
        !el.matches("input, button, select, textarea, a[href], summary") &&
        !el.exactMarkup
      ) {
        el.tabIndex = 0;
        continue;
      }
    }
    if (name === "aria-labelledby") el.exactAuthoredLabelledBy = null;
    if (el instanceof HTMLIFrameElement && name === "src") {
      appFrameSource(el, null);
      iframeLoading.set(el, true);
    } else if (name === "src" || name === "poster") {
      el[`exactApp-${name}`] = null;
      el[`exactAppUnwatch-${name}`]?.();
      el[`exactAppUnwatch-${name}`] = null;
    }
    if (el instanceof HTMLIFrameElement && name === "sandbox" && el.hasAttribute("sandbox")) {
      sandboxChanged = true;
    }
    if (name === "scrollFollowEnd") {
      followScroll(el, false);
    } else if (name === "scrollTop" || name === "scrollLeft") {
      delete el["$" + name];
      const pending = pendingScrolls.get(el);
      if (pending) {
        delete pending[name];
      }
    } else if (name === "text") {
      if (el.localName === "time") {
        el.exactTimeText = null;
      }
      if (el.localName === "time" && el.childElementCount) {
        el.exactLiveTime?.text(null);
      } else if (el.getAttribute("markup") !== "markdown" && !el.hasAttribute("data-atoms")) {
        writeText("");
      }
    } else if (name === "value") {
      el.exactValue = undefined;
      if (el.localName === "option") {
        el.removeAttribute("value");
      } else {
        writeValue(el, "");
      }
    } else if (name === "scrollTop" || name === "scrollLeft") {
      el["$" + name] = undefined;
    } else if (name === "checked") {
      el.exactChecked = undefined;
      el.checked = false;
    } else if (name === "data-action") {
      el.removeAttribute(name);
      el.style.touchAction = "";
    } else if (name === "autofocus") {
      el.exactAutofocus = false;
      el.removeAttribute(name);
    } else if (name === "inert") {
      el.authoredInert = false;
      el.inert = false;
    } else if (name === "href" && htmlAnchor(el)) {
      writeLinkHref(el, null);
    } else if (name === "role") {
      if (!projectedRole(el)) el.removeAttribute(name);
    } else {
      el.removeAttribute(name);
    }
  }
  // Set `decoding` and `loading` before `src` on an `<img>` (LLP 1145 D6).
  if (el instanceof HTMLImageElement && set) {
    for (const hint of ["decoding", "loading"]) {
      if (hint in set && set[hint] !== null && el.getAttribute(hint) !== set[hint]) {
        el.setAttribute(hint, set[hint]);
      }
    }
  }
  for (const [name, value] of Object.entries(set || {})) {
    if (row && (name === "role" || name === "aria-posinset" || name === "aria-setsize")) continue;
    if (el instanceof HTMLImageElement && (name === "decoding" || name === "loading")) {
      continue;
    }
    if (name === "draggable") {
      writeDraggable(el, value);
      continue;
    }
    if (name === "tabindex") el.exactAuthoredTabIndex = value;
    if (name === "aria-labelledby") el.exactAuthoredLabelledBy = value;
    if (el instanceof HTMLIFrameElement && name === "sandbox" && el.getAttribute("sandbox") !== value) {
      sandboxChanged = true;
    }
    if (el instanceof HTMLImageElement && name === "src" && value.startsWith("symbol:")) {
      el.symbolSource = value;
    } else if (name === "scrollFollowEnd") {
      followScroll(el, value === "true");
    } else if (name === "scrollTop" || name === "scrollLeft") {
      const offset = Number(value);
      // Where the scroller opens when its page arrives (fragment.js, LLP 1153 D5.1).
      el["$" + name] = Number.isFinite(offset) ? offset : undefined;
      if (Number.isFinite(offset)) {
        pendingScrolls.set(el, {
          ...pendingScrolls.get(el),
          [name]: offset
        });
      }
    } else if (name === "text") {
      if (el.localName === "time") {
        el.exactTimeText = value;
      }
      if (el.localName === "time" && el.childElementCount) {
        el.exactLiveTime?.text(value);
      } else if (el.getAttribute("markup") !== "markdown" && !el.hasAttribute("data-atoms")) {
        writeText(value);
      }
    } else if (name === "markupPieces") {
      if (!renderMarkup(el, value, adopting)) continue;
      if (el.hasAttribute("data-atoms") && !globalThis.exact.atoms) {
        loadAfterPaint("./atoms.js", "atoms").then(() => {
          if (el.isConnected) {
            renderMarkup(el, value);
          }
        });
      }
    } else if (name === "contextpopover") {
      el.setAttribute(name, value);
      if (!el.exactContext) {
        el.exactContext = true;
        el.addEventListener("contextmenu", (e) => {
          if (e.$cp || !el.getAttribute(name) || editMenu(e.target) || el.matches(":disabled") || inertAncestor(el)) {
            return;
          }
          e.$cp = 1;
          e.preventDefault();
          e.stopPropagation();
          contextAt(e, () => {
            if (!el.isConnected || el.matches(":disabled") || inertAncestor(el)) {
              return;
            }
            const p = liveById(el.getAttribute(name) ?? "");
            if (p && !openPopover(p)) {
              return [p, el];
            }
          });
        });
      }
    } else if (name === "aria-keyshortcuts") {
      const chord = resolveShortcuts(value);
      if (!chord) el.removeAttribute(name);
      else el.setAttribute(name, chord);
    } else if (name === "data-action") {
      el.setAttribute(name, value);
      el.style.touchAction = "none";
    } else if (name === "value") {
      writeValue(el, value);
      if (valuedControl(el)) {
        el.exactValue = value;
      }
    } else if (name === "checked") {
      el.exactChecked = value === "true";
      el.checked = el.exactChecked;
    } else if (name === "inert") {
      el.authoredInert = value === "true";
      el.inert = el.authoredInert;
    } else if (name === "autofocus") {
      el.exactAutofocus = value === "true";
      if (!el.exactAutofocus) {
        el.removeAttribute(name);
      }
    } else if (name === "disabled" || name === "readonly" || name === "multiple" || el instanceof HTMLMediaElement && [
      "autoplay",
      "controls",
      "loop",
      "muted",
      "playsinline",
      "disablepictureinpicture",
      "disableremoteplayback"
    ].includes(name)) {
      if (value === "true") {
        el.setAttribute(name, "");
      } else {
        el.removeAttribute(name);
      }
    } else if (el instanceof HTMLIFrameElement && (name === "src" && appFrameSource(el, value) || /^(partition|appleAllowsBackForwardNavigationGestures|appleAllowsMagnification|appleInactiveSchedulingPolicy)$/i.test(name) && (el["$" + name] = value, true))) {} else {
      const app = (name === "src" || name === "poster") && (el[`exactApp-${name}`] = value.startsWith("app:/") ? value : null);
      if ((name === "src" || name === "poster") && !app && el[`exactAppUnwatch-${name}`]) {
        el[`exactAppUnwatch-${name}`]();
        el[`exactAppUnwatch-${name}`] = null;
      }
      const href = name === "href" ? linkHref(value) : value;
      const v = href !== value ? href : app ? appSource(el, name, value)
        : name === "src" && !(el instanceof HTMLIFrameElement) && value.startsWith("data:") && value.length > DATA_LIMIT
          ? (log(`image refused: a data: source is over ${DATA_LIMIT} bytes`), "")
          : name === "src" || name === "href" || name === "poster" ? localAssetURL(value) : value;
      const same = el.getAttribute(name) === v;
      // setting what is there reloads an adopted iframe or video
      if (el instanceof HTMLIFrameElement && name === "src") {
        el.exactSource = value;
        if (!same) {
          iframeLoading.set(el, true);
        }
      }
      // kept: the sandbox decides a `data:` one
      if (navigates(el, name) && !(name === "src" ? frameURL(value, "sandbox" in set ? set.sandbox : el.getAttribute("sandbox")) : navigableURL(value))) {
        if (name === "href" && htmlAnchor(el)) writeLinkHref(el, null);
        refuseURL(el, name, value);
      } else if (name === "href" && htmlAnchor(el)) {
        writeLinkHref(el, value, v);
      } else if (name === "role") {
        if (!same) el.setAttribute(name, v);
        authorRole(el);
      } else if (!same && v !== null) {
        el.setAttribute(name, v);
      }
    }
  }
  if (!host.inputReady && (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || el instanceof HTMLButtonElement)) {
    const disabled = set && "disabled" in set ? set.disabled === "true" : clear?.includes("disabled") ? false : authoredDisabled.get(el) ?? el.disabled;
    authoredDisabled.set(el, disabled);
    el.disabled = true;
  }
  if (el instanceof HTMLIFrameElement && sandboxChanged) {
    iframeLoading.set(el, true);
    const source = dataURL(el.exactSource) ? frameURL(el.exactSource, el.getAttribute("sandbox")) ? el.exactSource : "about:blank" : el.getAttribute("src");
    // the new sandbox decides a `data:` source again
    el.setAttribute("src", source ?? "about:blank");
    if (source === null) {
      el.removeAttribute("src");
    }
  }
  if (el instanceof HTMLIFrameElement) {
    commitGuestOrigin(el);
  }
  if (set && "value" in set || clear?.includes("value")) {
    settleValue(el);
  }
  syncMarkup(el, Boolean(set && "aria-disabled" in set || clear?.includes("aria-disabled")));
  // a valued control shows its committed value when it changes, not another prop (LLP 1069.001 D4, amended)
  if (set && ("viewportFit" in set || "interactiveWidget" in set) || clear?.some((n) => n === "viewportFit" || n === "interactiveWidget")) {
    syncViewportFit();
  }
  if (set && ("data-dropaccept" in set || "data-dropreject" in set || "data-springload" in set)
    || clear?.some((n) => n === "data-dropaccept" || n === "data-dropreject" || n === "data-springload")) {
    if (globalThis.exact?.documents?.refreshDrag) globalThis.exact.documents.refreshDrag(el);
    else {
      (el.ownerDocument ?? globalThis.document)?.[Symbol.for("exact.earlyDragState")]?.owe?.(true);
      if (set && set["data-springload"] && set["data-springload"] !== "false") documentsGlue().then(() => globalThis.exact.documents.refreshDrag(el));
    }
  }
  if (set && "data-exact-wakelock" in set && !host.wakeLock) {
    holdWake();
  }
  if (set && "data-exact-orientationlock" in set && !host.orientationLock) {
    holdOrientation();
  }
}
export function syncViewportFit() {
  const first = root.firstElementChild;
  // Any fit but the default, `cover` or `contain`, as the JS shell writes it
  const fit = first?.getAttribute("viewportFit");
  const widget = first?.getAttribute("interactiveWidget");
  const meta = document.querySelector("meta[name=\"viewport\"]");
  const want = "width=device-width, initial-scale=1" + (fit && fit !== "auto" ? `, viewport-fit=${fit}` : "") + (widget ? `, interactive-widget=${widget}` : "");
  if (meta && meta.content !== want) {
    meta.content = want;
  }
  fitVisualViewport(root, widget === "resizes-content");
}
