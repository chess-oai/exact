// What the passes that run after each commit or batch (the projection, the focus's arrival, the pictures' discovery)
// read of a host root's tree, kept from a MutationObserver's records instead of found again by a selector over the
// whole tree, which costs more with every row the page holds. A watch keeps a generation, which moves with any change
// under the root or to the document element's attributes, so a pass that finds the generation it last read knows the
// tree has not changed; one for the attributes a pass names, which a text or another attribute written leaves where it
// was; and the elements carrying each attribute those passes have asked for. Apart from them, a document's elements
// with each id asked for (`withId`).
// Added elements a take scans one by one; past this many, one query over the whole root is cheaper than a query each.
const SCANNED_MAX = 64;
// An attribute name a selector can hold as it is.
const NAME = /^[A-Za-z_][\w-]*$/;
const watches = new WeakMap();
const attribute = (name) => {
  if (!NAME.test(name)) throw new Error(`treeWatch: ${JSON.stringify(name)} is not an attribute name a selector can hold`);
};

/** The watch of `root`'s tree, made at its first use. */
export function treeWatch(root) {
  let watch = watches.get(root);
  // The server renderer's DOM and the differential driver's have no observer that reports (modes.js `observing`).
  if (!watch) watches.set(root, watch = globalThis.MutationObserver?.prototype.takeRecords ? observed(root) : unobserved(root));
  return watch;
}

// Elements are read through the DOM's prototypes: a `<form>`'s controls named after its properties shadow them (HTML's
// [LegacyOverrideBuiltIns]), as navigation/lists.js reads them. Only a DOM whose observer reports reaches these.
let nodeTypeGet, ownerDocGet;
/** A node's type through the DOM's prototype, which reads a node another window made, though that node fails this
 * window's `instanceof`. */
export const nodeType = (node) => (nodeTypeGet ??= Object.getOwnPropertyDescriptor(Node.prototype, "nodeType").get).call(node);
const ownerDoc = (node) => (ownerDocGet ??= Object.getOwnPropertyDescriptor(Node.prototype, "ownerDocument").get).call(node);
const has = (el, name) => Element.prototype.hasAttribute.call(el, name);
const query = (el, selector) => Element.prototype.querySelectorAll.call(el, selector);
export const contains = (node, other) => globalThis.MutationObserver?.prototype.takeRecords ? Node.prototype.contains.call(node, other) : node.contains(other);
const rootNode = (node) => Node.prototype.getRootNode.call(node);
/** A sort's comparison of two nodes of one tree, by their order in it. */
export const inTreeOrder = (a, b) => (Node.prototype.compareDocumentPosition.call(a, b) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1);

/** Whether `records` leave anything different, and each attribute they leave different, as its target and name. A
 * write that leaves an attribute or a text as it was changes nothing, such as a pass writing what is already there or
 * setting and clearing a mark in one go. */
function changes(records) {
  let changed = false;
  // Each target's first old value of each attribute written, or of its text (a `null` name).
  const before = new Map(), written = [];
  for (const record of records) {
    if (record.type === "childList" || record.attributeNamespace) {
      changed = true;
      continue;
    }
    const values = before.get(record.target) ?? new Map();
    before.set(record.target, values);
    if (!values.has(record.attributeName)) values.set(record.attributeName, record.oldValue);
  }
  for (const [target, values] of before) {
    for (const [name, old] of values) {
      if ((name === null ? target.data : Element.prototype.getAttribute.call(target, name)) === old) continue;
      changed = true;
      if (name !== null) written.push([target, name]);
    }
  }
  return { changed, written };
}

// The document element's attributes (its `lang`, `dir`, the scroll marks) restyle what the passes read under every
// root. One observer counts their changes for all of them and holds none, so a root that leaves is collected. A
// document element that replaces the one observed is a change too, and so is the first read, even of a document with
// none.
let documentGeneration = 0, documentObserver = null, documentElement;
function documentChanges() {
  if (document.documentElement !== documentElement) {
    documentObserver?.disconnect();
    documentElement = document.documentElement;
    documentObserver = new MutationObserver((records) => {
      if (changes(records).changed) documentGeneration++;
    });
    if (documentElement) documentObserver.observe(documentElement, { attributeOldValue: true });
    documentGeneration++;
  }
  if (changes(documentObserver.takeRecords()).changed) documentGeneration++;
  return documentGeneration;
}

function observed(root) {
  // The elements under the root carrying each attribute asked for, by its name in lower case (an HTML document reports
  // an HTML element's attribute names in lower case and matches them in any case), with a generation that moves when
  // one arrives or leaves, or the attribute is written with another value under the root. Each is found at its first
  // read, so a page that only reads the tree's generation (one with no navigation root) never queries for one; from
  // then on a take adds what arrived, drops what left and follows each of its attributes written.
  const carriers = new Map();
  let generation = 0, selector = "";
  const under = (node) => node !== root && contains(root, node);
  const add = (el) => {
    for (const kept of carriers.values()) {
      if (!has(el, kept.name)) continue;
      kept.set.add(el);
      kept.generation++;
    }
  };
  const scan = () => {
    for (const kept of carriers.values()) {
      kept.set.clear();
      kept.generation++;
    }
    for (const el of query(root, selector)) add(el);
  };
  const leave = (el) => {
    for (const kept of carriers.values()) if (kept.set.delete(el)) kept.generation++;
  };
  const take = (records) => {
    if (!records.length) return;
    const { changed, written } = changes(records);
    if (changed) generation++;
    if (!carriers.size) return;
    // Elements only: a text replaced, as a count's on each keystroke, holds no carrier.
    const removed = new Set(), added = new Set();
    const listItemCarrier = carriers.get("data-exact-list-item");
    for (const record of records) {
      if (record.type !== "childList") continue;
      if (listItemCarrier && nodeType(record.target) === 1 && has(record.target, listItemCarrier.name)) {
        listItemCarrier.generation++;
      }
      for (const node of record.removedNodes) if (nodeType(node) === 1) removed.add(node);
      for (const node of record.addedNodes) if (nodeType(node) === 1) added.add(node);
    }
    for (const [target, name] of written) {
      const kept = carriers.get(name.toLowerCase());
      if (!kept) continue;
      // One taken out is still reported until the records are next delivered: written there, it carries nothing here.
      if (!under(target)) {
        if (kept.set.delete(target)) kept.generation++;
        continue;
      }
      kept.generation++;
      if (has(target, kept.name)) kept.set.add(target);
      else kept.set.delete(target);
    }
    if (added.size > SCANNED_MAX) return scan();
    // A node moved within the root is reported removed and added again: what is still under the root stays. What
    // left is a removed element or one it still holds, so only their subtrees are read, not every carrier kept; one
    // that lost its attribute after it left was dropped as it was written.
    for (const node of removed) {
      if (under(node)) continue;
      leave(node);
      for (const el of query(node, selector)) leave(el);
    }
    for (const el of added) {
      if (!under(el)) continue;
      add(el);
      for (const inner of query(el, selector)) add(inner);
    }
  };
  const observer = new MutationObserver(take);
  observer.observe(root, { subtree: true, childList: true, attributeOldValue: true, characterDataOldValue: true });
  const carried = (name) => {
    attribute(name);
    let kept = carriers.get(name.toLowerCase());
    if (!kept) {
      carriers.set(name.toLowerCase(), kept = { name, set: new Set(), generation: 0 });
      selector = [...carriers.values()].map((c) => `[${c.name}]`).join(", ");
      for (const el of query(root, `[${name}]`)) kept.set.add(el);
    }
    return kept;
  };
  return {
    /** With no names, the tree's generation. With attribute names, theirs: it moves only when an element carrying one
     * of them arrives under the root or leaves it, or one of them is written there with another value. */
    generation(...names) {
      take(observer.takeRecords());
      if (!names.length) {
        // Both counts only grow, so their sum moves exactly when either does.
        return generation + documentChanges();
      }
      let sum = 0;
      for (const name of names) sum += carried(name).generation;
      return sum;
    },
    /** The elements under the root (not the root) carrying attribute `name`, in tree order. Ordering compares
     * siblings by walking between them, so a pass asks this only for an attribute few elements carry. */
    carrying(name) {
      take(observer.takeRecords());
      return [...carried(name).set].sort(inTreeOrder);
    },
  };
}

// Each document's elements with each id asked for, by id, kept from one observer's records: the Back control and a
// route's named scroller are found among them, since a query over a route or the document reads every row it holds.
const documentIds = new WeakMap();
const ID = (id) => `[id="${CSS.escape(id)}"]`;
// The ids a document keeps, the most recently asked: a projection asks for its root's Back name and each shown route's
// scroller name, though an app may name a scroller for each route it ever showed.
const IDS_MAX = 64;
/** The elements of `doc` whose id is `id`, in tree order, as `doc.querySelectorAll('[id="…"]')` lists them. They are
 * kept for a DOM whose observer reports changes, and queried for any other. */
export function withId(doc, id) {
  if (!id) throw new Error("withId: an empty id is no id");
  if (!globalThis.MutationObserver?.prototype.takeRecords) return [...doc.querySelectorAll(ID(id))];
  let ids = documentIds.get(doc);
  if (!ids) documentIds.set(doc, ids = idsOf(doc));
  return ids(id);
}
/** The strict descendants of `container` whose id is `id`, in tree order, read through the DOM's prototypes when an
 * observer reports so a `<form>`'s controls cannot shadow `contains`, `getRootNode`, or `querySelectorAll`. */
export function descendantsWithId(container, id, doc, named) {
  const observed = !!globalThis.MutationObserver?.prototype.takeRecords;
  const targetDoc = doc ?? (observed ? ownerDoc(container) : container.ownerDocument);
  const root = observed ? rootNode(container) : container.getRootNode?.();
  if (targetDoc && root === targetDoc) {
    const list = named ?? withId(targetDoc, id);
    return list.filter((el) => el !== container && contains(container, el));
  }
  return [...(observed ? query(container, ID(id)) : container.querySelectorAll(ID(id)))];
}
function idsOf(doc) {
  // Each id asked for, with the elements of the document that have it, the most recently asked last; and the id each
  // of those elements is kept under.
  const byId = new Map(), keptAs = new Map();
  let selector = "";
  // An element is placed by what it is now: out of the set it was kept in, and into that of its id while it is in the
  // document.
  const place = (el) => {
    const was = keptAs.get(el);
    if (was !== undefined) {
      byId.get(was).delete(el);
      keptAs.delete(el);
    }
    const id = Element.prototype.getAttribute.call(el, "id"), set = contains(doc, el) && byId.get(id);
    if (set) {
      set.add(el);
      keptAs.set(el, id);
    }
  };
  // What arrived, left, or had its id written is placed again, with what a subtree that arrived or left holds.
  const take = (records) => {
    if (!byId.size) return;
    const touched = new Set();
    for (const record of records) {
      if (record.type === "attributes") {
        touched.add(record.target);
        continue;
      }
      for (const nodes of [record.removedNodes, record.addedNodes]) {
        for (const node of nodes) {
          if (nodeType(node) !== 1) continue;
          touched.add(node);
          for (const el of query(node, selector)) touched.add(el);
        }
      }
    }
    for (const el of touched) place(el);
  };
  const observer = new MutationObserver(take);
  observer.observe(doc, { subtree: true, childList: true, attributeFilter: ["id"] });
  return (id) => {
    take(observer.takeRecords());
    let set = byId.get(id);
    byId.delete(id);
    if (!set) {
      if (byId.size === IDS_MAX) {
        const [oldest, left] = byId.entries().next().value;
        for (const el of left) keptAs.delete(el);
        byId.delete(oldest);
      }
      set = new Set(doc.querySelectorAll(ID(id)));
      for (const el of set) keptAs.set(el, id);
      selector = [...byId.keys(), id].map(ID).join(", ");
    }
    byId.set(id, set);
    return [...set].sort(inTreeOrder);
  };
}

/** Where nothing reports changes, every read finds the tree changed and queries it. */
function unobserved(root) {
  let generation = 0;
  return {
    generation: (...names) => (names.forEach(attribute), ++generation),
    carrying: (name) => (attribute(name), [...root.querySelectorAll(`[${name}]`)]),
  };
}
