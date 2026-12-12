// AppKit collection observations are independent of authored event handlers.
#if os(macOS)
import AppKit
import ExactKit
import ExactCore

/// A knob drag on a collection's scroller. AppKit derives a knob drag's
/// offsets from the pointer, and derives one more at the mouse-up. Rows
/// measured during the drag change the document's height, so that last
/// offset lands elsewhere and the text jumps after the release, which a
/// browser's scrollbar never does. This keeps the offset the reader saw.
/// AppKit's own scroller stays: one set later loses its overlay behavior.
final class KnobDrag {
    private static var key = 0
    static func of(_ scroll: NSScrollView) -> KnobDrag? { objc_getAssociatedObject(scroll, &key) as? KnobDrag }

    private(set) var tracking = false
    private var shown: NSPoint?
    /// The reader saw the document's end: rows measured since can lengthen
    /// the document, and the end is still what they were reading.
    private var shownAtEnd = false
    private weak var scroll: NSScrollView?
    /// A row list's knob is the horizontal scroller's (LLP 1070 §3.3).
    var horizontal = false
    private var observers: [NSObjectProtocol] = []
    var currentEventType: () -> NSEvent.EventType? = { NSApp.currentEvent?.type }

    init(_ scroll: NSScrollView) {
        self.scroll = scroll
        let center = NotificationCenter.default
        // Delivered synchronously: the mouse-up's offset is replaced in the
        // same event, before a frame shows it.
        observers = [
            center.addObserver(forName: NSScrollView.willStartLiveScrollNotification, object: scroll, queue: nil) { [weak self] _ in self?.began() },
            center.addObserver(forName: NSScrollView.didEndLiveScrollNotification, object: scroll, queue: nil) { [weak self] _ in self?.ended() }
        ]
        if let document = scroll.documentView {
            document.postsFrameChangedNotifications = true
            observers.append(center.addObserver(forName: NSView.frameDidChangeNotification, object: document, queue: nil) { [weak self] _ in self?.followEnd() })
        }
        objc_setAssociatedObject(scroll, &Self.key, self, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    }
    deinit { observers.forEach { NotificationCenter.default.removeObserver($0) } }

    /// The knob is held where the reader sees the document's end.
    var holdsEnd: Bool { tracking && shownAtEnd }
    /// AppKit is scrolling the list for the reader, from its live scroll's
    /// start to its end: a gesture with its momentum, or a knob's tracking
    /// (`CollectionHost.readerScrolling`). `liveChanged` is told of a change.
    private(set) var live = false
    var liveChanged: ((Bool) -> Void)?

    /// A live scroll that starts with a press is the knob's; a gesture's
    /// starts with a wheel event and keeps every offset. A press where the
    /// document ends already shows the end.
    func began() {
        live = true; liveChanged?(true)
        tracking = currentEventType() == .leftMouseDown
        shown = nil
        shownAtEnd = tracking && (scroll.map { atEnd($0.contentView) } ?? false)
    }
    /// The clip's offset, minimum, and maximum along the list's axis.
    private func travel(_ clip: NSClipView) -> (at: CGFloat, minimum: CGFloat, maximum: CGFloat) {
        guard let r = scroll?.scrollRange else {
            let document = clip.documentView?.frame.size ?? .zero
            return horizontal
                ? (clip.bounds.minX, 0, max(0, document.width - clip.bounds.width))
                : (clip.bounds.minY, 0, max(0, document.height - clip.bounds.height))
        }
        return horizontal ? (clip.bounds.minX, r.minX, r.maxX) : (clip.bounds.minY, r.minY, r.maxY)
    }
    private func atEnd(_ clip: NSClipView) -> Bool {
        let (at, minimum, maximum) = travel(clip)
        return maximum > minimum && at >= maximum - 0.5
    }
    private func point(_ clip: NSClipView, _ along: CGFloat) -> NSPoint {
        horizontal ? NSPoint(x: along, y: clip.bounds.minY) : NSPoint(x: clip.bounds.minX, y: along)
    }
    /// Whether the clip view's new offset is one the reader sees. During a
    /// knob drag, the mouse-up's own derivation is not, unless it reaches an
    /// end of the document: a knob held at the end of its track means the end.
    /// A collection's anchor correction moves what is shown but not where the
    /// reader is: after one, a reader at the end is still at the end.
    func admits(_ clip: NSClipView, correcting: Bool = false) -> Bool {
        guard tracking else { return true }
        let (at, minimum, maximum) = travel(clip)
        let edge = at <= minimum + 0.5 || at >= maximum - 0.5
        if currentEventType() == .leftMouseUp, !edge { return false }
        shown = clip.bounds.origin
        if !correcting { shownAtEnd = atEnd(clip) }
        return true
    }
    func ended() {
        if tracking {
            tracking = false
            if let seen = shown, let scroll {
                shown = nil
                let clip = scroll.contentView
                let (_, minimum, maximum) = travel(clip)
                let target = point(clip, shownAtEnd ? maximum : min(maximum, max(minimum, horizontal ? seen.x : seen.y)))
                if clip.bounds.origin != target {
                    clip.scroll(to: target)
                    scroll.reflectScrolledClipView(clip)
                }
            }
        }
        live = false; liveChanged?(false)
    }
    /// Rows measured while the knob is held at the end lengthen the document.
    /// The knob under the pointer still means the end, so the reader sees the
    /// new end while holding it, and the release has nothing left to move.
    func followEnd() {
        guard holdsEnd, let scroll else { return }
        let clip = scroll.contentView
        let (at, _, maximum) = travel(clip)
        guard at != maximum else { return }
        clip.scroll(to: point(clip, maximum))
        scroll.reflectScrolledClipView(clip)
    }
}

extension CollectionHost {
    func admitsScroll(_ scroll: NSScrollView) -> Bool {
        guard let drag = KnobDrag.of(scroll) else { return true }
        return drag.admits(scroll.contentView, correcting: correcting)
    }

    /// What a list draws through of its content insets on its main axis (LLP 1123 D13/D14).
    private func drawnThrough(_ id: UInt32, _ node: NodeView, _ scroll: NSScrollView) -> NSEdgeInsets {
        let r = node.reach
        guard !NSEdgeInsetsEqual(r, NSEdgeInsetsZero) else { return NSEdgeInsetsZero }
        let z = max(scroll.magnification, 0.01), i = scroll.contentInsets
        let t = { (reach: CGFloat, inset: CGFloat) in max(0, min(reach / z, inset / z)) }
        return entries[id]?.snapshot.horizontal == true
            ? NSEdgeInsets(top: 0, left: t(r.left, i.left), bottom: 0, right: t(r.right, i.right))
            : NSEdgeInsets(top: t(r.top, i.top), left: 0, bottom: t(r.bottom, i.bottom), right: 0)
    }
    /// A list's offset along its axis from its first item, negative in the start padding (LLP 1010 §6.9).
    private func listOffset(_ node: NodeView, at: NSPoint, scroll: NSScrollView, through: NSEdgeInsets, horizontal: Bool,
                            content: CGRect, clamped: Bool = true) -> CGFloat {
        let z = max(scroll.magnification, 0.01), i = scroll.contentInsets
        let offset = horizontal ? at.x + i.left / z - through.left - content.minX : at.y + i.top / z - through.top - content.minY
        let start = horizontal ? max(0, node.padding("left")) + through.left : max(0, node.padding("top")) + through.top
        return clamped ? max(-start, offset) : offset
    }
    /// What chrome covers of the list's port at its start and end (`drawnThrough`).
    func covered(_ id: UInt32) -> [Double] {
        guard let node = presenter?.views[id], let scroll = node.scroll else { return [0, 0] }
        let band = drawnThrough(id, node, scroll)
        return entries[id]?.snapshot.horizontal == true ? [Double(band.left), Double(band.right)] : [Double(band.top), Double(band.bottom)]
    }
    func reportCovered(_ id: UInt32, _ entry: Entry) {
        let covered = covered(id)
        guard covered != entry.covered, let runtime = presenter?.session?.runtime else { return }
        entry.covered = covered
        runtime.listCovered(id, start: covered[0], end: covered[1])
    }
    func portInsets(_ id: UInt32) -> [Double]? {
        guard let node = presenter?.views[id], let scroll = node.scroll else { return nil }
        let z = max(scroll.magnification, 0.01), i = scroll.contentInsets, through = drawnThrough(id, node, scroll)
        return [Double(i.top / z - through.top), Double(i.left / z - through.left)]
    }
    func batchPortInsets(_ id: UInt32) -> [Double]? {
        guard let node = presenter?.views[id], let scroll = node.scroll,
              !animating.contains(id), !scroll.scrollsItself else { return nil }
        let z = max(scroll.magnification, 0.01), i = scroll.contentInsets, through = drawnThrough(id, node, scroll)
        return [Double(i.top / z - through.top), Double(i.left / z - through.left)]
    }
    /// Where a batch finds the port (`batchStart`): unclamped so top overscroll survives a batch.
    func batchOffset(_ id: UInt32) -> Double? {
        guard let node = presenter?.views[id], let scroll = node.scroll else { return nil }
        let horizontal = entries[id]?.snapshot.horizontal == true
        return Double(listOffset(node, at: scroll.contentView.bounds.origin, scroll: scroll,
                                 through: drawnThrough(id, node, scroll), horizontal: horizontal,
                                 content: node.laidOutContentBox(), clamped: false))
    }
    func keepStart(_ id: UInt32, at top: Double) {
        guard let node = presenter?.views[id], let scroll = node.scroll, !animating.contains(id),
              !scroll.scrollsItself else { return }
        let clip = scroll.contentView, content = node.laidOutContentBox(), r = scroll.scrollRange
        let z = max(scroll.magnification, 0.01), i = scroll.contentInsets, through = drawnThrough(id, node, scroll)
        var target = clip.bounds.origin
        if entries[id]?.snapshot.horizontal ?? false {
            target.x = min(r.maxX, max(r.minX, CGFloat(top) + content.minX - i.left / z + through.left))
        } else {
            target.y = min(r.maxY, max(r.minY, CGFloat(top) + content.minY - i.top / z + through.top))
        }
        let at = clip.bounds.origin, half = scroll.scrollReadBackHalfPixel
        if abs(at.x - target.x) > half || abs(at.y - target.y) > half {
            clip.scroll(to: target)
            scroll.reflectScrolledClipView(clip)
        }
    }
    /// The contiguous run of mounted rows that reaches into the port, in the
    /// document's coordinates and across its full cross size. Padding
    /// before the first item or after the last counts as covered. Nil when
    /// no run reaches the port's start: a gap shows there. A row list's run
    /// is along x (LLP 1070 §5.5).
    func preparedCover(_ id: UInt32) -> NSRect? {
        guard let entry = entries[id], let node = presenter?.views[id], let scroll = node.scroll,
              let document = scroll.documentView else { return nil }
        let horizontal = entry.snapshot.horizontal
        let lo = { (r: NSRect) in horizontal ? r.minX : r.minY }, hi = { (r: NSRect) in horizontal ? r.maxX : r.maxY }
        let port = scroll.contentView.bounds, whole = document.bounds
        let portLo = max(lo(whole), lo(port))
        var frames = entry.snapshot.rows.compactMap { row -> (first: Bool, last: Bool, frame: NSRect)? in
            guard let view = presenter?.views[row.view], view.isDescendant(of: document) else { return nil }
            return (row.index == 0, row.index == entry.snapshot.count - 1, view.superview === document ? view.frame : view.convert(view.bounds, to: document))
        }
        let origin = node.laidOutContentBox().minY
        frames += fixedSpans(id).map { (first: $0.first, last: $0.last, frame: NSRect(x: whole.minX, y: origin + CGFloat($0.start),
            width: whole.width, height: CGFloat($0.end - $0.start))) }
        frames.sort { lo($0.frame) < lo($1.frame) }
        var start = 0
        while start < frames.count {
            var end = start
            var reached = hi(frames[start].frame)
            while end + 1 < frames.count, lo(frames[end + 1].frame) <= reached + 0.5 {
                end += 1
                reached = max(reached, hi(frames[end].frame))
            }
            let first = frames[start].first ? lo(whole) : lo(frames[start].frame)
            let last = frames[end].last ? hi(whole) : reached
            if first <= portLo + 0.5 && last > portLo {
                return horizontal
                    ? NSRect(x: first, y: whole.minY, width: last - first, height: whole.height)
                    : NSRect(x: whole.minX, y: first, width: whole.width, height: last - first)
            }
            start = end + 1
        }
        return nil
    }
    /// Whether the mounted rows cover the scrollport: no spacer shows.
    func covers(_ id: UInt32) -> Bool { covers(id, ahead: 0) }
    /// Whether mounted rows cover the scrollport plus `ahead` points along travel.
    func covers(_ id: UInt32, ahead: CGFloat) -> Bool {
        guard let cover = preparedCover(id), let scroll = presenter?.views[id]?.scroll else { return false }
        let port = scroll.contentView.bounds, whole = scroll.documentView?.bounds ?? port
        if entries[id]?.snapshot.horizontal == true {
            let lo = max(whole.minX, port.minX + min(0, ahead))
            let hi = min(whole.maxX, port.maxX + max(0, ahead))
            return cover.minX <= lo + 0.5 && cover.maxX >= hi - 0.5
        }
        let lo = max(whole.minY, port.minY + min(0, ahead))
        let hi = min(whole.maxY, port.maxY + max(0, ahead))
        return cover.minY <= lo + 0.5 && cover.maxY >= hi - 0.5
    }
    /// Mark macOS collections whose rows or port a batch touched so quiet travel
    /// does not skip reporting updated row measurements.
    func invalidateMacRows(_ batch: Batch) {
        guard !entries.isEmpty else { return }
        for op in batch.ops {
            switch op.op {
            case .roots:
                for entry in entries.values { entry.rowsChanged = true }
            case .frame, .create, .style, .props, .present, .renew, .destroy, .children:
                if let entry = entries[op.id] { entry.rowsChanged = true }
                if let owner = rowOwner[op.id] { entries[owner]?.rowsChanged = true }
            case .content, .fieldContent:
                entries[op.id]?.rowsChanged = true
            default: break
            }
        }
    }
    /// Whether list `id` is mounted in a live window, or in a headless test
    /// presenter whose viewport has never been attached to a window.
    func isAttached(_ id: UInt32) -> Bool {
        guard let presenter, let node = presenter.views[id] else { return false }
        if presenter.viewport.window != nil { hadWindow = true }
        return node.window != nil || (!hadWindow && node.isDescendant(of: presenter.viewport))
    }
    /// Check whether every mounted row's layout size matches what the runner's
    /// snapshot acknowledges, caching the result until a batch touches this list.
    func refreshMacRows(_ id: UInt32) {
        guard let entry = entries[id], entry.rowsChanged else { return }
        guard isAttached(id) else {
            entry.rowsUnacknowledged = true
            entry.rowsSizeMismatch = true
            return
        }
        let horizontal = entry.snapshot.horizontal
        var unacked = false, mismatch = false, incomplete = false
        for row in entry.snapshot.rows {
            guard presenter?.views[row.view] != nil else { incomplete = true; continue }
            guard let s = size(row.view, horizontal: horizontal), s.isFinite, s >= 0 else { continue }
            let m = CollectionMeasurement(view: row.view, epoch: row.epoch, size: s)
            if !Self.acknowledges(row, m) {
                unacked = true
                if let height = row.size {
                    if (height == 0) != (s == 0) || abs(height - s) > 0.01 { mismatch = true; break }
                } else {
                    mismatch = true; break
                }
            }
        }
        entry.rowsUnacknowledged = unacked
        entry.rowsSizeMismatch = mismatch
        entry.rowsChanged = incomplete
    }

    func updateMacWindow(_ entry: Entry, _ snapshot: CollectionSnapshot) {
        if let w = snapshot.window {
            entry.lastWindow = (w, snapshot.count, snapshot.extent)
        } else if !snapshot.fixed.isEmpty || snapshot.correction != nil || snapshot.underWay
                    || entry.lastWindow.map({ $0.count != snapshot.count || $0.extent != snapshot.extent }) == true {
            entry.lastWindow = nil
        }
    }

    /// During active macOS travel, the runner clears `snapshot.window` until
    /// newly built or rebound rows have their heights acknowledged. When every
    /// unmeasured row already matches the size the runner holds and mounted
    /// rows cover the port plus lead within the retirement horizon, stay quiet
    /// until more rows are actually needed instead of round-tripping every step.
    func quietMacUnmeasured(_ id: UInt32, entry: Entry, facts: CollectionFacts, requiringLead: Bool) -> Bool {
        let top = max(0, facts.offset)
        guard entry.travelled,
              entry.rowsUnacknowledged, !entry.rowsSizeMismatch, !entry.rowsChanged,
              let saved = entry.lastWindow,
              saved.count == entry.snapshot.count, saved.extent == entry.snapshot.extent,
              entry.snapshot.fixed.isEmpty, entry.snapshot.correction == nil, !entry.snapshot.underWay,
              saved.window.mask == 0,
              !saved.window.owesReveal(offset: top, port: facts.portMain, extent: entry.snapshot.extent),
              let firstIdx = entry.snapshot.rows.first?.index, let lastIdx = entry.snapshot.rows.last?.index,
              firstIdx >= 0, lastIdx - firstIdx + 1 == entry.snapshot.rows.count,
              entry.snapshot.rows.allSatisfy({ ($0.size ?? 0) > 0 }),
              let cover = preparedCover(id),
              let scroll = presenter?.views[id]?.scroll else { return false }
        let horizontal = entry.snapshot.horizontal
        let speed = motion?(id) ?? 0
        let ahead = CGFloat(speed * (presenter?.leadTime(id) ?? 0))
        let port = scroll.contentView.bounds, whole = scroll.documentView?.bounds ?? port
        if requiringLead {
            if horizontal {
                let lo = max(whole.minX, port.minX + min(0, ahead))
                let hi = min(whole.maxX, port.maxX + max(0, ahead))
                guard cover.minX <= lo + 0.5 && cover.maxX >= hi - 0.5 else { return false }
            } else {
                let lo = max(whole.minY, port.minY + min(0, ahead))
                let hi = min(whole.maxY, port.maxY + max(0, ahead))
                guard cover.minY <= lo + 0.5 && cover.maxY >= hi - 0.5 else { return false }
            }
        }
        let far = CGFloat(max(facts.portMain * (CollectionFacts.retirementReach(moving: true) ?? 1), facts.portMain + saved.window.maxLead))
        if horizontal {
            if cover.minX < port.minX - far || cover.maxX > port.maxX + far { return false }
        } else {
            if cover.minY < port.minY - far || cover.maxY > port.maxY + far { return false }
        }
        return true
    }

    func settleMacQuietIfCovered(_ id: UInt32, entry: Entry) -> Bool {
        guard let facts = geometry(id), quiet(id, facts: facts, ignoringDirty: true) else { return false }
        if facts.offset != entry.lastFacts?.offset || entry.cursor.sequence != entry.lastSequence {
            presenter?.session?.runtime.noteCollectionScroll(id, revision: entry.snapshot.revision,
                sequence: entry.cursor.sequence, offset: facts.offset)
        }
        dirty.remove(id)
        fillPending.remove(id)
        shiftedUncovered.remove(id)
        return true
    }
    /// Rows past the cover the port will need once it has travelled `ahead`
    /// points (negative: toward the start), at the mounted rows' mean size.
    func rowsToCover(_ id: UInt32, ahead: CGFloat) -> UInt32 {
        guard ahead != 0, let entry = entries[id], let scroll = presenter?.views[id]?.scroll,
              let document = scroll.documentView, let cover = preparedCover(id) else { return 0 }
        let horizontal = entry.snapshot.horizontal
        let sizes = entry.snapshot.rows.compactMap { presenter?.views[$0.view].map { horizontal ? $0.frame.width : $0.frame.height } }
        guard !sizes.isEmpty else { return 0 }
        let mean = sizes.reduce(0, +) / CGFloat(sizes.count)
        guard mean > 0 else { return 0 }
        // Travel ends at the document's edges; the cover reaches them at the ends.
        let port = scroll.contentView.bounds, extent = document.bounds
        let shortfall = horizontal
            ? (ahead > 0 ? min(extent.maxX, port.maxX + ahead) - cover.maxX : cover.minX - max(extent.minX, port.minX + ahead))
            : (ahead > 0 ? min(extent.maxY, port.maxY + ahead) - cover.maxY : cover.minY - max(extent.minY, port.minY + ahead))
        return shortfall > 0 ? UInt32(min(64, (shortfall / mean).rounded(.up))) : 0
    }
    /// After a batch: each collection's document offers responsive scrolling
    /// only what its rows cover (D5).
    func limitPrepared() {
        for id in entries.keys {
            guard let document = presenter?.views[id]?.scroll?.documentView as? FlippedView else { continue }
            if document.preparedLimit == nil {
                // No run reaching the port's top: nothing past what shows.
                document.preparedLimit = { [weak self] in
                    guard let self, entries[id] != nil else { return nil }
                    return preparedCover(id) ?? .zero
                }
            }
            document.refreshPrepared()
        }
    }
    /// A collection's list keeps the offset a knob drag showed (`KnobDrag`);
    /// other lists keep AppKit's.
    func observeKnobDrags() {
        for id in entries.keys {
            guard let scroll = presenter?.views[id]?.scroll else { continue }
            let drag = KnobDrag.of(scroll) ?? {
                let made = KnobDrag(scroll)
                made.liveChanged = { [weak self] live in
                    guard let self else { return }
                    if !live, self.entries[id]?.quietDue != true { self.rested(id) }
                    self.changed(id)
                }
                return made
            }()
            drag.horizontal = entries[id]?.snapshot.horizontal == true
        }
    }

    func pointerDown(_ view: UInt32?, event: NSEvent) {
        guard contactEvent !== event else { return }
        contactEvent = event
        pointer(view)
    }

    /// A list's facts on its own axes (LLP 1070 H1).
    package func geometry(_ id: UInt32) -> CollectionFacts? {
        guard let node = presenter?.views[id], let scroll = node.scroll,
              !node.isHiddenOrHasHiddenAncestor else { return nil }
        // Layout's port, not the one drawn on the pixel grid (`PixelGridMac.swift`): the runner lays rows to it.
        let clip = scroll.contentView.bounds, laid = node.layoutBounds.size
        let z = max(scroll.magnification, 0.01), i = scroll.contentInsets, reach = node.reach
        let through = drawnThrough(id, node, scroll)
        let gutterW = max(0, scroll.frame.width / z - clip.width)
        let gutterH = max(0, scroll.frame.height / z - clip.height)
        let portWidth = max(0, laid.width - gutterW + (reach.left + reach.right) / z - (i.left / z - through.left) - (i.right / z - through.right))
        let portHeight = max(0, laid.height - gutterH + (reach.top + reach.bottom) / z - (i.top / z - through.top) - (i.bottom / z - through.bottom))
        let content = node.laidOutContentBox()
        guard portWidth.isFinite, portHeight.isFinite else { return nil }
        let horizontal = entries[id]?.snapshot.horizontal ?? false
        // Animating to a smooth correction: where it is headed is the port
        // the runner plans from (`CollectionHost.animating`).
        let at = (animating.contains(id) ? owedTargets[id] ?? animationTargets[id] : nil) ?? clip.origin
        let measured = entries[id]?.snapshot.rows.first.flatMap { crossSize($0.view, horizontal: horizontal) }.map { CGFloat($0) }
        if horizontal {
            let available = max(0, portHeight - content.minY - (node.layoutBounds.height - content.maxY))
            let cross = measured ?? available
            guard cross.isFinite else { return nil }
            let start = max(0, node.padding("left")) + through.left, end = max(0, node.padding("right")) + through.right
            return CollectionFacts(offset: Double(listOffset(node, at: at, scroll: scroll, through: through, horizontal: true, content: content)),
                portMain: Double(portWidth), portCross: Double(portHeight),
                cross: Double(cross), measurements: [], focus: nil, interaction: nil,
                paddingStart: Double(start), paddingEnd: Double(end))
        }
        let available = max(0, portWidth - content.minX - (node.layoutBounds.width - content.maxX))
        let width = measured ?? available
        guard width.isFinite else { return nil }
        let start = max(0, node.padding("top")) + through.top, end = max(0, node.padding("bottom")) + through.bottom
        return CollectionFacts(offset: Double(listOffset(node, at: at, scroll: scroll, through: through, horizontal: false, content: content)),
            portMain: Double(portHeight), portCross: Double(portWidth),
            cross: Double(width), measurements: [], focus: nil, interaction: nil,
            paddingStart: Double(start), paddingEnd: Double(end))
    }
    /// A row wrapper's size across the list.
    func crossSize(_ id: UInt32, horizontal: Bool) -> Double? {
        presenter?.views[id].map { Double(horizontal ? $0.layoutBounds.height : $0.layoutBounds.width) }
    }
    /// A row wrapper's size along the list, what the index measures.
    func size(_ id: UInt32, horizontal: Bool) -> Double? {
        guard let node = presenter?.views[id], !node.isHiddenOrHasHiddenAncestor else { return nil }
        return Double(horizontal ? node.layoutBounds.width : node.layoutBounds.height)
    }
    /// After the reader's last move outside a live scroll, its scroll is
    /// taken to have ended, as the web glue's `QUIET` after its last `scroll`.
    static let quiet = 0.3
    /// The reader moved `id`'s port outside a live scroll (a wheel's notch, a
    /// key's step, momentum AppKit carries on past a live scroll's end: any
    /// move the host did not make): its scroll is under way until `quiet`
    /// after the last, and the report that follows says when it ended. A live
    /// scroll ends with its own notification.
    func readerMoved(_ id: UInt32) {
        guard let entry = entries[id], let scroll = presenter?.views[id]?.scroll, KnobDrag.of(scroll)?.live != true else { return }
        entry.movedAt = ProcessInfo.processInfo.systemUptime
        if !entry.quietDue { entry.quietDue = true; checkQuiet(id, after: Self.quiet) }
    }
    private func checkQuiet(_ id: UInt32, after delay: Double) {
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in
            guard let self, let entry = entries[id], entry.quietDue else { return }
            let left = entry.movedAt + Self.quiet - ProcessInfo.processInfo.systemUptime
            if left > 0 { checkQuiet(id, after: left) } else {
                entry.quietDue = false
                if let scroll = presenter?.views[id]?.scroll, KnobDrag.of(scroll)?.live != true { rested(id) }
                changed(id)
            }
        }
    }
    /// Whether `id` has an unconsumed relative anchor shift eligible to run
    /// ahead of `TableFeed.sync` for a uniform keyed index shift.
    func hasPendingShift(_ id: UInt32) -> Bool {
        guard batchDepth > 0, let entry = entries[id],
              let correction = entry.snapshot.correction, correction.from != nil,
              !(entry.snapshot.atEnd && !entry.snapshot.underWay && (entry.snapshot.count > 0 || !entry.snapshot.fixed.isEmpty)),
              let port = geometry(id) else { return false }
        if let insets = entry.batchInsets, let nowInsets = batchPortInsets(id), insets != nowInsets { return false }
        let dimensions = [port.portCross, port.portMain, port.cross]
        if let previous = entry.port, previous != dimensions { return false }
        return true
    }
    /// Apply a pending relative anchor shift before `TableFeed.sync` updates
    /// its `NSTableView`, so the table's visible rect already matches the shifted
    /// rows instead of tearing down and recreating cells at the pre-shift offset.
    @discardableResult
    func preShift(_ id: UInt32) -> Bool {
        guard hasPendingShift(id), let entry = entries[id],
              let correction = entry.snapshot.correction,
              let delta = entry.cursor.takeShift(revision: entry.snapshot.revision, correction, jumpedBefore: entry.cursor.jumpedAt) else { return false }
        correcting = true
        shift(id, by: delta, extent: entry.snapshot.extent, from: entry.batchStart)
        correcting = false
        if delta != 0 { batchShifted = true }
        return delta != 0
    }
    /// An anchor's correction (`CollectionCursor.takeShift`): the offset
    /// moves by `delta` with the rows that moved, from `start` (where the
    /// batch began, before the clip view clamped to a document that shrank
    /// under it); a momentum scroll's next delta goes on from there.
    func shift(_ id: UInt32, by delta: Double, extent: Double, from start: Double?) {
        guard let node = presenter?.views[id], let scroll = node.scroll else { return }
        let phase = HostPhases.shared.begin(.anchor)
        defer { HostPhases.shared.end(phase) }
        let clip = scroll.contentView, horizontal = entries[id]?.snapshot.horizontal ?? false
        let beforeFit = clip.bounds.origin
        if animating.contains(id), delta.isFinite, let headed = owedTargets[id] ?? animationTargets[id] {
            // The rows moved under a running animation: the document takes
            // the new extent, where it lands moves with them, and the
            // animation goes on.
            fit(node, scroll, extent: extent, horizontal: horizontal)
            guard delta != 0 else { return }
            owedTargets[id] = horizontal ? NSPoint(x: headed.x + CGFloat(delta), y: headed.y) : NSPoint(x: headed.x, y: headed.y + CGFloat(delta))
            return
        }
        let moving = scroll.scrollsItself
        if moving {
            fit(node, scroll, extent: extent, horizontal: horizontal)
            guard delta != 0, delta.isFinite else { return }
            let r = scroll.scrollRange
            let startEdge = horizontal ? r.minX : r.minY, endEdge = horizontal ? r.maxX : r.maxY
            var target = beforeFit
            if horizontal { target.x += CGFloat(delta) } else { target.y += CGFloat(delta) }
            let at = horizontal ? clip.bounds.minX : clip.bounds.minY
            let to = horizontal ? target.x : target.y
            if at > endEdge + 0.5, to < at, to >= endEdge - 0.5 { return }
            if at < startEdge - 0.5, to > at, to <= startEdge + 0.5 { return }
            let half = scroll.scrollReadBackHalfPixel
            guard abs(target.x - clip.bounds.minX) > half || abs(target.y - clip.bounds.minY) > half else { return }
            clip.scroll(to: target)
            scroll.reflectScrolledClipView(clip)
            return
        }
        let now = start ?? Double(listOffset(node, at: beforeFit, scroll: scroll, through: drawnThrough(id, node, scroll),
                                             horizontal: horizontal, content: node.laidOutContentBox(), clamped: false))
        correct(id, top: now + (delta.isFinite ? delta : 0), extent: extent)
    }
    /// A smooth correction's target that arrived while one was animating.
    func landAnimation(_ id: UInt32) {
        guard let raw = owedTargets.removeValue(forKey: id), let scroll = presenter?.views[id]?.scroll,
              !scroll.scrollsItself else { return }
        let clip = scroll.contentView, r = scroll.scrollRange
        let target = NSPoint(x: min(r.maxX, max(r.minX, raw.x)), y: min(r.maxY, max(r.minY, raw.y)))
        let gap = abs(target.y - clip.bounds.minY) + abs(target.x - clip.bounds.minX)
        guard gap > 0.5 else { return }
        if gap > 24 && !ExactEnv.agentFreezes {
            animate(id, scroll, to: target)
        } else {
            clip.scroll(to: target)
            scroll.reflectScrolledClipView(clip)
        }
    }
    /// AppKit's own scroll animation, the clip view's animator; its end is
    /// the animation's (`animationEnded`).
    private func animate(_ id: UInt32, _ scroll: NSScrollView, to target: NSPoint) {
        let serial = beginAnimation(id, to: target)
        let clip = scroll.contentView
        NSAnimationContext.runAnimationGroup({ _ in clip.animator().setBoundsOrigin(target) }, completionHandler: { [weak self, weak scroll] in
            if let scroll { scroll.reflectScrolledClipView(scroll.contentView) }
            // A later animation or an ordinary correction took over (AppKit
            // runs a stopped group's completion too).
            guard let self, self.animationSerial[id] == serial, self.animating.contains(id) else { return }
            self.animationEnded(id)
        })
    }
    /// The document the list's extent needs. Preserve the measured kernel
    /// extent when it already contains more than the provisional index (a
    /// newly measured row can be larger).
    private func fit(_ node: NodeView, _ scroll: NSScrollView, extent: Double, horizontal: Bool) {
        guard let document = scroll.documentView else { return }
        let content = node.laidOutContentBox(), clip = scroll.contentView
        let r = node.reach, z = max(scroll.magnification, 0.01)
        // Ending where its last edge is drawn on the pixel grid (`PixelGridMac.swift`).
        let origin = node.contentGridOrigin, scale = presenter?.gridScale ?? 1
        let size: NSSize
        if horizontal {
            let right = node.layoutBounds.width - content.maxX
            let width = PixelGrid.length(max(CGFloat(extent) + content.minX + right, node.content.width), from: origin, vertical: false, scale: scale)
            let visible = max(0, clip.bounds.width - (r.left + r.right) / z)
            size = NSSize(width: max(visible, width), height: document.frame.height)
        } else {
            let bottom = node.layoutBounds.height - content.maxY
            let height = PixelGrid.length(max(CGFloat(extent) + content.minY + bottom, node.content.height), from: origin, vertical: true, scale: scale)
            let visible = max(0, clip.bounds.height - (r.top + r.bottom) / z)
            size = NSSize(width: document.frame.width, height: max(visible, height))
        }
        if document.frame.size != size { document.setFrameSize(size) }
    }
    /// Whether a correction to `wanted` is left to AppKit: past an edge, the
    /// rubber band owns the offset until it settles at that edge, and a
    /// correction that asks for no more than the edge (the end a follower
    /// keeps, an anchor that did not move) would only clamp it. Clamping it
    /// snapped the bounce on every batch (a hover's, a poll's), which read as
    /// jitter at the end of a chat, as on iOS (`NodeView.followedTop`).
    static func leavesRubberBand(at: CGFloat, wanted: CGFloat, minimum: CGFloat = 0, maximum: CGFloat) -> Bool {
        (at > maximum + 0.5 && wanted >= maximum - 0.5) || (at < minimum - 0.5 && wanted <= minimum + 0.5)
    }
    /// While a `scrollIntoView` is under way on `id`, its document takes the
    /// trackpad's touches, and a finger coming down is the reader's gesture
    /// (LLP 1070.000 §2.5). AppKit carries a second gesture, a resting catch
    /// and a click on within the live scroll still running, with no scroll
    /// event or start notification of their own: a touch beginning is a
    /// sign the main thread gets. Off otherwise, so an ordinary scroll
    /// gets no touch events.
    func watchContact(_ id: UInt32, _ on: Bool) {
        guard let document = presenter?.views[id]?.scroll?.documentView as? FlippedView,
              (document.contactBegan != nil) != on else { return }
        if on { document.allowedTouchTypes.insert(.indirect) } else { document.allowedTouchTypes.remove(.indirect) }
        document.contactBegan = on ? { [weak self] time in self?.gestureBegan(id, at: time) } : nil
    }
    /// Stops AppKit's running scroll animation of list `id` where the port is
    /// (`stopAnimation`): a zero-length animator group replaces it.
    func haltClip(_ id: UInt32) {
        guard animating.contains(id), let clip = presenter?.views[id]?.scroll?.contentView else { return }
        NSAnimationContext.runAnimationGroup({ c in c.duration = 0; clip.animator().setBoundsOrigin(clip.bounds.origin) })
    }
    func correct(_ id: UInt32, top: Double, extent: Double, smooth: Bool = false, authored: Bool = false, toEnd: Bool = false) {
        guard let node = presenter?.views[id], let scroll = node.scroll,
              scroll.documentView != nil else { return }
        let content = node.laidOutContentBox()
        let clip = scroll.contentView
        let horizontal = entries[id]?.snapshot.horizontal ?? false
        fit(node, scroll, extent: extent, horizontal: horizontal)
        // The anchor stays put, except under a knob held at the end (`KnobDrag`).
        // A `scrollIntoView`'s move is made whatever the knob or a rubber band
        // holds (LLP 1070.000 §2.6); the reader's motion after it takes over.
        let holdsEnd = !authored && KnobDrag.of(scroll)?.holdsEnd == true
        guard authored || holdsEnd || !scroll.scrollsItself else { return }
        let r = scroll.scrollRange, z = max(scroll.magnification, 0.01), i = scroll.contentInsets
        let through = drawnThrough(id, node, scroll)
        let at = horizontal ? clip.bounds.minX : clip.bounds.minY
        let wanted = CGFloat(top) + (horizontal ? content.minX - i.left / z + through.left : content.minY - i.top / z + through.top)
        let minimum = horizontal ? r.minX : r.minY
        let maximum = horizontal ? r.maxX : r.maxY
        // A running animation takes the correction as its own target or is stopped by it, below.
        if !authored && !holdsEnd && !animating.contains(id) && Self.leavesRubberBand(at: at, wanted: wanted, minimum: minimum, maximum: maximum) { return }
        let along = (holdsEnd || toEnd) ? maximum : min(maximum, max(minimum, wanted))
        let target = horizontal ? NSPoint(x: along, y: clip.bounds.minY) : NSPoint(x: clip.bounds.minX, y: along)
        let half = scroll.scrollReadBackHalfPixel
        let same = abs(clip.bounds.minX - target.x) <= half && abs(clip.bounds.minY - target.y) <= half
        // A smooth correction is AppKit's scroll animation (LLP 1070.000
        // §6.2), as UIKit's is on iOS; one already running goes on and
        // takes this target when it lands. Under Reduce Motion it lands at
        // once, as an element's reveal does (§14).
        if smooth && !ExactEnv.agentFreezes && !DisplayPreferences.reducedMotion && !holdsEnd && node.window != nil {
            if animating.contains(id) { owedTargets[id] = target; return }
            guard !same else { return }
            animate(id, scroll, to: target)
            return
        }
        // An ordinary correction stops a running one, even where it already is
        if animating.contains(id) { stopAnimation(id) }
        guard !same else { return }
        clip.scroll(to: target)
        scroll.reflectScrolledClipView(clip)
    }
    func focusedView() -> UInt32? {
        guard let presenter, let responder = presenter.viewport.window?.firstResponder else { return nil }
        return presenter.keyTarget(responder)?.id
    }
    private func nodeID(_ hit: NSView?) -> UInt32? {
        var view = hit
        while let current = view {
            if let node = current as? NodeView, presenter?.views[node.id] === node { return node.id }
            view = current.superview
        }
        return nil
    }
    /// The reader's hand on a list, heard before the app's handlers can make a
    /// request in answer (LLP 1070.000 §2.5): a press or a wheel; a key is not
    /// heard, what it scrolls is motion like any other. `ExactView`'s own
    /// monitor calls this first for presses: AppKit runs local monitors in no
    /// set order. This host's monitor (`startTracking`) calls it for a wheel
    /// and a middle press, which `ExactView`'s does not hear, before AppKit
    /// gives them to the views that run the app's handlers.
    func heard(_ event: NSEvent) {
        guard let presenter, event.window === presenter.viewport.window else { return }
        switch event.type {
        case .leftMouseDown, .rightMouseDown, .otherMouseDown:
            // A press on a list's port, a row or its scroller.
            gestureBegan(around: hitView(event), at: event.timestamp)
        case .scrollWheel:
            // A trackpad gesture's contact over a list, from when it began
            // (fingers resting first, `mayBegin`, or moving at once,
            // `began`), or a wheel's notch (no phase), is the reader's
            // gesture; not momentum, nor a gesture's change.
            guard event.momentumPhase.isEmpty else { return }
            let may = event.phase.contains(.mayBegin), began = event.phase.contains(.began)
            if may || (began && wheelPhase != NSEvent.Phase.mayBegin.rawValue) { contactAt = event.timestamp }
            if !event.phase.isEmpty { wheelPhase = event.phase.rawValue }
            if event.phase.isEmpty || may || began {
                gestureBegan(around: hitView(event), at: event.phase.isEmpty ? event.timestamp : contactAt)
            }
        default: break
        }
    }
    /// The view under `event`'s point.
    private func hitView(_ event: NSEvent) -> NSView? {
        guard let presenter else { return nil }
        let point = presenter.viewport.superview?.convert(event.locationInWindow, from: nil) ?? event.locationInWindow
        return presenter.viewUnder(point)
    }
    func startTracking() {
        let monitor = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .leftMouseUp,
            .rightMouseDown, .rightMouseUp, .otherMouseDown, .otherMouseUp, .keyDown, .scrollWheel]) { [weak self] event in
            guard let self, let presenter, event.window === presenter.viewport.window else { return event }
            switch event.type {
            case .leftMouseDown, .rightMouseDown, .otherMouseDown:
                pointerDown(nodeID(hitView(event)), event: event)
                // A middle press, which `ExactView`'s monitor does not hear
                if event.type == .otherMouseDown { heard(event) }
            case .scrollWheel:
                heard(event)
            case .leftMouseUp, .rightMouseUp, .otherMouseUp:
                // Release after AppKit delivers this event and any authored
                // handler. Captured generation is checked by the weak helper.
                releaseInteractionLater()
            case .keyDown:
                if event.keyCode == 53 { releaseInteractionLater() }
            default: break
            }
            return event
        }
        let observer = NotificationCenter.default.addObserver(forName: NSWindow.didResignKeyNotification,
            object: nil, queue: .main) { [weak self] notification in
                guard let self, let window = notification.object as? NSWindow else { return }
                if presenter?.hosts(window) == true { presenter?.cancelTablePress() }
                if window === presenter?.viewport.window { releaseInteractionLater() }
            }
        stopTracking = {
            if let monitor { NSEvent.removeMonitor(monitor) }
            NotificationCenter.default.removeObserver(observer)
        }
    }
}
#endif
