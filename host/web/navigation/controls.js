import { log } from "./routes.js";
import { textSource, textPosition } from "./selection.js";
// LLP 1069.001 D4: restore controlled choices after options change or an edit is refused.
// After the input action (`acted`), keep the person's choice.
const VALUED = new Set([
  "range",
  "date",
  "time",
  "datetime-local"
]);
const isSelect = (el) => typeof HTMLSelectElement !== "undefined" && el instanceof HTMLSelectElement;
const isInput = (el) => typeof HTMLInputElement !== "undefined" && el instanceof HTMLInputElement;
const isOption = (el) => typeof HTMLOptionElement !== "undefined" && el instanceof HTMLOptionElement;
const isTextArea = (el) => typeof HTMLTextAreaElement !== "undefined" && el instanceof HTMLTextAreaElement;
export const valuedControl = (el) => isSelect(el) || isInput(el) && VALUED.has(el.type);
export function settleValue(el, acted = false) {
  const c = isOption(el) ? el.parentElement : el;
  if (acted) {
    return;
  }
  if (c && valuedControl(c) && c.exactValue !== undefined && c.value !== c.exactValue) {
    c.value = c.exactValue;
  }
}
// What `type <id> <value>` sets rather than types into (D9): the valued controls, a checkbox (or `switch`), which a
// value turns on or off, and a radio, which `true` checks (x2apps survey #2).
export const typedControl = (el) => valuedControl(el) || isInput(el) && (el.type === "checkbox" || el.type === "radio");
// A browser text field's `select` is HTML's. The editor supplies its own `select`
// for a textarea with Markdown or atoms. Both are source fields (LLP 1045 D6).
export const textField = (el) => isTextArea(el) ? el.getAttribute("markup") !== "markdown" && el.getAttribute("data-atoms") === null : isInput(el) && !typedControl(el) && el.type !== "file", sourceField = (el) => !!el?.exactMarkup || isTextArea(el) || textField(el);
export const editMenu = (target) => {
  const f = target.closest("input,textarea,[contenteditable]");
  return !!f && (!isInput(f) || textField(f));
};
// a `contextmenu` from a text field, a textarea or an editable region opens the browser's edit menu and runs no handler (review b5-b 3); a control's input (a checkbox, switch, radio, range, date, time or file) has no such menu, so its node's handler runs and its popover opens, as Chrome sends the event and macOS runs it (#487)
// Host kinds 40–42 carry UTF-16 start,end,direction before the field’s text.
export const fieldSelection = (el) => {
  const end = el.value.length;
  return `${el.selectionStart ?? end},${el.selectionEnd ?? end},${el.selectionDirection ?? "none"},`;
};
// Restore unchecked peers first so the committed radio wins; an absent bound value is uncontrolled.
export function settleRadios(el, bound) {
  const group = el.name ? [...document.querySelectorAll("input[type=\"radio\"]")].filter((r) => r.name === el.name) : [el];
  for (const r of group) {
    if (bound(r) === false && r.checked) {
      r.checked = false;
    }
  }
  for (const r of group) {
    if (bound(r) === true && !r.checked) {
      r.checked = true;
    }
  }
}
// DOM selection offsets count the line endings the widget actually displays.
export function fieldText(el, text) {
  if (el.localName === "textarea" || el.exactMarkup) return text.replace(/\r\n?/g, "\n");
  if (el.localName === "input" && /^(text|search|password|url|tel|email)$/.test(el.type)) {
    text = text.replace(/[\r\n]/g, "");
    if (el.type === "url" || el.type === "email") return text.replace(/^[\t\f ]+|[\t\f ]+$/g, "");
  }
  return text;
}
// Both web targets use the field's post-edit selection, in UTF-16 offsets (LLP 1102 §3.16).
export function replaceFieldText(el, value, filtered = true) {
  const markup = el.exactMarkup ?? el.$markup;
  if (markup) return markup.setValue(value, filtered);
  const old = el.value;
  if (el.ownerDocument?.activeElement !== el || !filtered && old === "" ||
      el.localName !== "textarea" && !(el.localName === "input" && /^(text|search|password|tel|url)$/.test(el.type))) {
    el.value = value;
    return;
  }
  const start = el.selectionStart, end = el.selectionEnd;
  let prefix = 0, suffix = 0;
  const limit = Math.min(old.length, value.length);
  while (prefix < limit && old[prefix] === value[prefix]) prefix++;
  while (suffix < limit - prefix && old[old.length - suffix - 1] === value[value.length - suffix - 1]) suffix++;
  const oldEnd = old.length - suffix, newEnd = value.length - suffix;
  const carry = p => p <= prefix ? p : p < oldEnd ? (filtered ? Math.min(p, newEnd) : newEnd) : newEnd + p - oldEnd;
  const direction = el.selectionDirection;
  el.setRangeText(value.slice(prefix, newEnd), prefix, oldEnd, "preserve");
  el.setSelectionRange(carry(start), carry(end), direction);
}
export function setFieldSelection(el, args, log) {
  const [id, start, end, direction] = args ?? [];
  if (!el) {
    return log(`setSelectionRange "${id}" refused: no live node with that id`);
  }
  if (el.matches("[data-exact-text], [data-exact-text] *")) {
    const size = textSource(el).length, clamp = (n) => Math.min(size, Number(n) >>> 0), b = clamp(end), a = Math.min(clamp(start), b);
    const [an, ao] = textPosition(el, a), [bn, bo] = a === b ? [an, ao] : textPosition(el, b, true);
    getSelection().setBaseAndExtent(...direction === "backward" ? [
      bn,
      bo,
      an,
      ao
    ] : [
      an,
      ao,
      bn,
      bo
    ]);
    return;
  }
  if (typeof el.setSelectionRange !== "function") {
    return log(`setSelectionRange "${id}" refused: not a text field or text`);
  }
  try {
    el.setSelectionRange(start, end, direction);
  } catch (error) {
    log(`setSelectionRange "${id}" refused: ${el.exactMarkup ? error.message : `an input type=${el.type} has no text selection`}`);
  }
}
// @ref LLP 1069.001, 2026-10-12 — HTML's range edit, plus one input to synchronize the app's value; no undo step (the Markdown editor's makes one and its own input, LLP 1045 D1).
export function setFieldRangeText(el, args, log) {
  const [id, text, ...range] = args;
  if (!el) {
    return log(`setRangeText "${id}" refused: no live node with that id`);
  }
  if (typeof el.setRangeText !== "function") {
    return log(`setRangeText "${id}" refused: not a text field`);
  }
  // a Markdown textarea before its editor loads is a plain source editor
  try {
    el.setRangeText(text, ...range);
  } catch (error) {
    return log(`setRangeText "${id}" refused: ${el.exactMarkup ? error.message : error.name}`);
  }
  if (!el.exactMarkup) {
    el.dispatchEvent(new InputEvent("input", {
      inputType: "insertReplacementText",
      data: text,
      bubbles: true
    }));
  }
}
// Edit data is length-prefixed in UTF-8; commas and newlines are valid text.
function inputPayload(el, e) {
  return `${e.inputType ?? ""},${+e.cancelable},${+!!e.isComposing},${e.data == null ? -1 : new TextEncoder().encode(e.data).length},${e.data ?? ""}${fieldSelection(el)}${el.value}`;
}
export function controlEvent(el, kind, on, dispatch) {
  if (kind === "select" || kind === "selectionchange") {
    return void ((kind === "select" ? textField : sourceField)(el) && on(kind, () => dispatch(kind === "select" ? 42 : 52, fieldSelection(el) + el.value)));
  }
  if (kind === "beforeinput") {
    return on(kind, (e) => dispatch(53, inputPayload(el, e), e));
  }
  if (el.type === "checkbox") {
    return on(kind, () => {
      dispatch(kind === "change" ? 24 : 25, String(el.checked));
      if (el.exactChecked !== undefined && el.checked !== el.exactChecked) {
        el.checked = el.exactChecked;
      }
    });
  }
  if (el.type === "radio") {
    return on(kind, () => {
      dispatch(kind === "change" ? 1 : 23, el.value);
      settleRadios(el, (r) => r.exactChecked);
    });
  }
  if (kind === "change") {
    return on("change", () => {
      const field = textField(el) || el.exactMarkup?.plainAtoms ||
        isTextArea(el) && el.hasAttribute("data-atoms") && el.getAttribute("markup") !== "markdown";
      dispatch(field ? 41 : 1, (field ? fieldSelection(el) : "") + el.value);
      settleValue(el, true);
    });
  }
  on("input", (e) => {
    const value = el.value;
    if (el.getAttribute("emojiPicker") === "true") {
      if (e.isComposing) {
        return;
      }
      el.value = "";
      const clusters = [...new Intl.Segmenter(undefined, { granularity: "grapheme" }).segment(value)];
      if (clusters.length !== 1 || !(/\p{Emoji_Presentation}/u.test(value) || /[\uFE0F\u20E3]/u.test(value) && /\p{Emoji}/u.test(value))) {
        return;
      }
      return void dispatch(23, value);
    }
    dispatch(sourceField(el) ? 54 : 23, sourceField(el) ? inputPayload(el, e) : value);
    settleValue(el, true);
  });
}
// Composition session events on plain text fields (LLP 1005): start at DOM compositionstart, end (capture,
// ahead of held-value rewrite) after any committing `input`, before later edits, keys, change or blur. `release` ends
// the field's hold on the app's values where the app ended a composition the browser may compose on.
export function compositionSession(e, { has, live, deliver, release }) {
  const compInput = ev => /composition/i.test(ev.inputType ?? "");
  const target = () => e._exactEditor ?? e;
  const active = () => e.ownerDocument?.activeElement === target();
  const isLocked = x => !!(x.disabled || x.readOnly || x.hasAttribute?.("disabled") || x.hasAttribute?.("readonly"));
  const locked = () => isLocked(e) || (target() !== e && isLocked(target()));
  const afterInput = ev => { if (s.pending && compInput(ev)) { s.text = e.value; if (!/^delete/i.test(ev.inputType)) flush(); } };
  const clear = () => { s.pending = false; clearTimeout(s.timer); e.removeEventListener("input", afterInput); };
  const flush = () => { if (s.pending) { clear(); deliver("compositionend", s.text); } };
  const close = () => {
    if (s.pending) flush();
    else if (s.open) { const value = s.heard ?? e.value; s.open = s.pre = false; s.shut = true; s.heard = undefined; deliver("compositionend", value); }
  };
  // A field already focused at bind time (adoption) may already be composing. `shut`: the app ended the session, and the
  // browser may compose on; its composing `input`s reopen none until it stops (its own end or next start, or an edit
  // that does not compose) or the field takes the focus again, so one composition ends once. `heard` is what the app
  // has heard of a composition a served page replays (document-glue.js), which its end passes if the app ends it as it
  // replays.
  const s = { open: false, pre: active(), shut: false, pending: false, text: "", timer: 0, blurs: 0, heard: undefined, clear, close };
  e.addEventListener("compositionstart", () => {
    const b = s.blurs, focused = active();
    close();
    s.pre = s.shut = false;
    if (!live() || s.blurs !== b || (focused && !active()) || locked() || (!has("compositionstart") && !has("compositionend"))) return;
    s.open = true;
    deliver("compositionstart", e.value);
    // A start whose handler took the field's editing ends as it begins. One whose handler took the focus ended as it
    // left, and the browser composes on, here if the handler gave the focus back.
    if (locked()) close();
    if (!s.open) {
      s.shut = true;
      release();
    }
  });
  e.addEventListener("compositionend", () => {
    s.shut = false;
    if (!s.open && !s.pre) return;
    s.open = s.pre = false;
    if (!has("compositionend") || !live()) return;
    s.pending = true;
    s.text = e.value;
    s.timer = setTimeout(flush, 0);
    e.addEventListener("input", afterInput);
  }, true);
  e.addEventListener("beforeinput", ev => { if (!compInput(ev)) { if (s.pending) flush(); else if (!ev.isComposing) { s.pre = false; close(); s.shut = false; } } }, true);
  e.addEventListener("input", ev => {
    if (s.pending) compInput(ev) ? (s.text = e.value) : flush();
    else if (!ev.isComposing) s.shut = false;
    else if (!s.shut && (has("compositionstart") || has("compositionend"))) s.open = true;
  }, true);
  e.addEventListener("focus", () => { s.shut = false; }, true);
  e.addEventListener("keydown", flush, true);
  e.addEventListener("change", ev => { if (s.pending) flush(); else if (s.open && ev.isTrusted && !active()) close(); }, true);
  e.addEventListener("blur", () => { s.blurs++; s.pre = false; close(); }, true);
  return s;
}

// Capture may move to another element before the physical up. Suppress that
// contact's click wherever it lands. A new down with the same id supersedes it.
let cancelledClick = null;
export function suppressPointerClick(id) {
  if (cancelledClick === null) {
    const clear = () => {
      cancelledClick = null;
      window.removeEventListener("click", click, true);
      window.removeEventListener("pointerdown", down, true);
    };
    const down = e => { if (e.pointerId === cancelledClick) clear(); };
    const click = e => {
      if (!e.isTrusted || !(e.pointerId === cancelledClick || e.pointerId == null && e.detail > 0)) return;
      clear(); e.preventDefault(); e.stopImmediatePropagation();
    };
    window.addEventListener("pointerdown", down, true);
    window.addEventListener("click", click, true);
  }
  cancelledClick = id;
}

// Mouse and pen pointer capture for held pointer contacts (LLP 1005 §3, #2778):
// capture on the pressed element (skipping form controls/editors whose native
// drag or popup owns its pointer, such as WebKit's range slider thumb) so drags
// continue past the browser window edge and across iframes. If the captured
// element leaves the DOM mid-drag, transfer capture to the innermost surviving
// holder. On lift, suppress the browser's capture-retargeted click whenever an
// uncaptured release at that viewport point would not have clicked an
// interactive control under the pressed element.
const NON_CAPTURE = "input,textarea,select,[contenteditable]";
const INTERACTIVE = 'button,a[href],input,select,textarea,summary,label,[data-exact-on~="press"]';

export function capturePointer(ev) {
  if (ev.pointerType === "touch" || ev.pointerId === undefined || ev.exactPointerCap !== undefined) return;
  const cap = ev.target instanceof Element ? ev.target : ev.target?.parentElement;
  if (!cap?.setPointerCapture || cap.closest?.(NON_CAPTURE)) return;
  try {
    cap.setPointerCapture(ev.pointerId);
    ev.exactPointerCap = cap;
  } catch {}
}

export function recapturePointer(ev, start, holder) {
  const cap = start.exactPointerCap;
  if (!cap || cap.isConnected || !holder?.isConnected || !holder.setPointerCapture) return;
  try {
    holder.setPointerCapture(ev.pointerId);
    start.exactPointerCap = holder;
  } catch {}
}

export function holdsPointerCapture(start, id) {
  return !start.exactPan && Boolean(start.exactPointerCap?.hasPointerCapture?.(id));
}

export function releaseCapturedPointer(start, id) {
  const cap = !start.exactPan && start.exactPointerCap;
  if (cap?.hasPointerCapture?.(id)) try { cap.releasePointerCapture(id); } catch {}
}

export function reconcileCapturedClick(ev, start) {
  if (ev.exactPointerClickChecked || ev.button !== 0 || start.exactPan) return;
  ev.exactPointerClickChecked = true;
  const cap = start.exactPointerCap;
  if (!cap?.hasPointerCapture?.(ev.pointerId)) return;
  const root = cap.getRootNode?.();
  const hit = (root?.elementFromPoint ? root : document).elementFromPoint?.(ev.clientX, ev.clientY);
  if (!hit || hit.localName === "iframe") return suppressPointerClick(ev.pointerId);
  const down = start.target instanceof Element ? start.target : cap;
  if (!down.isConnected) return suppressPointerClick(ev.pointerId);
  if (cap === down && down.contains(hit)) return;
  let common = down.parentElement;
  while (common && !common.contains(hit)) common = common.parentElement;
  if (!common || common === document.documentElement || common === document.body || common.id === "exact-root") {
    return suppressPointerClick(ev.pointerId);
  }
  for (let n = down; n && n !== common; n = n.parentElement) {
    if (n.matches?.(INTERACTIVE) || n.exactHandlers?.includes?.("press")) {
      return suppressPointerClick(ev.pointerId);
    }
  }
}
