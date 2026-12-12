// Package pictures on the JS target (pictures.js; LLP 1133.019 D2) after a commit: the pass that finds literal sources
// and the boxes that left the page looks under the root only after a commit that brought, took or rewrote a picture
// there, or started or ended an exit (#3718), so a keystroke into a field beside a chat's package avatars, and the
// count's text it rewrites, looks for none. The boxes shown outside the root, in a portal's holder, are looked over
// after every commit. Stand-in document, MutationObserver and DOM prototypes, which navigation/watch.js reads through.
import { test, expect, mock } from "bun:test";

mock.module("./rt.js", () => ({ After: [], PropHooks: {}, inflight: { n: 0 }, onEnd: () => {}, onMount: (f) => f(), owner: () => null, say: () => {} }));
const nav = await import("../web/navigation.js");
mock.module("./navigation.js", () => nav);
const { After } = await import("./rt.js");
const { packagePictures } = await import("./pictures.js");

// The watch calls the prototypes' methods, so each answers from its instance's `holds`, `attribute` and `select`.
class StandInNode {
  static DOCUMENT_POSITION_FOLLOWING = 4;
  get nodeType() { return 1; }
  contains(node) { return this.holds?.(node) ?? false; }
  compareDocumentPosition() { return StandInNode.DOCUMENT_POSITION_FOLLOWING; }
}
class StandInElement extends StandInNode {
  constructor(own) { super(); Object.assign(this, own); }
  hasAttribute(name) { return this.getAttribute(name) !== null; }
  getAttribute(name) { return this.attribute?.(name) ?? null; }
  querySelectorAll(selector) { return this.select?.(selector) ?? []; }
}

/** A literal `swatch:red` box under the root, the stand-ins pictures.js reads, `admitted`, admission's answer, and
 * `looked`, the searches for pictures under the root. */
function portalStage() {
  const prior = { document: globalThis.document, MutationObserver: globalThis.MutationObserver, getComputedStyle: globalThis.getComputedStyle, Node: globalThis.Node, Element: globalThis.Element };
  const urls = { create: URL.createObjectURL, revoke: URL.revokeObjectURL };
  const stage = { records: [], revoked: [], attributes: { "data-exact-picture": "swatch:red" }, inRoot: true, admitted: true, looked: 0 };
  stage.img = new StandInElement({
    isConnected: true, closest: () => null, dispatchEvent() {}, getBoundingClientRect: () => ({ width: 8, height: 8 }),
    attribute: (name) => stage.attributes[name], setAttribute: (name, v) => { stage.attributes[name] = String(v); }, removeAttribute: (name) => { delete stage.attributes[name]; },
  });
  // A row with no picture, which a commit may bring.
  stage.row = new StandInElement({});
  const pictures = () => (stage.inRoot && stage.attributes["data-exact-picture"] != null ? [stage.img] : []);
  const root = new StandInElement({ holds: (node) => (node === stage.img ? stage.inRoot : node === stage.row), select: (selector) => (selector === "[data-exact-picture]" ? pictures() : []) });
  Object.assign(globalThis, { Node: StandInNode, Element: StandInElement });
  globalThis.MutationObserver = class { observe() {} disconnect() {} takeRecords() { return stage.records.splice(0); } };
  globalThis.getComputedStyle = () => ({ objectFit: "fill" });
  globalThis.document = { documentElement: {}, getElementById: (id) => (id === "exact-root" ? root : null), querySelectorAll: () => (stage.looked++, pictures()) };
  URL.createObjectURL = () => "blob:red";
  URL.revokeObjectURL = (url) => stage.revoked.push(url);
  const why = () => (stage.admitted ? null : "denied");
  packagePictures({ swatch: "ext.swatch" }, why, () => ({ image: () => new Blob(["red"]) }), why);
  stage.afterCommit = After.at(-1);
  // Its portal's destination went, so its subtree waits in the holder under the body: a removal under the root.
  stage.park = () => {
    stage.inRoot = false;
    stage.records.push({ type: "childList", addedNodes: [], removedNodes: [stage.img] });
  };
  stage.restore = () => {
    Object.assign(globalThis, prior);
    Object.assign(URL, { createObjectURL: urls.create, revokeObjectURL: urls.revoke });
  };
  return stage;
}
const drawn = () => new Promise((done) => setTimeout(done));

test("a commit that rewrites a count's text or brings a row with no picture looks for none; one that rewrites a source does", () => {
  const stage = portalStage();
  try {
    stage.afterCommit();
    expect([stage.looked, stage.img.$picture]).toEqual([1, "swatch:red"]);
    const count = { data: "2" };
    for (let i = 0; i < 3; i++) {
      stage.records.push({ type: "characterData", target: count, attributeName: null, oldValue: count.data });
      count.data = String(3 + i);
      stage.afterCommit();
    }
    stage.records.push({ type: "childList", addedNodes: [stage.row], removedNodes: [] });
    stage.afterCommit();
    expect(stage.looked).toBe(1);
    stage.attributes["data-exact-picture"] = "swatch:blue";
    stage.records.push({ type: "attributes", target: stage.img, attributeName: "data-exact-picture", oldValue: "swatch:red" });
    stage.afterCommit();
    expect([stage.looked, stage.img.$picture]).toEqual([2, "swatch:blue"]);
  } finally {
    stage.restore();
  }
});

test("a picture shown in a portal's holder, outside the root, is let go when it leaves, though the root did not change", async () => {
  const stage = portalStage();
  try {
    stage.afterCommit();
    await drawn();
    expect(stage.attributes.src).toBe("blob:red");
    stage.park();
    stage.afterCommit();
    expect(stage.revoked).toEqual([]);
    // A later commit removes it from the holder, which changes nothing under the root.
    stage.img.isConnected = false;
    stage.afterCommit();
    expect(stage.revoked).toEqual(["blob:red"]);
  } finally {
    stage.restore();
  }
});

test("a picture refused, then let in while its portal's holder keeps it outside the root, is let go when it leaves", async () => {
  const stage = portalStage();
  try {
    stage.admitted = false;
    stage.afterCommit();
    stage.park();
    stage.afterCommit();
    // A permission granted since: the next commit, which changes nothing under the root, asks again and shows it.
    stage.admitted = true;
    stage.afterCommit();
    await drawn();
    expect(stage.attributes.src).toBe("blob:red");
    stage.img.isConnected = false;
    stage.afterCommit();
    expect(stage.revoked).toEqual(["blob:red"]);
  } finally {
    stage.restore();
  }
});
