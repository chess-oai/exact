// The inline declarations the host's navigation glue owns on an element, such as where a context menu's press was
// (popover.js), held per element so that a write of the element's whole inline style keeps them. The runtime replaces
// an element's `cssText` in its `style` op and when motion puts an author's style back; each such write goes through
// `carry`, which drops any copy of an owned declaration from the text (a snapshot taken while it was written) and
// appends the current one, in the same write, so no style change event sees the element without it.

// A `<form>`'s named controls shadow its members, `style` among them, so its inline declarations are reached through the
// platform's own getter.
let styleOf;
/** `el`'s inline style declarations. */
export const inlineStyle = (el) => {
  if (styleOf === undefined) styleOf = (globalThis.HTMLElement?.prototype && Object.getOwnPropertyDescriptor(HTMLElement.prototype, "style")?.get) ?? null;
  return styleOf && el instanceof HTMLElement ? styleOf.call(el) : el.style;
};

/** Each element's owned declarations, by name, and their text once a carry has built it. */
const owned = new WeakMap();
/** Every name the glue has owned on any element: a style text holding one carries a copy from when it was written
 * (a motion snapshot), which no longer stands once it is dropped. */
const ever = new Set();

/** Write `value` as the element's own `name`, held until `drop`. */
export function own(el, name, value) {
  let held = owned.get(el);
  if (!held) owned.set(el, (held = { names: new Map(), text: null }));
  ever.add(name);
  held.names.set(name, value);
  held.text = null;
  inlineStyle(el).setProperty(name, value);
}

/** Remove the element's `name` and stop holding it. */
export function drop(el, name) {
  const held = owned.get(el);
  if (!held?.names.delete(name)) return;
  if (held.names.size) held.text = null;
  else owned.delete(el);
  inlineStyle(el).removeProperty(name);
}

/** `text`, an inline style about to replace the element's, without any copy of a declaration the glue owns or owned
 * (the browser's parser takes them out, so a quoted `;` stays its value's) and with the element's owned declarations as
 * they are now. */
export function carry(el, text) {
  let out = text;
  if (out.includes("--exact-") && [...ever].some((name) => out.includes(name))) {
    scratch ??= document.createElement("div").style;
    scratch.cssText = out;
    for (const name of ever) scratch.removeProperty(name);
    out = scratch.cssText;
  }
  const held = owned.get(el);
  if (!held) return out;
  held.text ??= [...held.names].map(([name, value]) => `;${name}:${value}`).join("");
  return out + held.text;
}
let scratch;
