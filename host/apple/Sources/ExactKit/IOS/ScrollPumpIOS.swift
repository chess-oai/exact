// UIKit moves the scrollport; row construction follows at the end of its UI updates.
// @ref LLP 1044.000 §6 S5; LLP 1010 §6 — visible-only rescue, bounded lead; LLP 1050.000 §6 — when a slice runs.
#if os(iOS) || os(tvOS)
import UIKit

package final class ScrollPump: NSObject, UIScrollViewDelegate {
    private weak var presenter: Presenter?
    #if DEBUG
    private(set) var fillPasses = 0
    var clock: () -> TimeInterval = CACurrentMediaTime
    #else
    @inline(__always) private func clock() -> TimeInterval { CACurrentMediaTime() }
    #endif
    private var epoch = 0
    private var inScroll = false
    private var travel: [UInt32: Travel] = [:]
    private var rasterLimited = false
    private var rasterTravelTimer: Timer?
    private var costs: [UInt32: FillCost] = [:]
    /// Seconds a glimpse took per row it built, per list.
    private var glimpseCosts: [UInt32: TimeInterval] = [:]
    private var textPending = false
    /// Paragraph entered a window between batches without an op (`WindowMoveIOS`).
    private var textBecameVisible = false
    /// Defers intermediate `paintVisibleText` passes inside `scrollViewDidScroll` until `scrolled(_:)` runs once.
    var deferVisibleTextPaint = false
    private var scrolledWhileApplying = false
    private var refreshingText = false
    package internal(set) var refreshInterval = 1.0 / 60
    private var lastScroll = -Double.infinity
    /// Scrollers a finger dragged, which UIKit then moves until they rest (`dragBegan`)
    private let moving = NSHashTable<UIScrollView>.weakObjects()
    /// `scrollEnded` deferred a turn when UIKit still reported `isDragging`/`isDecelerating` inside its end delegate.
    private var scrollEndQueued = false
    /// The `UIUpdateLink` on the viewport, whose updates run the slices (iOS and tvOS 18)
    private var updateLink: AnyObject?
    /// The update link asks UIKit for updates of its own.
    package var requestsUpdates: Bool {
        if #available(iOS 18, tvOS 18, *), let link = updateLink as? UIUpdateLink { return link.isEnabled && link.requiresContinuousUpdates }
        return false
    }
    #if DEBUG
    /// Tests run the schedule of iOS and tvOS 17, which have no `UIUpdateLink`, on a newer system.
    var usesAppClock = false { didSet { unschedule(); schedule() } }
    #else
    private let usesAppClock = false
    #endif
    /// A slice left its rows to the next one; that one builds them.
    private var fillDeferred = false

    init(_ presenter: Presenter) {
        self.presenter = presenter
        super.init()
    }
    deinit {
        unschedule()
        restTimer?.invalidate()
        rasterTravelTimer?.invalidate()
        ImageLink.travelling?(self, false)
    }
    /// Owed rows or text wait for a slice: the update link is enabled, or the app's clock is asked for frames.
    var asksForFrames: Bool {
        if #available(iOS 18, tvOS 18, *), (updateLink as? UIUpdateLink)?.isEnabled == true { return true }
        return FrameClock.shared.wants(self)
    }
    /// How long one slice builds rows and text: a quarter of the fastest frame (LLP 1050.000 §5).
    var sliceBudget: TimeInterval { min(0.004, max(0.001, refreshInterval * 0.24)) }
    /// Seconds a list must be still before what it cached for travel is
    /// let go (`ExactSession.rest`).
    static let restDelay = 2.0
    private var restTimer: Timer?
    /// Travel (points/s) past which images decode one at a time.
    static let fastTravel = 20_000.0
    package static let travelLifetime = 0.15

    /// `step`: the speed of a step taken for a jump, which the next step
    /// confirms as travel when it repeats it.
    /// `crossed`: the last sampled step's length, a jump's too.
    /// `layout`: the port, the extent and the insets along the axis that
    /// the sample was taken under.
    private struct ScrollLayout: Equatable {
        var port: CGFloat, extent: CGFloat, before: CGFloat, after: CGFloat
    }
    private struct Travel {
        var top: CGFloat, time: TimeInterval, velocity = 0.0, step = 0.0, crossed: CGFloat = 0, previousCrossed: CGFloat = 0
        var layout: ScrollLayout
    }
    private struct FillCost {
        var perRow: TimeInterval?
        var lastRows = 1
        mutating func record(_ seconds: TimeInterval, rows: Int) {
            guard rows > 0 else { return }
            let sample = max(0.000001, seconds / Double(rows))
            perRow = max(sample, (perRow ?? sample) * 0.75 + sample * 0.25)
            lastRows = rows
        }
        func rows(in seconds: TimeInterval) -> UInt32 {
            guard seconds > 0 else { return 0 }
            guard let perRow else { return 1 }
            return UInt32(max(0, min(Double(lastRows) * 2, floor(seconds * 0.9 / perRow), Double(UInt32.max - 1))))
        }
    }
    func velocity(_ id: UInt32) -> Double {
        guard !ExactEnv.agentFreezes, let t = travel[id], clock() - t.time < Self.travelLifetime else { return 0 }
        return t.velocity
    }
    func leadTime(_ id: UInt32) -> Double { refreshInterval * 2 + (presenter?.collections.fillLatency[id] ?? 0) }
    /// Ports a frame at or past which a list outruns its slices.
    static let outrun = 1.0
    /// Whether `id` travels a port or more each frame (LLP 1050.000 D2 as
    /// built): every frame then shows rows none before it showed, and a
    /// slice, which lands a frame or more after it is posted and reaches
    /// three ports ahead at most, builds rows the list has passed by the
    /// time they could show. Such a list posts none: the rescue in its
    /// scroll callback, what shows and nothing more, is its fill, and the
    /// fill it is owed waits until it slows.
    /// A list held still (a scroll indicator's drag paused) outruns nothing
    /// once a frame and a half has passed without a move: what its glimpses
    /// left is built at once.
    func outruns(_ id: UInt32) -> Bool {
        guard let node = presenter?.views[id], let scroll = node.scrollView,
              let t = travel[id], clock() - t.time < refreshInterval * 1.5 else { return false }
        let horizontal = presenter?.collections.snapshot(id)?.horizontal == true
        let port = Double(horizontal ? scroll.bounds.width : scroll.bounds.height)
        return port > 0 && abs(velocity(id)) * refreshInterval >= port * Self.outrun
    }
    /// Whether `id`'s last step, within the last frame and a half, crossed a
    /// port: a scroll indicator dragged, whose steps vary too much from frame
    /// to frame to read as travel, or a long animated scroll. An explicit
    /// `step` must cross one too.
    func crossing(_ id: UInt32, step: CGFloat? = nil) -> Bool {
        guard let node = presenter?.views[id], let scroll = node.scrollView, let t = travel[id],
              clock() - t.time < refreshInterval * 1.5 else { return false }
        let port = presenter?.collections.snapshot(id)?.horizontal == true ? scroll.bounds.width : scroll.bounds.height
        return port > 0 && t.crossed >= port && (step ?? port) >= port
    }
    /// The rows a rescue of `id` may build (`CollectionHost.glimpse`): while
    /// its steps cross a port each frame (this one's too), or a finger moves
    /// it a port in one (only the scroll indicator's drag can), or while a
    /// glimpse left what shows unbuilt, as many as its measured cost fits in
    /// three fifths of a frame (at least one, the middle's); nil otherwise,
    /// when a rescue builds all that shows. A lone jump builds all of it,
    /// which is one frame's rows.
    func glimpse(_ id: UInt32) -> UInt32? {
        guard let p = presenter, let node = p.views[id], let scroll = node.scrollView else { return nil }
        if !p.collections.glimpses.contains(id) {
            let horizontal = p.collections.snapshot(id)?.horizontal == true
            let port = horizontal ? scroll.bounds.width : scroll.bounds.height
            let step = travel[id]?.crossed ?? 0
            let repeated = travel[id].map { $0.previousCrossed >= port && step >= port } ?? false
            guard (port > 0 && repeated) || (scroll.isTracking && port > 0 && step >= port) else { return nil }
        }
        return glimpseRows(id)
    }
    private func glimpseRows(_ id: UInt32) -> UInt32 {
        guard let perRow = glimpseCosts[id] else { return 2 }
        return UInt32(max(1, min(64, (refreshInterval * 0.6 / perRow).rounded(.down))))
    }
    /// What a glimpse of `id` cost: `seconds` for `rows` built.
    func glimpsed(_ id: UInt32, seconds: TimeInterval, rows: Int) {
        guard rows > 0 else { return }
        let sample = max(0.000001, seconds / Double(rows))
        glimpseCosts[id] = glimpseCosts[id].map { $0 * 0.5 + sample * 0.5 } ?? sample
    }
    func sampleScroll(_ node: NodeView) {
        guard let p = presenter, !p.applying, !p.collections.correcting,
              p.collections.owns(node.id), !p.collections.animating.contains(node.id),
              let scroll = node.scrollView else { return }
        sample(node, now: clock())
        updateRasterTravel()
        if p.collections.snapshot(node.id)?.seeking == true,
           scroll.scrollsItself { p.collections.gestureBegan(node.id) }
    }
    private func sample(_ node: NodeView, now: TimeInterval) {
        guard let scroll = node.scrollView else { return }
        // Along the list's own axis (LLP 1070 H3): a row list travels on x.
        let horizontal = presenter?.collections.snapshot(node.id)?.horizontal == true
        let top = horizontal ? scroll.contentOffset.x : scroll.contentOffset.y
        let inset = scroll.adjustedContentInset
        let layout = horizontal ? ScrollLayout(port: scroll.bounds.width, extent: scroll.contentSize.width, before: inset.left, after: inset.right)
                                : ScrollLayout(port: scroll.bounds.height, extent: scroll.contentSize.height, before: inset.top, after: inset.bottom)
        var t = travel[node.id] ?? Travel(top: top, time: now, layout: layout)
        // An offset that moved with the port, the extent or the insets is
        // layout's, which keeps it in range, unless a finger or a fling
        // moves the list: no travel. A list opening at its end moved 350
        // points as the bars' insets reached it (r25's photos), which the
        // runner took for the reader leaving the end (`leave_end_if_moved`),
        // and the tab bar's inset then left its last row under the bar.
        if t.layout != layout, !scroll.scrollsItself {
            travel[node.id] = Travel(top: top, time: now, layout: layout)
            return
        }
        // An offset past either end of the scrollable range is rubber-band
        // overscroll: UIKit's spring brings it back to the edge it left, so
        // neither the bounce nor the frame that lands back on the edge is
        // travel for the fill to lead.
        let first = -layout.before
        let last = max(first, layout.extent + layout.after - layout.port)
        if top < first - 0.5 || top > last + 0.5 || t.top < first - 0.5 || t.top > last + 0.5 {
            travel[node.id] = Travel(top: top, time: now, layout: layout)
            return
        }
        let delta = top - t.top, elapsed = now - t.time
        let previousCrossed = elapsed < refreshInterval * 1.5 ? t.crossed : 0
        // A step longer than the port that the travel so far doesn't predict
        // is a jump, not travel: nothing to lead. A fast fling moves more
        // than a small port each frame (an inner strip at 96k pt/s): the
        // step after a jump that repeats it is travel, which the fill leads.
        let port = layout.port
        let predicted = CGFloat((t.velocity != 0 ? t.velocity : t.step) * max(elapsed, 0))
        if abs(delta) > port && abs(delta - predicted) > port {
            travel[node.id] = Travel(top: top, time: now, step: elapsed > 0 ? Double(delta) / max(elapsed, refreshInterval / 2) : 0, crossed: abs(delta), previousCrossed: previousCrossed, layout: layout)
            return
        }
        if delta != 0, elapsed > 0 {
            t.previousCrossed = previousCrossed
            let speed = Double(delta) / max(elapsed, refreshInterval / 2)
            t.velocity = elapsed > Self.travelLifetime || speed * t.velocity <= 0 ? speed : t.velocity * 0.5 + speed * 0.5
            t.top = top; t.time = now; t.crossed = abs(delta); t.layout = layout
        }
        travel[node.id] = t
    }
    /// An anchor's correction moved the port (`CollectionHost.shift`): its
    /// travel goes on from the moved offset.
    func shifted(_ id: UInt32, by delta: CGFloat) {
        travel[id]?.top += delta
    }
    /// A scroller moved: sample a collection's travel and schedule its text.
    package func scrolled(_ node: NodeView?) {
        guard let p = presenter else { return }
        if p.applying { scrolledWhileApplying = true; p.scheduleHoverReconcile(); return }
        // Re-entry while this scroll pass already paints visible text and schedules the owed work loses nothing.
        guard !inScroll else { return }
        p.scheduleHoverReconcileAfterScroll()
        ImageLink.pixelated?.refresh(in: p)
        inScroll = true
        defer { inScroll = false }
        lastScroll = clock()
        // The frame sampler measures a scroll's frames, UIKit's deceleration's included
        p.session?.sampler?.activity()
        armRest(after: Self.restDelay)
        p.leaves?.scrolled()
        #if os(iOS)
        // A drag held still over what scrolled is found again at the next frame (LLP 1094.000 D18)
        p.dragIn?.scrolled()
        #endif
        p.menus.rehostPopovers()
        // Give pixels to what this frame shows before it commits. Text
        // within reach and pending rows are built once the update ends.
        if !deferVisibleTextPaint, p.paintVisibleText() { textPending = true }
        schedule()
    }
    package func scrollViewDidScroll(_ scrollView: UIScrollView) {
        ControlBars.scrolled(scrollView)
        presenter?.onScrolled?(nil, Double(scrollView.contentOffset.x), Double(scrollView.contentOffset.y))
        presenter?.tipsScrolled()
        FrameSampler.scrolled(scrollView, in: presenter?.session, person: false)
        presenter?.session?.frameHealth.trackScrolled(scrollView)
        if let p = presenter, p.documentFixed {
            // Only a script scrolls a fixed document: its mount takes the
            // offset, and the native container keeps its place on screen.
            p.placeDocumentMount()
            if !p.applying { p.navigation.fitOwner() }
            p.owners.publish()
        }
        presenter?.stickies.scrolled(nil); scrolled(nil)
        if let p = presenter, !p.applying, !SafeAreaSteps.isStepping, scrollView === p.viewport {
            for id in p.scrollers {
                guard let node = p.views[id], node.extras?.scrollTerms != nil,
                      let sv = node.scrollView, sv.isDescendant(of: scrollView) else { continue }
                node.writeTerms()
            }
        }
        #if os(iOS)
        presenter?.textSelection.scrolled(scrollView)
        #endif
    }
    // The page's element reveals (`IntoView.swift`).
    #if os(iOS)
    package func scrollViewShouldScrollToTop(_ scrollView: UIScrollView) -> Bool {
        presenter?.elementScrolls.userScrolled(scrollView)
        return true
    }
    #endif
    package func scrollViewWillBeginDragging(_ scrollView: UIScrollView) {
        dragBegan(scrollView)
        presenter?.elementScrolls.userScrolled(scrollView)
        if let session = presenter?.session { session.frameHealth.beginScroll(scrollView, session: session) }
        #if os(iOS)
        presenter?.textSelection.scrollWillBeginDragging(scrollView)
        #endif
    }
    #if os(iOS)
    package func scrollViewWillEndDragging(_ scrollView: UIScrollView, withVelocity velocity: CGPoint, targetContentOffset: UnsafeMutablePointer<CGPoint>) {
        if PinchLift.consume(for: scrollView) { targetContentOffset.pointee = scrollView.contentOffset }
    }
    #endif
    package func scrollViewDidEndDragging(_ scrollView: UIScrollView, willDecelerate decelerate: Bool) {
        if !decelerate { presenter?.session?.frameHealth.endScroll(scrollView); scrollEnded() }
    }
    package func scrollViewDidEndDecelerating(_ scrollView: UIScrollView) {
        presenter?.session?.frameHealth.endScroll(scrollView)
        scrollEnded()
    }
    package func scrollViewDidEndScrollingAnimation(_ scrollView: UIScrollView) { presenter?.elementScrolls.revealEnded(scrollView) }

    func noteTextMovedIntoWindow() { textBecameVisible = true }

    func batchApplied(moved: Bool = false, empty: Bool = false, textChanged: Bool = false) {
        let movedOffset = scrolledWhileApplying
        scrolledWhileApplying = false
        let wokeText = textBecameVisible
        textBecameVisible = false
        let active = !empty || moved || movedOffset || textChanged || wokeText
        // A list that never scrolls, or whose rows change in place (live
        // prices), leaves launch's pixels and replaced labels in the caches
        // just the same: rest after a change as after a scroll. An empty batch
        // that moved nothing and owes no text or rest work stays idle (#3189).
        if active { armRest(after: Self.restDelay) }
        // A batch that moved a scroll offset (whose scroll callback was skipped
        // while applying) or moved frames can expose offscreen owed paragraphs;
        // paint what now shows before this frame commits (expo/exact#2471).
        if (movedOffset || moved), !deferVisibleTextPaint, let p = presenter {
            p.paintVisibleText()
        }
        if active, let p = presenter, !p.textViews.isEmpty { textPending = true }
        schedule()
    }
    func requestText() { textPending = true; schedule() }
    /// A worker's slot freed: its completion already has a main-queue turn,
    /// which hands the slot its next paragraph; only work left for lack of
    /// time waits for a slice.
    func textSlotFreed() {
        textPending = true
        // A slot can also free inside a batch's apply or a walk, which take a finished worker's pixels. Returning
        // there loses nothing: `batchApplied`, and this pump's own refresh's caller, schedule what is left owed.
        guard let p = presenter, !p.applying, !refreshingText else { return }
        // An urgent paint keeps its clip geometry: the next slice hands out the slot
        guard !inScroll, p.textClips == nil else { schedule(); return }
        refreshText(deadline: clock() + sliceBudget)
        schedule()
    }
    /// A collection owes a report (LLP 1050.000): the next slice builds it.
    func requestFill() { schedule() }
    /// Build each owed collection's rows for this slice: as many as its
    /// measured per-row cost fits, at least one, and at least what the next
    /// two frames of travel uncover — so the scroll callback that follows
    /// finds its rows built instead of building them itself. What a slice
    /// needs overrides its time budget, so a longer lead builds bursts that
    /// make frames late (a fast inbox built ~20 messages in one slice). A
    /// list whose next two frames' travel is covered waits for the next
    /// slice, once, when the update that ends at `end` left less than the
    /// slice's budget or less than one of the list's rows costs: a row begun
    /// then would delay the next update.
    @discardableResult
    private func fillCollections(deadline: TimeInterval, end: TimeInterval) -> Int {
        guard let p = presenter else { return 0 }
        #if DEBUG
        fillPasses += 1
        #endif
        var rows = 0
        let mayDefer = !fillDeferred
        fillDeferred = false
        for id in p.collections.fillPending.sorted() where !p.collections.ancestorMoving(id) && !outruns(id) && !crossing(id) {
            let started = clock()
            // What a glimpse left of what shows: a glimpse's rows a frame,
            // the middle's first, until what shows is built.
            if p.collections.glimpses.contains(id), !p.collections.covers(id) {
                let created = p.collections.fillSlice(id, limit: glimpseRows(id), glimpse: true)
                glimpsed(id, seconds: clock() - started, rows: created)
                rows += created
                continue
            }
            let cost = costs[id] ?? FillCost(), left = end - started
            if mayDefer, left < sliceBudget || cost.rows(in: left) == 0,
               p.collections.rowsToCover(id, ahead: CGFloat(velocity(id) * refreshInterval * 2)) == 0 {
                fillDeferred = true; continue
            }
            let fits = cost.rows(in: deadline - started)
            // A slice built off main lands a measured latency later: lead by it.
            let latency = p.collections.fillLatency[id] ?? 0
            let needed = p.collections.rowsToCover(id, ahead: CGFloat(velocity(id) * (refreshInterval * 2 + latency)))
            let created = p.collections.fillSlice(id, limit: max(1, fits, needed))
            costs[id, default: FillCost()].record(clock() - started, rows: created)
            rows += created
        }
        return rows
    }
    /// Whether any collection has owed rows a slice can build now: outside an open batch (`!inBatch`),
    /// not waiting for `exact.owner` (`waitingForOwner`), and not waiting for an off-main slice in flight
    /// (`filling?() == true`). Each wait schedules again when it ends (`endBatch`, `resumeAfterOwnerIdle`, `landed`).
    private var collectionsOwed: Bool {
        guard let collections = presenter?.collections else { return false }
        return !collections.fillPending.isEmpty && !collections.waitingForOwner && !collections.inBatch && collections.filling?() != true
    }
    /// What a slice has to build now: text a worker's slot has room for, and collections' buildable rows. Text that
    /// waits only for a slot is scheduled again when one frees (`textSlotFreed`).
    private var owed: Bool {
        guard let p = presenter else { return false }
        return (textPending && p.textRasters.hasRoom) || collectionsOwed
    }
    /// Schedules slices (`slice(until:)`) for as long as work is owed: at the end of UIKit's UI updates of the
    /// viewport ([`UIUpdateLink`](https://developer.apple.com/documentation/uikit/uiupdatelink)), which UIKit runs
    /// only while a window shows the viewport, so one that is not shown builds nothing until it is.
    /// - While UIKit scrolls one of the presenter's scrollers in its updates (`UIScrollView.scrollsInUpdates`),
    ///   those updates carry the slices and the link only observes them: a link that asks for a rate then shows
    ///   frames in which a deceleration has not moved (expo/exact#2180).
    /// - Otherwise the link requests updates at the display's full rate, which the slice's budget assumes.
    ///
    /// Every slice ends here, so a motion that begins, which brings updates, needs no call. A drag or a deceleration
    /// that ends does (`scrollEnded`); an animated scroll ends inside its last update. iOS and tvOS 17 have no
    /// update link: the app's clock runs the slices in its frames, before their commit and without asking for a rate.
    private func schedule() {
        guard let p = presenter else { return }
        let owed = self.owed
        if #available(iOS 18, tvOS 18, *), !usesAppClock {
            guard owed || updateLink != nil else { return }
            let link = link(on: p.viewport)
            if link.isEnabled != owed { link.isEnabled = owed }
            let requests = owed && !scrollsInUpdates
            if link.requiresContinuousUpdates != requests { link.requiresContinuousUpdates = requests }
            let range = requests ? FrameClock.full(on: p.viewport.window?.screen) : .default
            if link.preferredFrameRateRange != range { link.preferredFrameRateRange = range }
        } else if !owed {
            FrameClock.shared.drop(self)
        } else if !FrameClock.shared.wants(self) {
            FrameClock.shared.want(self, .scroll) { [weak self] in self?.slice(until: $0.targetTimestamp) }
        }
    }
    private func unschedule() {
        if #available(iOS 18, tvOS 18, *) { (updateLink as? UIUpdateLink)?.isEnabled = false }
        FrameClock.shared.drop(self)
    }
    @available(iOS 18, tvOS 18, *)
    private func link(on viewport: UIView) -> UIUpdateLink {
        if let link = updateLink as? UIUpdateLink { return link }
        let link = UIUpdateLink(view: viewport)
        // The end of an update is where UIKit leaves time for work deferred from it, until the update's deadline
        link.addAction(to: .exactUpdateEnd) { [weak self] _, info in self?.slice(until: info.completionDeadlineTime) }
        updateLink = link
        return link
    }
    /// The viewport joined or left a window, which changes the scrollers UIKit can move
    func windowChanged() { schedule() }
    /// A finger began dragging `scrollView`, which UIKit moves from now until it rests, before any scroll callback
    /// of the gesture.
    package func dragBegan(_ scrollView: UIScrollView) {
        #if os(iOS)
        PinchLift.clearIfEnded(for: scrollView)
        #endif
        moving.add(scrollView)
        syncScreenRefreshInterval()
        presenter?.leaves?.dragBegan()
    }
    /// Scroll timing in `clock()` units for a late fill's landing (`FillLandingAligner`)
    var lastScrollTime: TimeInterval { lastScroll }
    var currentTime: TimeInterval { clock() }
    var currentFrameDuration: TimeInterval { max(1.0 / 240.0, min(1.0 / 30.0, refreshInterval)) }
    /// UIKit scrolls one of the scrollers in its UI updates, one every frame (`UIScrollView.scrollsInUpdates`)
    var scrollsInUpdates: Bool { anyScroller(\.scrollsInUpdates) }
    package var isScrollingMotion: Bool { anyScroller(\.isScrollingMotion) }
    private var scrollerMoves: Bool { anyScroller(\.scrollsItself) }
    /// Whether `test` holds for a scroller a finger dragged or one of the presenter's, in a window: one that left
    /// its window moves no more.
    private func anyScroller(_ test: (UIScrollView) -> Bool) -> Bool {
        if moving.allObjects.contains(where: { $0.window != nil && test($0) }) { return true }
        guard let p = presenter else { return false }
        if p.viewport.window != nil && test(p.viewport) { return true }
        return p.scrollers.contains { p.views[$0]?.scrollView.map { $0.window != nil && test($0) } == true }
    }
    /// A scroller came to rest: its drag ended without a fling, or its
    /// deceleration ended. UIKit's updates stop with the scroll, and its end
    /// can arrive outside one (a finger that caught a fling lifts so), so
    /// work still owed is scheduled again here. Heavy leaves held for the
    /// rest are made unless another scroller moves.
    package func scrollEnded() {
        if scrollerMoves {
            // Inside `scrollViewDidEndDragging`/`scrollViewDidEndDecelerating`, UIKit may still report
            // `isDragging`/`isDecelerating` as true until the delegate callback returns; recheck next turn.
            guard !scrollEndQueued else { return }
            scrollEndQueued = true
            let generation = epoch
            DispatchQueue.main.async { [weak self] in
                guard let self, self.epoch == generation else { return }
                self.scrollEndQueued = false
                self.finishScrollEnded()
            }
            return
        }
        finishScrollEnded()
    }
    private func finishScrollEnded() {
        schedule()
        // Dropping while another scroller still moves loses nothing: that scroller reports its own end,
        // and a resting finger on a collection-owned list ends through `NodeView.endScroll()`.
        guard !scrollerMoves else { return }
        presenter?.session?.flushDeferredFillLanding()
        presenter?.leaves?.scrollEnded()
    }
    /// Once scrolling has been still for `restDelay` after a scroll or a
    /// batch, the session trims its caches. Cold pictures survive within a
    /// byte cap so returning to a page can reuse them; memory pressure drops them.
    private func armRest(after delay: TimeInterval) {
        guard restTimer == nil else { return }
        restTimer = Timer.scheduledTimer(withTimeInterval: delay, repeats: false) { [weak self] _ in
            guard let self else { return }
            restTimer = nil
            let still = clock() - lastScroll
            if still < Self.restDelay { armRest(after: Self.restDelay - still); return }
            // Cold shaped text is held to the screens a scroll passes.
            if let p = presenter, let text = p.session?.text {
                var visible = 0
                p.textIndex.visit(p.textViews, reach: 0, viewport: p.viewport) { if p.textIsVisible($0) { visible += 1 }; return true }
                text.fitShaped(visibleParagraphs: visible)
                if let m = text.measurer { Owner.shared.post { m.fitShaped(visibleParagraphs: visible) } }
            }
            presenter?.session?.rest()
        }
    }
    private func updateRasterTravel() {
        let now = clock()
        let expires = ExactEnv.agentFreezes ? nil : travel.values.lazy
            .filter { abs($0.velocity) > Self.fastTravel && now - $0.time < Self.travelLifetime }
            .map { $0.time + Self.travelLifetime }.max()
        let fast = expires != nil
        if fast != rasterLimited {
            rasterLimited = fast
            ImageLink.travelling?(self, fast)
        }
        // A finger can stay still while covered travel asks for no frames.
        if let expires {
            guard rasterTravelTimer == nil else { return }
            let timer = Timer(timeInterval: expires - now, repeats: false) { [weak self] _ in
                guard let self else { return }
                self.rasterTravelTimer = nil
                self.updateRasterTravel()
            }
            rasterTravelTimer = timer
            RunLoop.main.add(timer, forMode: .common)
        } else {
            rasterTravelTimer?.invalidate()
            rasterTravelTimer = nil
        }
    }
    /// Records main-thread apply cost of an off-main fill slice so `FillCost` scales on async fills too.
    func recordFillCost(_ id: UInt32, seconds: TimeInterval, rows: Int) {
        costs[id, default: FillCost()].record(seconds, rows: rows)
    }
    private func syncScreenRefreshInterval() {
        guard let fps = presenter?.viewport.window?.screen.maximumFramesPerSecond, fps > 0 else { return }
        refreshInterval = 1.0 / Double(fps)
    }
    /// One slice of the owed rows and text, at the end of a UI update: what fits the slice's budget and the time
    /// to the update's deadline `end`, past which the work would delay the next update.
    func slice(until end: TimeInterval) {
        // Returning while a batch applies loses nothing: `batchApplied` schedules what it leaves owed
        guard let p = presenter, !p.applying else { return }
        syncScreenRefreshInterval()
        let deadline = min(clock() + sliceBudget, end)
        if collectionsOwed {
            let post = Presenter.signpostLog.signpostsEnabled ? Presenter.signposts.beginInterval("pump-collection") : nil
            let rows = HostPhases.shared.measure(.rows) { fillCollections(deadline: deadline, end: end) }
            if let post { Presenter.signposts.endInterval("pump-collection", post, "rows=\(rows)") }
        }
        refreshText(deadline: deadline)
        // One image decode at a time while a list travels fast.
        updateRasterTravel()
        schedule()
    }
    private func refreshText(deadline: TimeInterval) {
        guard textPending, let p = presenter, !refreshingText else { return }
        refreshingText = true
        defer { refreshingText = false }
        let post = Presenter.signpostLog.signpostsEnabled ? Presenter.signposts.beginInterval("pump-text") : nil
        // Lead the fastest list's travel.
        let fastest = p.listViews.keys.map { velocity($0) }.max { abs($0) < abs($1) } ?? 0
        textPending = HostPhases.shared.measure(.text) { p.refreshVisibleText(deadline: deadline, velocity: CGFloat(fastest), interval: refreshInterval) }
        if let post { Presenter.signposts.endInterval("pump-text", post) }
    }
    /// Agent reads keep their settled contract, outside the scroll callback.
    func settle() {
        presenter?.collections.drain?()
        for _ in 0..<8 {
            presenter?.collections.settle()
            guard let collections = presenter?.collections, !collections.fillPending.isEmpty else { break }
            for id in collections.fillPending.sorted() { collections.fillSlice(id, limit: UInt32.max - 1) }
        }
        presenter?.collections.settle()
        textPending = presenter?.refreshVisibleText() ?? false
        schedule()
    }
    func reset() {
        unschedule(); epoch += 1
        restTimer?.invalidate(); restTimer = nil
        travel.removeAll(); costs.removeAll(); glimpseCosts.removeAll()
        updateRasterTravel()
        textPending = false; textBecameVisible = false; scrolledWhileApplying = false
        lastScroll = -.infinity
        moving.removeAllObjects(); scrollEndQueued = false
    }
    func forget(_ id: UInt32) {
        if !travel.isEmpty { forgetTravel(id) }
        if !costs.isEmpty { costs[id] = nil }
        if !glimpseCosts.isEmpty { glimpseCosts[id] = nil }
    }
    /// A smooth correction ended: no travel sample outlives it.
    func forgetTravel(_ id: UInt32) {
        guard travel.removeValue(forKey: id) != nil else { return }
        updateRasterTravel()
    }

}

@available(iOS 18, tvOS 18, *)
extension UIUpdateActionPhase {
    /// iOS 18 never delivers `.afterUpdateComplete` (expo/exact#4028); fall back to `.afterCATransactionCommit`
    /// before iOS/tvOS 26 so deferred scroll slices, Frame Health, and update recording still run each update.
    package static var exactUpdateEnd: UIUpdateActionPhase {
        exactUpdateEnd(atLeast26: { if #available(iOS 26, tvOS 26, *) { true } else { false } }())
    }
    package static func exactUpdateEnd(atLeast26: Bool) -> UIUpdateActionPhase {
        atLeast26 ? .afterUpdateComplete : .afterCATransactionCommit
    }
}
#endif
