// Runs inside Playwright's host page. Opens three iframes (serve, fresh, adopt)
// so each realm has a clean global scope and ES module graph.
export function installBrowserRunner({ mdBuiltData, realmDocuments, stateField }) {
  const REPLAY_SITE = 'data-exact-replay';
  function nextTask() {
    return new Promise(resolve => {
      const { port1, port2 } = new MessageChannel();
      port1.onmessage = () => {
        port1.close();
        port2.close();
        resolve();
      };
      port2.postMessage(null);
    });
  }

  function openRealm(mode, { head = '', root = '' } = {}) {
    return new Promise((ok, fail) => {
      const iframe = document.createElement('iframe');
      iframe.style.cssText = 'width:400px;height:300px;border:0;position:fixed;left:0;top:0';
      iframe.addEventListener('load', () => {
        const win = iframe.contentWindow;
        if (!win?.__oracle?.rt) return fail(new Error(`realm ${mode} failed to load runtime`));
        win.__exactMarkdownBuilt = mdBuiltData;
        ok({ iframe, win, doc: win.document, ...win.__oracle });
      }, { once: true });
      iframe.addEventListener('error', () => fail(new Error(`realm ${mode} iframe error`)), { once: true });
      iframe.srcdoc = realmDocuments[mode].replace(/<!--oracle-(head|root)-->/g, (_, part) => part === 'head' ? head : root);
      document.body.appendChild(iframe);
    });
  }

  const isolation = el => [el.style.getPropertyValue('isolation'), el.style.getPropertyPriority('isolation')].join('!');

  function normalizedAttrs(el, { ignorePaint, ignoreIsolation, ignoreReplay, rowView }) {
    const map = [];
    for (let i = 0; i < el.attributes.length; i++) {
      const { name, value } = el.attributes[i];
      if (name === 'style' || (ignorePaint && name === 'data-exact-paint') || (ignoreReplay && name === REPLAY_SITE)) continue;
      map.push([name, name === 'data-view' && rowView ? '<row>' : value]);
    }
    const props = [], s = el.style;
    for (let i = 0; i < s.length; i++) {
      const name = s[i];
      if (ignoreIsolation && name === 'isolation') continue;
      const val = s.getPropertyValue(name), prio = s.getPropertyPriority(name);
      if (val) props.push(`${name}:${val}${prio ? `!${prio}` : ''}`);
    }
    if (props.length) { props.sort(); map.push(['style', props.join(';')]); }
    map.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));
    return map;
  }

  const describeNode = n => !n ? 'null' : n.nodeType === 1 ? `<${n.localName}>`
    : n.nodeType === 3 ? `#text(${JSON.stringify(n.data)})` : n.nodeType === 8 ? `<!--${n.data}-->` : `nodeType=${n.nodeType}`;

  function virtualRowView(el, views) {
    if (!views || !el.hasAttribute('data-listitemkey')) return false;
    const id = Number(el.getAttribute('data-view'));
    return Number.isSafeInteger(id) && id > 0 && views.get(id) === el ? true : null;
  }

  function diffNode(a, b, path, opts) {
    if (a.nodeType !== b.nodeType) return `${path}: nodeType differs (adopted=${describeNode(a)}, fresh=${describeNode(b)})`;
    if (a.nodeType === 3) return a.data === b.data ? null : `${path}: text differs (adopted=${JSON.stringify(a.data)}, fresh=${JSON.stringify(b.data)})`;
    if (a.nodeType === 8) return opts.exactComments && a.data !== b.data ? `${path}: comment data differs` : null;
    if (a.nodeType !== 1) return null;
    if (a.localName !== b.localName || a.namespaceURI !== b.namespaceURI) {
      return `${path}: element differs (adopted=${a.namespaceURI}:${a.localName}, fresh=${b.namespaceURI}:${b.localName})`;
    }
    const aView = virtualRowView(a, opts.adoptViews), bView = virtualRowView(b, opts.freshViews);
    if (aView === null || bView === null) {
      const el = aView === null ? a : b;
      return `${path}: data-view ${JSON.stringify(el.getAttribute('data-view'))} in the ${aView === null ? 'adopted' : 'fresh'} DOM does not resolve to its virtual row`;
    }
    const ignorePaint = Boolean(opts.servedIsolation);
    const ignoreIsolation = opts.servedIsolation?.has(a) && opts.servedIsolation.get(a) === isolation(a)
      && !b.style.getPropertyValue('isolation');
    const ignoreReplay = opts.servedReplay?.get(a) === a.getAttribute(REPLAY_SITE);
    const aa = normalizedAttrs(a, { ignorePaint, ignoreIsolation, ignoreReplay, rowView: aView });
    const ba = normalizedAttrs(b, { ignorePaint, rowView: bView });
    if (aa.length !== ba.length) return `${path}<${a.localName}>: attrs differ (adopted=${JSON.stringify(aa)}, fresh=${JSON.stringify(ba)})`;
    for (let i = 0; i < aa.length; i++) {
      if (aa[i][0] !== ba[i][0] || aa[i][1] !== ba[i][1]) {
        return `${path}<${a.localName}>: attr ${aa[i][0]} differs (adopted=${JSON.stringify(aa[i])}, fresh=${JSON.stringify(ba[i])})`;
      }
    }
    if (['input', 'textarea', 'select'].includes(a.localName) && !opts.draftEls?.has(a) && a.value !== b.value) {
      return `${path}<${a.localName}>: value differs (adopted=${JSON.stringify(a.value)}, fresh=${JSON.stringify(b.value)})`;
    }
    const ac = a.childNodes, bc = b.childNodes;
    if (ac.length !== bc.length) return `${path}<${a.localName}>: child count differs (adopted=${ac.length}, fresh=${bc.length})`;
    for (let i = 0; i < ac.length; i++) {
      const err = diffNode(ac[i], bc[i], `${path}/${i}`, opts);
      if (err) return err;
    }
    return null;
  }

  function diffRoots(aRoot, bRoot, opts) {
    const ac = aRoot.childNodes, bc = bRoot.childNodes;
    if (ac.length !== bc.length) return `#exact-root: child count differs (adopted=${ac.length}, fresh=${bc.length})`;
    for (let i = 0; i < ac.length; i++) {
      const err = diffNode(ac[i], bc[i], `#exact-root/${i}`, opts);
      if (err) return err;
    }
    return null;
  }

  const makeSignals = (rt, initial) => ({
    bools: initial.bools.map(v => rt.sig(v)),
    opts: initial.opts.map(v => rt.sig(v)),
    lists: initial.lists.map(v => rt.sig([...v])),
    texts: initial.texts.map(v => rt.sig(v)),
    mds: initial.mds.map(v => rt.sig(v)),
    titles: initial.titles.map(v => rt.sig(v)),
  });

  function applyCommit(rt, signals, ops) {
    return rt.commit(() => {
      for (const { kind, slot, value } of ops) rt.W(signals[stateField[kind]][slot], value);
    });
  }

  function buildNodes(rt, parent, nodes, signals, rec, ctx) {
    for (const n of nodes) {
      const key = ctx.prefix ? `${ctx.prefix}/n${n.id}` : `n${n.id}`;
      if (n.kind === 'elem') {
        const attrs = n.paintBox ? { ...(n.attrs ?? {}), 'data-exact-f': '1', 'data-exact-zi': '2' } : (n.attrs ?? 0);
        const el = (n.svg ? rt.hs : rt.h)(parent, n.tag, 0, attrs, n.text ?? 0);
        rec.elements.set(key, el);
        if (n.boundText !== null) rt.P(el, 'text', () => signals.texts[n.boundText]());
        else if (n.useBound && ctx.bound) rt.P(el, 'text', () => `m:${ctx.bound()}`);
        else if (n.bindRow && ctx.item) rt.P(el, 'text', () => `${ctx.item()}:${ctx.index()}`);
        if (n.surface) rt.cv(el);
        if (n.markdown !== null) rt.md(el, () => signals.mds[n.markdown](), null);
        if (n.children.length) buildNodes(rt, el, n.children, signals, rec, ctx);
      } else if (n.kind === 'button') {
        const attrs = { 'data-exact-on': 'press', ...(n.testId ? { 'data-testid': n.testId } : {}) };
        const el = rt.h(parent, 'button', 0, attrs, n.bindRow ? 0 : n.label);
        rt.controlSite(el, n.id);
        rec.elements.set(key, el);
        if (n.bindRow && ctx.item) rt.P(el, 'text', () => `${n.label}:${ctx.item()}`);
        rt.on(el, 'press', () => rec.heard.push({ kind: 'click', instKey: key, el }), rt.onPress);
      } else if (n.kind === 'input') {
        const attrs = { type: 'text', 'data-exact-on': 'input', ...(n.testId ? { 'data-testid': n.testId } : {}) };
        const el = rt.h(parent, 'input', 0, attrs, 0);
        rt.controlSite(el, n.id);
        rec.elements.set(key, el);
        rt.on(el, 'input', v => rec.heard.push({ kind: 'input', instKey: key, value: v, el }), rt.onValue);
      } else if (n.kind === 'md') {
        const el = rt.h(parent, 'div', 0, 0, 0);
        rt.md(el, () => signals.mds[n.slot](), null);
      } else if (n.kind === 'head') {
        const titleFn = n.bindRow && ctx.item
          ? () => `${signals.titles[n.slot]()}:${ctx.item()}`
          : () => signals.titles[n.slot]();
        rt.hd(parent, { headTitle: titleFn, headDescription: () => `Description of ${titleFn()}` });
      } else if (n.kind === 'if') {
        const a0 = p2 => buildNodes(rt, p2, n.a0, signals, rec, { ...ctx, prefix: `${key}/a0` });
        const a1 = n.a1 !== null ? (p2 => buildNodes(rt, p2, n.a1, signals, rec, { ...ctx, prefix: `${key}/a1` })) : undefined;
        rt.when(parent, () => (n.forKey !== null && ctx.item?.() !== n.forKey) || signals.bools[n.slot](), a0, a1);
      } else if (n.kind === 'match') {
        const a0 = (p2, bound) => buildNodes(rt, p2, n.a0, signals, rec, { ...ctx, prefix: `${key}/a0`, bound });
        const a1 = n.a1 !== null ? (p2 => buildNodes(rt, p2, n.a1, signals, rec, { ...ctx, prefix: `${key}/a1` })) : undefined;
        rt.match(parent, () => signals.opts[n.slot](), a0, a1);
      } else if (n.kind === 'virtual') {
        const port = rt.h(parent, 'div', 0, { style: 'height:100px;overflow:auto', ...(n.attrs ?? {}) }, 0);
        rec.vl(port, signals.lists[n.slot], item => item(), (p2, item, index) =>
          buildNodes(rt, p2, n.row, signals, rec, { ...ctx, prefix: `${key}/r:${JSON.stringify(item())}`, item, index }),
        { est: 20, pw: [], ph: [100], init: 2, alignEnd: true, fixed: [
          () => {},
          p2 => rt.h(p2, 'span', 0, 0, 'footer'),
        ] });
        if (n.slack) port.$list.feedback({
          port_main: 100, cross: 400, offset: 0, padding: [0, 0], measurements: [], scroll_sequence: 0,
        }, new Map(), {});
      } else if (n.kind === 'for') {
        const listFn = n.forKey !== null && ctx.item
          ? () => (ctx.item() === n.forKey ? signals.lists[n.slot]() : ['f0'])
          : () => signals.lists[n.slot]();
        rt.each(parent, listFn, item => item(), (p2, item, index) => {
          buildNodes(rt, p2, n.row, signals, rec, { ...ctx, prefix: `${key}/r:${JSON.stringify(item())}`, item, index });
        }, 1);
      }
    }
  }

  // The parsed projection locates the served nodes. The plan and states say
  // which region changes and whether each control's declaration, arm and key
  // path are still active in the client.
  function modelServed(root, { nodes, server, client, deferRows }, localFallback) {
    let keepsPage = true;
    const replaced = new Map(), controls = [];
    function replace(nodes, boundary) {
      for (const n of nodes) {
        replaced.set(n, boundary);
        replace(n.childNodes, boundary);
      }
    }
    function rebuild(nodes, key, waitingRow) {
      if (waitingRow) waitingRow.changed = true;
      else if (!localFallback) keepsPage = false;
      replace(nodes, { key });
    }
    function stream(siblings) {
      let i = 0;
      return {
        get index() { return i; },
        take(type, key) {
          const node = siblings[i++];
          if (node?.nodeType !== type) throw new Error(`modeled ${key}: expected node type ${type}, found ${describeNode(node)}`);
          return node;
        },
        range: (start, end) => siblings.slice(start, end),
        done(key) {
          if (i !== siblings.length) throw new Error(`modeled ${key}: ${siblings.length - i} unclaimed nodes`);
        },
      };
    }
    function walk(plan, cursor, prefix, rowKey, inClient, waitingRow) {
      for (const n of plan) {
        const key = prefix ? `${prefix}/n${n.id}` : `n${n.id}`;
        if (n.kind === 'head') {
          cursor.take(8, key);
        } else if (['if', 'match', 'for'].includes(n.kind)) {
          cursor.take(8, key);
          const start = cursor.index;
          let changed;
          if (n.kind === 'for') {
            const order = state => n.forKey !== null && rowKey !== undefined && rowKey !== n.forKey
              ? ['f0'] : state.lists[n.slot];
            const keys = order(server), clientKeys = order(client);
            changed = !sameKeys(keys, clientKeys);
            const bracketed = n.row.length !== 1 || ['head', 'if', 'match', 'for'].includes(n.row[0].kind);
            for (const [i, rk] of keys.entries()) {
              if (bracketed) cursor.take(8, key);
              const rowPath = `${key}/r:${JSON.stringify(rk)}`, startRow = cursor.index;
              // The boot clock allows only the first single-element row to
              // adopt eagerly. Until region-local fallback, a mismatch within
              // a waiting row rebuilds the row without refusing the page.
              const wait = deferRows && !localFallback && !waitingRow && !changed && !bracketed && i > 0
                ? { changed: false } : null;
              walk(n.row, cursor, rowPath, rk, inClient && clientKeys.includes(rk), waitingRow ?? wait);
              if (wait?.changed) replace(cursor.range(startRow, cursor.index), { key: rowPath });
              if (bracketed) cursor.take(8, key);
            }
          } else {
            const arm = state => n.kind === 'match' ? Number(state.opts[n.slot] == null)
              : Number(!(state.bools[n.slot] || (n.forKey !== null && n.forKey !== rowKey)));
            const active = arm(server);
            changed = active !== arm(client);
            walk((active === 0 ? n.a0 : n.a1) ?? [], cursor, `${key}/a${active}`, rowKey, inClient && !changed, waitingRow);
          }
          if (changed) rebuild(cursor.range(start, cursor.index), key, waitingRow);
          cursor.take(8, key);
        } else {
          const outer = cursor.take(1, key);
          const el = outer.hasAttribute('data-exact-list-item') ? outer.firstElementChild : outer;
          const tag = n.tag ?? (n.kind === 'md' || n.kind === 'virtual' ? 'div' : n.kind);
          if (el?.localName !== tag) throw new Error(`modeled ${key}: expected <${tag}>, found ${describeNode(el)}`);
          if (n.kind === 'input' || n.kind === 'button') controls.push({ kind: n.kind, instKey: key, el, inClient });
          if (n.kind === 'elem' && n.markdown === null) {
            const children = stream([...el.childNodes].filter(child => child.nodeType !== 3 && !child.hasAttribute?.('data-surface')));
            walk(n.children, children, prefix, rowKey, inClient, waitingRow);
            children.done(key);
          }
          if (n.kind === 'virtual') {
            // This fixture has two window anchors and a fixed footer. The spacer
            // and slack are part of the window, alongside the keyed row shells.
            const window = [...el.childNodes].slice(1, -2);
            const keys = server.lists[n.slot].slice(0, n.slack ? 5 : 2);
            const clientKeys = client.lists[n.slot].slice(0, n.slack ? 5 : 2);
            const rows = window.filter(child => child.hasAttribute?.('data-listitemkey'));
            if (rows.length !== keys.length) throw new Error(`modeled ${key}: expected ${keys.length} virtual rows, found ${rows.length}`);
            for (const [i, rk] of keys.entries()) {
              const content = stream([...rows[i].childNodes]);
              walk(n.row, content, `${key}/r:${JSON.stringify(rk)}`, rk, inClient && clientKeys.includes(rk), waitingRow);
              content.done(key);
            }
            if (!sameKeys(server.lists[n.slot], client.lists[n.slot])) rebuild(window, key, waitingRow);
          }
        }
      }
    }
    const sameKeys = (a, b) => a.length === b.length && a.every((k, i) => k === b[i]);
    const cursor = stream([...root.childNodes]);
    walk(nodes, cursor, '', undefined, true, null);
    cursor.done('#exact-root');
    return { keepsPage, replaced, controls };
  }

  function retainChildren(byParent, root, replaced) {
    function walk(parent) {
      const children = [...parent.childNodes].filter(node => !replaced.has(node));
      if (children.length) byParent.set(parent, children);
      for (const child of children) walk(child);
    }
    walk(root);
  }

  function retainHead(byParent, served, fresh, keepsPage) {
    const tagKeys = head => [...head.querySelectorAll('[data-exact-head]')]
      .map(el => JSON.stringify([el.localName, el.getAttribute('name'), el.getAttribute('property'), el.getAttribute('rel')])).sort().join('\n');
    const replaced = new Set();
    // Managed tags form one projection when the page is rebuilt or its head
    // inventory changes. A value change alone updates the existing attribute.
    if (!keepsPage || tagKeys(served) !== tagKeys(fresh)) {
      for (const el of served.querySelectorAll('[data-exact-head]')) replaced.add(el);
    }
    const title = served.querySelector('title');
    if (title && (!keepsPage || title.textContent !== fresh.querySelector('title')?.textContent)) {
      for (const node of title.childNodes) replaced.add(node);
    }
    byParent.set(served.parentNode, [served]);
    retainChildren(byParent, served, replaced);
  }

  function focusInput(r, el, value, start, end) {
    // Firefox needs the new subdocument's layout before it can take focus.
    el.getBoundingClientRect();
    r.win.focus();
    el.focus();
    if (r.doc.activeElement !== el) throw new Error('could not focus the served input');
    el.value = value;
    el.setSelectionRange(start, end, 'backward');
    return { value, start, end, direction: 'backward' };
  }

  function matchesEdit(el, { value, start, end, direction }) {
    return el.value === value && el.selectionStart === start && el.selectionEnd === end && el.selectionDirection === direction;
  }

  globalThis.__runOracleCase = async function runOracleCase(scenario, options) {
    const realms = [];
    async function realm(mode, markup) {
      const r = await openRealm(mode, markup);
      realms.push(r);
      if (mode === 'serve' || scenario.virtual) r.win.__exactRender = true;
      if (scenario.usePaint) r.rt.usePaint(r.paintUse());
      return r;
    }
    const emptyCtx = { prefix: '', item: null, index: null, bound: null };
    function build(r, state) {
      const root = r.doc.getElementById('exact-root'), signals = makeSignals(r.rt, state);
      const rec = { vl: r.vl, elements: new Map(), heard: [] };
      r.rt.mount(p => buildNodes(r.rt, p, scenario.nodes, signals, rec, emptyCtx));
      return root;
    }
    try {
      const [serve, fresh] = await Promise.all([realm('serve'), realm('fresh')]);
      const serveRoot = build(serve, scenario.server);
      if (!scenario.virtual) {
        const h = serve.rt.Head, [title, name, address] = serve.pageSaid();
        const tags = serve.headTags(
          { description: h.headDescription, robots: h.headRobots, canonical: h.headCanonical, image: h.headImage },
          title, name, address, null, null,
        );
        for (const e of serve.doc.head.querySelectorAll('[data-exact-head]')) e.remove();
        for (const [key, attr, v] of tags) {
          const e = serve.doc.createElement(key === 'rel' ? 'link' : 'meta');
          e.setAttribute(key, attr);
          e.setAttribute(key === 'rel' ? 'href' : 'content', v);
          e.setAttribute('data-exact-head', '');
          serve.doc.head.append(e);
        }
      }
      const freshRoot = build(fresh, scenario.client);
      const serialized = serveRoot.innerHTML;
      // The first tr implies a tbody before the following region's opening comment.
      const markup = scenario.impliedBody
        ? serialized.replaceAll('<tbody>', '').replaceAll('</tbody>', '') : serialized;
      const adopt = await realm('adopt', { head: serve.doc.head.innerHTML, root: markup });
      const adoptRoot = adopt.doc.getElementById('exact-root');
      const parseOptions = { exactComments: true };
      const parseErr = diffRoots(serveRoot, adoptRoot, parseOptions)
        ?? diffNode(serve.doc.head, adopt.doc.head, 'head', parseOptions);
      if (parseErr) return { ok: false, invariant: 'PRE', message: 'document parse changed the served DOM: ' + parseErr, detail: markup };
      const { keepsPage, replaced, controls } = modelServed(adoptRoot, scenario, options.localFallback);
      const servedReplay = new Map([...adoptRoot.querySelectorAll(`[${REPLAY_SITE}]`)].map(el => [el, el.getAttribute(REPLAY_SITE)]));
      const retained = new Map(), servedIsolation = new Map();
      retainHead(retained, adopt.doc.head, fresh.doc.head, keepsPage);
      if (keepsPage) {
        retained.set(adoptRoot.parentNode, [adoptRoot]);
        retainChildren(retained, adoptRoot, replaced);
      }
      for (const el of adoptRoot.querySelectorAll('[style]')) {
        if (el.style.getPropertyValue('isolation')) servedIsolation.set(el, isolation(el));
      }
      const servedInputs = controls.filter(control => control.kind === 'input');
      const draftEls = new Set();
      let draftInfo = null;
      if (scenario.draftTarget && servedInputs.length) {
        const picked = servedInputs.find(x => !replaced.has(x.el)) ?? servedInputs[0];
        const edit = focusInput(adopt, picked.el, 'draft-text', 2, 5);
        draftEls.add(picked.el);
        draftInfo = { el: picked.el, edit };
      }

      let earlyInfo = null;
      if (scenario.earlyAct) {
        const pool = scenario.earlyAct.kind === 'input' ? servedInputs : controls.filter(control => control.kind === 'button');
        if (pool.length) {
          const picked = pool[scenario.earlyAct.targetIndex % pool.length];
          const { kind } = scenario.earlyAct;
          const edit = kind === 'input' ? focusInput(adopt, picked.el, scenario.earlyAct.text, 1, 4) : null;
          const snap = kind === 'input'
            ? [picked.el.value, picked.el.checked, picked.el.selectionStart, picked.el.selectionEnd, picked.el.selectionDirection]
            : undefined;
          const tap = { type: kind, target: picked.el, site: picked.el.getAttribute(REPLAY_SITE), ...(snap ? { s: snap } : {}) };
          adopt.win.exact = { taps: () => [tap] };
          const target = keepsPage && picked.inClient
            ? replaced.has(picked.el) ? 'rebuilt' : picked.el : null;
          earlyInfo = { kind, instKey: picked.instKey, target, edit };
        }
      }

      const mutations = [];
      const mo = new adopt.win.MutationObserver(records => mutations.push(...records));
      mo.observe(adopt.doc.documentElement, { childList: true, subtree: true, attributeFilter: [REPLAY_SITE] });

      const slices = [];
      const origNow = Object.getOwnPropertyDescriptor(adopt.win.performance, 'now');
      const origScheduler = Object.getOwnPropertyDescriptor(adopt.win, 'scheduler');
      let nowMs = 1000, stepMs = scenario.deferRows ? 100 : 0;
      adopt.win.performance.now = () => (nowMs += stepMs);
      Object.defineProperty(adopt.win, 'scheduler', {
        value: { postTask(f) { return new Promise(resolve => slices.push(() => resolve(f()))); } },
        configurable: true,
      });

      const adoptSignals = makeSignals(adopt.rt, scenario.client);
      const adoptRec = { vl: adopt.vl, elements: new Map(), heard: [] };
      adopt.rt.checkpoint().kept = new Map();
      try {
        adopt.rt.mount(root => { adoptRec.elements.clear(); buildNodes(adopt.rt, root, scenario.nodes, adoptSignals, adoptRec, emptyCtx); });
        if (!scenario.deferRows && slices.length) return { ok: false, invariant: 'PRE', message: 'a pinned adoption scheduled a waiting-row slice' };
        stepMs = 1;
        const MAX_SLICES = 500;
        for (let ran = 0; slices.length && ran < MAX_SLICES; ran++) slices.shift()();
        if (slices.length) return { ok: false, invariant: 'PRE', message: `waiting-row slice drain exceeded ${MAX_SLICES} slices` };
        await nextTask();
        if (slices.length) return { ok: false, invariant: 'PRE', message: 'a waiting-row slice was scheduled while settling adoption' };
      } finally {
        if (origNow) Object.defineProperty(adopt.win.performance, 'now', origNow);
        else delete adopt.win.performance.now;
        if (origScheduler) Object.defineProperty(adopt.win, 'scheduler', origScheduler);
        else delete adopt.win.scheduler;
        mutations.push(...mo.takeRecords());
        mo.disconnect();
      }

      if (adopt.rt.inflight.n !== 0) return { ok: false, invariant: 'PRE', message: `adopt realm left inflight.n=${adopt.rt.inflight.n}` };

      const fields = realm => JSON.stringify(Object.entries(realm.rt.Head).sort());
      function diff(realm, root) {
        const opts = { servedIsolation, servedReplay, draftEls, adoptViews: adopt.rt.Views, freshViews: realm.rt.Views };
        return diffRoots(adoptRoot, root, opts)
          ?? diffNode(adopt.doc.head, realm.doc.head, 'head', opts)
          ?? (fields(adopt) === fields(realm) ? null : `head fields differ (adopted=${fields(adopt)}, fresh=${fields(realm)})`);
      }

      // O3: when server state equals client state.
      if (options.statesEqual) {
        if (!adopt.rt.journal.some(l => l.endsWith('adopted the document'))) {
          return { ok: false, invariant: 'O3', message: 'equal state missing "adopted the document" journal line', detail: `journal=${JSON.stringify(adopt.rt.journal)}` };
        }
        if (mutations.length !== 0) {
          const added = mutations.reduce((n, r) => n + r.addedNodes.length, 0);
          const removed = mutations.reduce((n, r) => n + r.removedNodes.length, 0);
          return { ok: false, invariant: 'O3', message: `equal state mutated markup (${mutations.length} records: +${added} -${removed})`, detail: `adopted=${adoptRoot.innerHTML} | fresh=${freshRoot.innerHTML}` };
        }
        if (draftInfo) {
          if (adopt.doc.activeElement !== draftInfo.el) return { ok: false, invariant: 'O3', message: 'equal state lost focus on served input' };
          if (!matchesEdit(draftInfo.el, draftInfo.edit)) {
            return { ok: false, invariant: 'O3', message: `equal state altered draft/selection (value=${JSON.stringify(draftInfo.el.value)}, sel=${draftInfo.el.selectionStart}..${draftInfo.el.selectionEnd})` };
          }
        }
      }

      // O5: the modeled target must receive exactly one act, or exactly one drop of its type.
      if (earlyInfo) {
        const { kind, instKey, edit } = earlyInfo, deliver = !!earlyInfo.target;
        const target = earlyInfo.target === 'rebuilt' ? adoptRec.elements.get(instKey) : earlyInfo.target;
        const heard = adoptRec.heard;
        const wrong = heard.find(act => !deliver || act.kind !== kind || act.instKey !== instKey || act.el !== target);
        if (wrong) return { ok: false, invariant: 'O5', check: 'wrong target', message: `early ${kind} on ${instKey} reached wrong element ${wrong.instKey}` };
        const dropped = adopt.rt.journal.flatMap(line => /\bdocument: an early (\S+) was dropped\b/.exec(line)?.slice(1) ?? []);
        if (deliver ? heard.length !== 1 || dropped.length !== 0
          : heard.length !== 0 || dropped.length !== 1 || dropped[0] !== kind) {
          return { ok: false, invariant: 'O5', check: 'delivery',
            message: `early ${kind} on ${instKey}: expected ${deliver ? 'one delivery' : `one ${kind} drop`}, heard ${heard.length}, dropped ${JSON.stringify(dropped)}` };
        }
        if (deliver && !adoptRoot.contains(target)) {
          return { ok: false, invariant: 'O5', check: 'wrong target', message: `early ${kind} on ${instKey} reached a disconnected control` };
        }
        if (deliver && edit) {
          if (heard[0].value !== edit.value) {
            return { ok: false, invariant: 'O5', message: `early input on ${instKey} delivered ${JSON.stringify(heard[0].value)} instead of ${JSON.stringify(edit.value)}` };
          }
          if (adopt.doc.activeElement !== target || !matchesEdit(target, edit)) {
            return { ok: false, invariant: 'O5', check: 'retained edit', message: `early input on ${instKey} lost its live value, selection or focus` };
          }
          draftEls.add(target);
        }
      }

      if (options.className === 'markdown-children' && scenario.nodes[0]?.markdown != null) {
        const holder = adoptRec.elements.get('n' + scenario.nodes[0].id);
        const authored = scenario.nodes[0].children.map(child => adoptRec.elements.get('n' + child.id));
        if (!holder || holder.childNodes.length !== authored.length || authored.some((el, i) => holder.childNodes[i] !== el)) {
          return { ok: false, invariant: 'O1', check: 'markdown children', message: 'Markdown pieces displaced or accompanied authored children',
            detail: holder?.innerHTML };
        }
      }

      // O1: adopted equals fresh node for node (ignoring comment data and D6 served attributes).
      const o1Err = diff(fresh, freshRoot);
      if (o1Err) return { ok: false, invariant: 'O1', message: `after mount: ${o1Err}`, detail: `adopted=${adoptRoot.innerHTML} | fresh=${freshRoot.innerHTML}` };

      // A visually identical old arm is still the wrong arm. Check its former
      // descendants even when page fallback is expected to remove them all.
      for (const [node, { key }] of replaced) {
        if (node.isConnected) return { ok: false, invariant: 'O4', check: 'rebuilt contents',
          message: `rebuilt region ${key} kept served ${describeNode(node)}` };
      }
      if (keepsPage && draftInfo && !replaced.has(draftInfo.el)) {
        if (!draftInfo.el.isConnected || !matchesEdit(draftInfo.el, draftInfo.edit)) {
          return { ok: false, invariant: 'O4', check: 'retained draft', message: 'preserved sibling input lost its draft or selection' };
        }
        if (adopt.doc.activeElement !== draftInfo.el) {
          return { ok: false, invariant: 'O4', check: 'retained draft', message: 'preserved sibling input lost focus' };
        }
      }
      for (const [parent, children] of retained) {
        const known = new Set(children), live = [...parent.childNodes].filter(node => known.has(node));
        if (!parent.isConnected || live.length !== children.length || live.some((node, i) => node !== children[i])) {
          const changed = children.find((node, i) => node !== live[i]) ?? parent;
          return { ok: false, invariant: 'O4', check: 'retained contents',
            message: `served ${describeNode(changed)} under ${describeNode(parent)} lost its identity or order`, detail: `journal=${JSON.stringify(adopt.rt.journal)}` };
        }
      }

      // O2: the generator writes only valid values to declared slots. Each
      // commit must stand, even if its writes do not reach the active view.
      const expected = structuredClone(scenario.client);
      let baseline = fresh;
      for (const [step, ops] of scenario.commits.entries()) {
        for (const { kind, slot, value } of ops) expected[stateField[kind]][slot] = value;
        const result = applyCommit(adopt.rt, adoptSignals, ops);
        if (result !== true) return { ok: false, invariant: 'O2', check: `commit ${step + 1} outcome`,
          message: `commit ${step + 1} (${JSON.stringify(ops)}) did not stand (returned ${String(result)})`, detail: `journal=${JSON.stringify(adopt.rt.journal)}` };
        baseline.iframe.remove();
        baseline = await realm('fresh');
        const root = build(baseline, expected), o2Err = diff(baseline, root);
        if (o2Err) {
          return { ok: false, invariant: 'O2', check: step, message: `after commit ${step + 1} (${JSON.stringify(ops)}): ${o2Err}`,
            detail: `adopted=${adoptRoot.innerHTML} | fresh=${root.innerHTML}` };
        }
      }

      return { ok: true };
    } finally {
      for (const r of realms) r.iframe.remove();
    }
  };
}
