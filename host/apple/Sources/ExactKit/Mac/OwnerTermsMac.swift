// Under the owner layout, the kernel's reach and scroll terms on AppKit (LLP 1123 D13, D14): a box's reach as the batch
// gives it, and each scroller's terms, written through D14's writer (`ScrollInsetsMac`) once the batch's frames stand.
#if os(macOS)
import AppKit

package final class OwnerTermsMac {
    private unowned let presenter: Presenter
    /// Each scroller's terms as the kernel last gave them, by node.
    package private(set) var terms: [UInt32: ScrollTerms] = [:]
    /// The scrollers whose terms the batch brought or withdrew, to write once its frames stand (`writeScrollers`).
    private var queued: [UInt32] = [], queuedSet: Set<UInt32> = []
    /// Each claimed scroller's last written band, paired with `ScrollInsetsMac.Claim.owner` so geometry and chrome
    /// changes rewrite only scrollers whose owner or band moved.
    private var lastBand: [UInt32: [CGFloat]] = [:]

    init(_ presenter: Presenter) { self.presenter = presenter }

    /// A batch's `reach` op, a box's reach, which it takes at once (`NodeView.setReach`), or its `scrollTerms` op, a
    /// scroller's terms or their withdrawal, which wait for the batch's frames.
    func applied(_ op: BatchOp) {
        switch op.payload["op"] as? String {
        case "reach":
            let r = (op.payload["reach"] as? [Any])?.compactMap { ($0 as? NSNumber).map { CGFloat($0.doubleValue) } }
            presenter.setReach(op.id, r?.count == 4 ? Self.edgeInsets(r ?? []) : NSEdgeInsetsZero)
        case "scrollTerms":
            terms[op.id] = ScrollTerms(reply: op.payload)
            if queuedSet.insert(op.id).inserted { queued.append(op.id) }
        default:
            return
        }
    }

    /// A scroller whose authored inset rows changed without new kernel terms is queued to write again at batch end.
    func styleChanged(_ id: UInt32, from old: NodeStyle, to next: NodeStyle) {
        guard terms[id] != nil, ScrollInsetsMac.Rows(style: old) != ScrollInsetsMac.Rows(style: next) else { return }
        if queuedSet.insert(id).inserted { queued.append(id) }
    }

    /// Writes `id` immediately if the kernel has already given it terms (e.g. when it first enters a window),
    /// or queues it for batch end if `Presenter.apply` is mid-batch.
    func writeIfHeld(_ id: UInt32) {
        guard terms[id] != nil else { return }
        if presenter.applying {
            if queuedSet.insert(id).inserted { queued.append(id) }
        } else {
            write(id)
        }
    }

    /// Writes the scrollers whose terms or authored rows the batch changed, and when `geometryChanged` or any scroller
    /// was queued checks every other held scroller shallowest-first (after shallower scrollers have updated their
    /// reach/insets) and rewrites those whose owner or band moved.
    func writeScrollers(geometryChanged: @autoclosure () -> Bool = false) {
        let forced = queuedSet
        let hasQueued = !queued.isEmpty
        (queued, queuedSet) = ([], [])
        let checkAll = !terms.isEmpty && (hasQueued || geometryChanged())
        let candidates: Set<UInt32> = checkAll ? forced.union(terms.keys) : forced
        guard !candidates.isEmpty else { return }
        for id in depthOrdered(candidates) {
            if forced.contains(id) || needsRewrite(id) { write(id) }
        }
    }

    /// Rewrites every claimed scroller inside `owner` whose owner or band moved, ancestors first.
    func rewrite(in owner: NSView) {
        guard !terms.isEmpty else { return }
        let ids = terms.keys.filter { presenter.views[$0]?.isDescendant(of: owner) == true }
        guard !ids.isEmpty else { return }
        for id in depthOrdered(ids) where needsRewrite(id) { write(id) }
    }

    /// Rewrites every claimed scroller whose owner or band moved, ancestors first.
    func rewriteAll() {
        guard !terms.isEmpty else { return }
        for id in depthOrdered(terms.keys) where needsRewrite(id) { write(id) }
    }

    /// A released or exiting node drops its stored terms immediately so exits do not leak and a reused id starts clean.
    func forget(_ id: UInt32) {
        terms.removeValue(forKey: id)
        lastBand.removeValue(forKey: id)
        if queuedSet.remove(id) != nil { queued.removeAll { $0 == id } }
    }

    /// Bulk-retired nodes drop any stored terms so reused ids start clean.
    func forget(all ids: Set<UInt32>) {
        guard !ids.isEmpty else { return }
        for id in ids {
            terms.removeValue(forKey: id)
            lastBand.removeValue(forKey: id)
            queuedSet.remove(id)
        }
        queued.removeAll { ids.contains($0) }
    }

    private func depthOrdered<C: Collection>(_ ids: C) -> [UInt32] where C.Element == UInt32 {
        var depths: [UInt32: Int] = [:]
        depths.reserveCapacity(ids.count)
        for id in ids {
            if let view = presenter.views[id] {
                depths[id] = sequence(first: view as NSView, next: { $0.superview }).reduce(0) { n, _ in n + 1 }
            } else {
                depths[id] = 0
            }
        }
        return ids.sorted { (depths[$0] ?? 0) < (depths[$1] ?? 0) }
    }

    private func needsRewrite(_ id: UInt32) -> Bool {
        guard let node = presenter.views[id], let sv = node.scroll, sv.window != nil,
              let owner = ownerView(of: node), sv.isDescendant(of: owner) else { return false }
        let band = ScrollInsetsMac.band(of: sv, in: owner)
        let claim = ScrollInsetsMac.claim(of: sv)
        return claim == nil || claim?.owner !== owner || lastBand[id] != band
    }

    /// Scroller `id`'s scroll view reaches as its terms say and the writer writes its insets in its owner's view; with
    /// its terms withdrawn it reaches nothing and the writer gives it back as it found it.
    private func write(_ id: UInt32) {
        guard let node = presenter.views[id] else {
            lastBand.removeValue(forKey: id)
            return
        }
        guard let t = terms[id] else {
            lastBand.removeValue(forKey: id)
            node.setReach(NSEdgeInsetsZero)
            if let sv = node.scroll { ScrollInsetsMac.release(sv) }
            return
        }
        guard let sv = node.scroll else { return }
        node.setReach(Self.edgeInsets(t.reach))
        guard let owner = ownerView(of: node) else { return }
        if sv.window != nil, sv.isDescendant(of: owner) {
            lastBand[id] = ScrollInsetsMac.band(of: sv, in: owner)
        }
        ScrollInsetsMac.write(sv, in: owner, terms: t, rows: .init(style: node.style))
    }

    /// The view of the owner `node` lies in: the container its block shows in, else the session view.
    private func ownerView(of node: NodeView) -> NSView? {
        sequence(first: node as NSView, next: { $0.superview }).first { $0 is BlockView } ?? presenter.session?.view
    }

    /// The runtime is replaced: no terms carry over.
    func reset() { (terms, queued, queuedSet, lastBand) = ([:], [], [], [:]) }

    static func edgeInsets(_ e: [CGFloat]) -> NSEdgeInsets { NSEdgeInsets(top: e[0], left: e[3], bottom: e[2], right: e[1]) }
}
#endif
