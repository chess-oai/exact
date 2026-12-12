// Visible row range (`visiblerangechange`) for virtualized lists on the JS
// target, matching `runner/src/instance/collection/{index/visible.rs,reach.rs}`
// and `runner/src/runner/collection.rs`.
const sameRange = (a, b) => a != null && b != null && a[0] === b[0] && a[1] === b[1];

export function visibleRange(index, offset, port, find, prefixT) {
  if (!index.len || port <= 0) return [0, 0];
  const top = Math.max(-index.leading, Math.min(offset, index.maxOffset(port)));
  const bottom = top + port;
  const visStart = Math.max(0, top - index.fixed[0]);
  const visEnd = Math.min(index.dataExtent, Math.max(0, bottom - index.fixed[0]));
  if (visStart >= visEnd) return [0, 0];
  let first = find(index.t, visStart, false);
  if (first === null) return [0, 0];
  const lastIdx = find(index.t, visEnd, true);
  let last = lastIdx === null ? index.len : lastIdx + 1;
  if (index.gap > 0) {
    while (first < last) {
      const body = Math.max(0, index.h[first] - index.gap);
      if (body > 0 && prefixT(index.t, first) + body > visStart) break;
      first++;
    }
    while (last > first && Math.max(0, index.h[last - 1] - index.gap) === 0) last--;
  }
  return first >= last ? [0, 0] : [first, last];
}

export function visibleRangeNow(c, find, prefixT) {
  const g = c.geometry;
  if (!g) return null;
  if (g.port_main <= 0) return c.lastVisibleRange ? [0, 0] : null;
  const offset = c.animating ? (c.viewOffset ?? g.offset) : g.offset;
  return visibleRange(c.index, offset, g.port_main, find, prefixT);
}

export function owesVisibleRange(c, find, prefixT) {
  if (!c.onVisibleRange) return false;
  const next = visibleRangeNow(c, find, prefixT);
  return next != null && !sameRange(c.lastVisibleRange, next);
}

export function collectEvents(c, edge, find, prefixT) {
  let range = null;
  if (c.onVisibleRange) {
    const next = visibleRangeNow(c, find, prefixT);
    if (next != null && !sameRange(c.lastVisibleRange, next)) {
      range = [c.lastVisibleRange, next];
      c.lastVisibleRange = next;
    }
  }
  if (!edge && !range) return null;
  return { first: edge ? edge.first : null, endAfterNoop: edge ? edge.endAfterNoop : false, visibleRange: range };
}

export function deliverEvents(c, ev, d) {
  // @ref LLP 1010 — a list on a route its stack keeps covered is hidden and
  // inert: its events wait, armed, for the route to show (runner/collection.rs).
  // They wait too while a `change()` is due, and are taken again from where it
  // leaves the list, since it may move it (LLP 1092 D14).
  const covered = d.inactive(c.el);
  if (covered || d.changeDue()) {
    if (ev.visibleRange) c.lastVisibleRange = ev.visibleRange[0];
    if (ev.first != null) c.rearm(ev.first);
    if (!d.Held.has(c)) {
      d.Held.add(c);
      const name = ev.first != null ? (ev.first ? "reachend" : "reachstart") : "visiblerangechange";
      if (covered) d.journal.push(`t=${d.clock.now} ${name} view ${c.view} waits: its list is on a covered route; it is offered when the route shows`);
    }
    return;
  }
  let pendingEdge = ev.first;
  if (ev.visibleRange) {
    const [prev, [start, end]] = ev.visibleRange, genBefore = c.dataGen;
    const ok = c.onVisibleRange(start, end);
    if (ok === false) {
      c.lastVisibleRange = prev;
      if (pendingEdge != null) c.rearm(pendingEdge);
      return;
    }
    if (pendingEdge != null) {
      if (!d.Lists.has(c.view)) pendingEdge = null;
      else if (d.inactive(c.el) || d.changeDue()) {
        c.rearm(pendingEdge);
        if (!d.Held.has(c)) d.Held.add(c);
        pendingEdge = null;
      } else if (c.dataGen !== genBefore) {
        c.rearm(pendingEdge);
        pendingEdge = null;
      }
    }
  }
  if (pendingEdge == null) return;
  let endAfterNoop = ev.endAfterNoop;
  for (const [position, i] of [[0, pendingEdge], [1, 1]]) {
    if (position === 1 && (!endAfterNoop || !c.edgeArmed[1])) break;
    if (position === 1) c.disarm(1);
    if (i === 1 && d.Deferred.some(x => x[0] === c)) { c.edgeArmed[1] = true; break; }
    const before = d.rev(), since = d.ticket();
    const ok = c.edges[i]();
    if (ok === false) { c.rearm(i); break; }
    if (position === 0 && ev.endAfterNoop && d.rev() !== before) {
      endAfterNoop = false;
      const targets = [...d.Resources, ...d.Mutations].filter(t => (t.ticket ? [t.ticket] : t.tickets ?? []).some(k => k.id > since));
      for (let k = d.Deferred.length - 1; k >= 0; k--) if (d.Deferred[k][0] === c) d.Deferred.splice(k, 1);
      d.Deferred.push([c, targets]);
      d.wake();
    }
  }
}
