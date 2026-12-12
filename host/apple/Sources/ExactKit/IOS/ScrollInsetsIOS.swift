#if os(iOS) || os(tvOS)
import ExactCore
import UIKit

/// A native scroll view whose own layout clears some depth of the occupied region on some edges, top right bottom
/// left, as a grouped list insets its cards and row content through its layout margins from the side clearance D14's
/// writer allows it (`allow(left:right:)`). D14's writer writes the occupied depth less what the layout clears, and
/// the indicators, which the layout does not move, by D14's indicator rule (`ScrollInsetsIOS.insets`, LLP 1123 D9, D15).
package protocol BandConsumer: AnyObject {
    /// Gives the scroll view's layout the physical left and right side clearance it may take (`ScrollTerms.container(band:)`),
    /// before `consumedBand` is read.
    func allow(left: CGFloat, right: CGFloat)
    var consumedBand: [CGFloat] { get }
}

/// D14's one writer of a scroller's content and indicator insets (LLP 1123): the kernel's terms
/// (`Kernel::scroll_terms`), the scroller's authored rows and its held terms, with the band and
/// the adjustment UIKit gives, written as one `contentInset` and two indicator insets. On each
/// edge the occupied depth is the larger of the container term and the keyboard term. The
/// container term is `reserved` where Exact reserves; elsewhere it is the scroller's overlap with
/// its owner's band, where that band reaches it. Where the container term is the band, the writer
/// adds what UIKit's adjustment *P* leaves of the occupied depth to the authored and held terms.
/// Where Exact reserves, the band does not reach the scroller, or the scroller ignores the
/// container region, it adds the occupied depth less *P* whatever its sign, so a negative inset
/// inside the root reaches the scroller, a scroller under another takes none of the band that one
/// took, and an ignored region cancels *P*. On an edge a native scroll view's own layout consumes
/// (`BandConsumer`), it adds the occupied depth less what that layout clears, less *P*. Each of
/// Exact's scrollers is written through it from the kernel's terms (`NodeView.writeTerms`).
package struct ScrollInsetsIOS: Equatable {
    package var content: UIEdgeInsets
    package var verticalIndicator: UIEdgeInsets
    package var horizontalIndicator: UIEdgeInsets

    /// Write D14's insets to `scroll`, a scroller of the owner whose view is `owner`, the view of
    /// the nearest controller above it: its policy, then, reading the band and the adjustment UIKit
    /// gives under it, its content inset and its indicator insets, each skipped within half a
    /// device pixel. It keeps CSS `scrollTop` and `scrollLeft` as they were before the writes, or
    /// the end of a list that keeps its end and rested there (`ScrollView.restsAtEnd`), on the pixel
    /// grid, and clamped to the new range unless the scroll view is moving itself, and records the
    /// insets it kept the offset under (`ScrollView.kept(under:)`). Exact's reactions to the insets
    /// run once the writes end (`SafeAreaSteps`). Out of a window, or out of `owner`, the band is
    /// unavailable (D9) and nothing is written; `ScrollView` writes it again when it enters one.
    ///
    /// `title` measures the inline bar for a scroller UIKit collapses a large title with, when Exact sets its indicators. A
    /// scroll view the writer has written keeps its inputs, so a padding mask's change writes it again
    /// (`ScrollView.paddingInset`). It writes them again in the owner view `ownerNow` then answers, where one is
    /// given, since a scroller's owner can change with its terms kept, as an arranged pane's does when it moves
    /// between its route's view and its holder; else in `owner`.
    @discardableResult
    package static func write(_ scroll: UIScrollView, in owner: UIView, terms: Terms, rows: Rows,
                              held: [CGFloat] = [0, 0, 0, 0], consumed lent: [CGFloat]? = nil, lentBaseline: Baseline? = nil,
                              title: (() -> CGFloat?)? = nil,
                              ownerNow: (() -> UIView?)? = nil, fromLayout: Bool = false) -> Bool {
        guard let window = scroll.window, scroll.isDescendant(of: owner) else { return false }
        let view = scroll as? ScrollView
        let apply: (Bool) -> Bool = { [weak scroll, weak owner] fromLayout in
            guard let scroll, let owner = ownerNow.map({ $0() }) ?? owner else { return false }
            return write(scroll, in: owner, terms: terms, rows: rows, held: held, consumed: lent, lentBaseline: lentBaseline, title: title,
                         ownerNow: ownerNow, fromLayout: fromLayout)
        }
        (scroll as? any SafeIndicators)?.rewrite = { _ = apply(true) }
        (scroll as? any SafeIndicators)?.clearPendingRewrite()
        view?.rewriteApplied = { apply(false) }
        // Against the scroll view's own frame, which may lie at its node's padding box; `apply` projects again as it writes
        let terms = view.map { terms.atPaddingBox($0.portInset) } ?? terms
        // Workaround (`SmoothScrollRetargetIOS.swift`): mark layout-pass rewrites so shifts defer to the next run-loop turn.
        SmoothScrollRetarget.withLayoutRewrite(fromLayout) {
        SafeAreaSteps.stepping {
            writing += 1; defer { writing -= 1 }
            // The list whose port a write moves: one whose own scroll view this is
            let collectionNode = view.flatMap { $0.ownNode($0.scrollingNode) }
            let scrollNode = collectionNode ?? (scroll as? any GroupedScroller)?.scrollingNode
            var mark = collectionNode.flatMap { $0.presenter?.collections.portMark($0.id) }
            defer { if let collectionNode, let mark { collectionNode.presenter?.collections.portMoved(collectionNode.id, since: mark) } }
            let beforeOffset = scroll.contentOffset
            let before = scroll.adjustedContentInset, free = scroll.activeScrollAxes(under: before)
            let reversedX = (view?.contentShift.x ?? 0) > 0 && scroll.bounds.width > 0 && scroll.contentSize.width > 0
            let top = beforeOffset.y + before.top
            let left = reversedX ? beforeOffset.x - max(-before.left, scroll.contentSize.width + before.right - scroll.bounds.width) : beforeOffset.x + before.left
            // A list that keeps its end and is there keeps it; the rest keep CSS `scrollTop` and `scrollLeft`
            let atEnd = view.flatMap { !free.y && $0.restsAtEnd ? $0 : nil }
            // The first write claims the scroll view and keeps what it held, which `release` gives back: its insets and
            // both policies
            if let own = scroll as? any SafeIndicators, !own.writtenWhole {
                own.writtenWhole = true
                own.baseline = Baseline(of: scroll)
            }
            let behaviorChanged = scroll.contentInsetAdjustmentBehavior != rows.adjustment
            if behaviorChanged { scroll.contentInsetAdjustmentBehavior = rows.adjustment }
            let adjusted = scroll.adjustedContentInset, inset = scroll.contentInset
            #if os(iOS)
            let hasRefresh = scroll.refreshControl != nil
            let refreshing = scroll.refreshControl?.isRefreshing == true
            #else
            let hasRefresh = false
            let refreshing = false
            #endif
            // UIKit's `UIRefreshControl` holds its spinner room either in `contentInset.top` while
            // actively refreshing or in the system adjustment above UIKit's safe-area adjustment
            // across refresh and its async collapse animation; preserve that room out of `platform`
            // and on top of the non-refresh baseline so D14's writer neither cancels nor double-counts
            // it, while unwinding `contentInset.top` cleanly once `endRefreshing()` completes.
            let writtenTop = (scroll as? any SafeIndicators)?.written?.content.top
            let refreshContent: CGFloat = refreshing ? writtenTop.map { max(0, inset.top - $0) } ?? 0 : 0
            let rawPlatformTop = adjusted.top - inset.top
            let adjustsTop: Bool = switch rows.adjustment {
            case .never: false
            case .always: true
            case .scrollableAxes: scroll.alwaysBounceVertical || scroll.contentSize.height > scroll.bounds.height
            case .automatic:
                scroll.alwaysBounceVertical || scroll.contentSize.height > scroll.bounds.height
                    || (ViewPresentation.controller(for: scroll, layout: true).map { $0.navigationController != nil || $0.tabBarController != nil } ?? false)
            @unknown default: true
            }
            let safeAdjTop = adjustsTop ? scroll.safeAreaInsets.top : 0
            let refreshPlatform: CGFloat = hasRefresh ? max(0, rawPlatformTop - safeAdjTop) : 0
            let platform = edges(UIEdgeInsets(top: rawPlatformTop - refreshPlatform, left: adjusted.left - inset.left,
                                              bottom: adjusted.bottom - inset.bottom, right: adjusted.right - inset.right))
            // The device's own band is the window's safe area over the scroller; the indicators keep inside a padding edge
            // that masks the scroll view (`ScrollView.clip(toPaddingEdge:inset:)`)
            let mask = view.map { edges($0.paddingInset) } ?? [0, 0, 0, 0]
            let half = 0.5 / max(scroll.traitCollection.displayScale, 1)
            // A paired search's owner gives its ordinary band (LLP 1123, "Paired search"); where UIKit's band holds more,
            // the keys or the search field, the writer takes D14's signed branch, so what UIKit supplies counts once
            let raw = band(of: scroll, in: owner)
            let given = owner.ordinaryBand.map { band(of: scroll, in: owner, insets: $0) } ?? raw
            // Tell a native band consumer the resolved side clearance it may take, then read what its layout clears
            if let view {
                let eligible = lent == nil && view.acceptsCrossAxisX(terms: terms)
                let containers = eligible ? terms.container(band: given) : [0, 0, 0, 0]
                view.setCrossAxis(eligible, left: containers[3], right: containers[1], batched: false)
            } else if lent == nil, let consumer = scroll as? BandConsumer {
                let containers = terms.container(band: given)
                consumer.allow(left: max(0, containers[3]), right: max(0, containers[1]))
            }
            // What a lent scroll view's own layout cleared (`LentScrollIOS`), or a cross-passing/native list's
            let consumed = lent ?? scroll.layoutConsumedBand ?? [0, 0, 0, 0]
            var held = held
            if refreshContent > 0 { held[0] += refreshContent }
            if let view, view is Viewport || view.scrollingNode == nil, view.implicitRevealRoom != 0 {
                held[2] += view.implicitRevealRoom
            }
            let writesIndicators = needsIndicatorInsets(terms: terms, rows: rows, mask: mask, half: half)
            let device = writesIndicators ? band(of: scroll, in: window) : [0, 0, 0, 0]
            let indicatorBand = writesIndicators ? visibleIndicatorBand(given, device: device, owner: owner, window: window, half: half) : nil
            let next = insets(terms: terms, rows: rows, held: held, band: given, platform: platform, consumed: consumed,
                              device: device, title: writesIndicators ? title?() : nil, mask: mask, writesIndicators: writesIndicators,
                              indicatorBand: indicatorBand,
                              signed: (0..<4).map { given[$0] < raw[$0] - half })
            let insetChanged = !near(inset, next.content, half)
            if insetChanged { scroll.contentInset = next.content }
            let automatic = !writesIndicators && (lentBaseline?.indicatorsAdjust ?? true)
            let vertical = writesIndicators ? next.verticalIndicator : lentBaseline?.verticalIndicator ?? .zero
            let horizontal = writesIndicators ? next.horizontalIndicator : lentBaseline?.horizontalIndicator ?? .zero
            if !automatic && scroll.automaticallyAdjustsScrollIndicatorInsets {
                scroll.automaticallyAdjustsScrollIndicatorInsets = false
            }
            let matches = { (current: UIEdgeInsets, expected: UIEdgeInsets) in
                writesIndicators ? near(current, expected, half) : current == expected
            }
            if !matches(scroll.verticalScrollIndicatorInsets, vertical) { scroll.verticalScrollIndicatorInsets = vertical }
            if !matches(scroll.horizontalScrollIndicatorInsets, horizontal) { scroll.horizontalScrollIndicatorInsets = horizontal }
            if automatic && !scroll.automaticallyAdjustsScrollIndicatorInsets {
                scroll.automaticallyAdjustsScrollIndicatorInsets = true
            }
            // Refit the content against the newly written insets before clamping the kept offset.
            if let view, let node = collectionNode { view.refitContentSize(for: node) }
            // The kept position lands clamped to the range the insets give, as CSS keeps a scroll position in its range,
            // on each axis a scroll under way does not hold; a refresh or a scroll to the top holds the vertical one
            // until the insets move
            let now = scroll.adjustedContentInset
            let insetsMoved = behaviorChanged || insetChanged || !near(before, now, half) || atEnd != nil
            let keep = (x: free.x, y: free.y || (!insetsMoved && scroll.holdsVerticalOffset(for: scrollNode)))
            let desiredX = reversedX ? max(-now.left, scroll.contentSize.width + now.right - scroll.bounds.width) + left : left - now.left
            let desired = CGPoint(x: desiredX, y: atEnd?.heldEnd(under: now) ?? top - now.top)
            let target = offsetForAxes(desired, in: scroll, keeping: beforeOffset, free: keep, clamped: true)
            if insetsMoved || !PixelGrid.same(scroll.contentOffset, target, in: scroll) {
                // Close the port mark at the unclamped offset before writing `contentOffset` so clamping does not shift `batchStart`
                if let collectionNode, let m = mark {
                    mark = nil
                    let unclamped = offsetForAxes(desired, in: scroll, keeping: beforeOffset, free: keep, clamped: false)
                    collectionNode.presenter?.collections.portMoved(collectionNode.id, since: m, at: unclamped)
                }
                if !PixelGrid.same(scroll.contentOffset, target, in: scroll) { ScrollView.writingOffset { scroll.contentOffset = target } }
            }
            view?.kept(under: scroll.adjustedContentInset)
            if let own = scroll as? any SafeIndicators, own.writtenWhole {
                var saved = Baseline(of: scroll)
                if refreshContent > 0 { saved.content.top -= refreshContent }
                own.written = saved
            }
            // Workaround (`SmoothScrollRetargetIOS.swift`): resume a retarget shift deferred while a D14 rewrite was pending.
            SmoothScrollRetarget.rewriteSettled(on: scroll)
        }
        }
        // Measure again each time UIKit places the owner anew in a transition its controller is in: as the animation
        // begins (at once if it has), as a finger lets the transition go, and as it ends. Exact's content and custom
        // indicator insets use bands projected into the moving scroll view. A later write in the same transition queues
        // nothing more, since each rewrite runs `rewrite`, which holds the last write's inputs.
        if let own = scroll as? any SafeIndicators, let transition = ViewPresentation.controller(for: owner, layout: true)?.transitionCoordinator,
           remeasured.object(forKey: scroll) !== transition as AnyObject {
            remeasured.setObject(transition as AnyObject, forKey: scroll)
            let remeasure: (any UIViewControllerTransitionCoordinatorContext) -> Void = { [weak own] _ in own?.scheduleRewrite() }
            transition.animate(alongsideTransition: remeasure, completion: remeasure)
            transition.notifyWhenInteractionChanges(remeasure)
        }
        return true
    }

    /// Choose from Exact's inputs so an intermediate frame during a native transition cannot change who owns the tracks.
    private static func needsIndicatorInsets(terms: Terms, rows: Rows, mask: [CGFloat], half: CGFloat) -> Bool {
        if !rows.indicatorsFollow || rows.verticalIndicator.contains(where: { $0 != 0 })
            || rows.horizontalIndicator.contains(where: { $0 != 0 }) || mask.contains(where: { $0 > 0 })
            || terms.keyboard.contains(where: { $0 > 0 }) { return true }
        return (0..<4).contains { e in
            terms.container[e] && ((terms.bandExtra[e] ?? 0) > half || (terms.reserved[e] ?? 0) > half
                                  || (terms.carried[e] ?? 0) > half)
        }
    }

    private static func visibleIndicatorBand(_ band: [CGFloat], device: [CGFloat], owner: UIView,
                                             window: UIWindow, half: CGFloat) -> [CGFloat]? {
        let frame = owner.convert(owner.bounds, to: window)
        // On a Duo fold UIKit can report the old owner's 172-point side band before resizing the owner to the cover
        // screen. Use the current display's band for that overhanging side until the owner fits the window.
        guard frame.width > window.bounds.width + half else { return nil }
        var visible = band
        if frame.maxX > window.bounds.maxX + half { visible[1] = min(band[1], device[1]) }
        if frame.minX < window.bounds.minX - half { visible[3] = min(band[3], device[3]) }
        return visible
    }

    /// Keeps what UIKit adds to the insets of a scroll view the writer holds, as a move of its frame takes it into a
    /// safe-area band or out of one (`NodeView.syncScrollPort`), from moving its content: the content inset takes the
    /// change back from `adjusted`, the insets as they were, until the writer's next write measures the band anew.
    /// Where the terms take the band, that write gives it back. The writer's record moves by the same change, so the
    /// refresh room UIKit holds in `contentInset.top` above it stays measurable by that write.
    static func holdAdjusted(_ scroll: UIScrollView, at adjusted: UIEdgeInsets) {
        guard let own = scroll as? any SafeIndicators, own.writtenWhole, scroll.adjustedContentInset != adjusted else { return }
        writing += 1; defer { writing -= 1 }
        let change = scroll.adjustedContentInset.less(adjusted)
        scroll.contentInset = scroll.contentInset.less(change)
        if let content = own.written?.content { own.written?.content = content.less(change) }
    }

    /// Gives a scroll view the writer holds back as its first write found it, once the kernel withdraws its terms (LLP
    /// 1123 D14): its content and indicator insets and both adjustment policies (`Baseline`), CSS `scrollTop` and
    /// `scrollLeft` kept, on the pixel grid and clamped unless it is moving itself. The host's other writers may write
    /// it again, and the writer claims it anew with the next terms. A scroll view the writer does not hold is left alone.
    package static func release(_ scroll: UIScrollView) {
        guard let own = scroll as? any SafeIndicators, own.writtenWhole else { return }
        let base = own.baseline ?? Baseline()
        own.rewrite = nil
        own.baseline = nil
        own.written = nil
        own.clearPendingRewrite()
        if let view = scroll as? ScrollView {
            view.rewriteApplied = nil
            view.implicitRevealRoom = 0
        }
        SafeAreaSteps.stepping {
            writing += 1; defer { writing -= 1 }
            let collectionNode = (scroll as? ScrollView).flatMap { $0.ownNode($0.scrollingNode) }
            var mark = collectionNode.flatMap { $0.presenter?.collections.portMark($0.id) }
            defer { if let collectionNode, let mark { collectionNode.presenter?.collections.portMoved(collectionNode.id, since: mark) } }
            let beforeOffset = scroll.contentOffset
            let before = scroll.adjustedContentInset, free = scroll.activeScrollAxes(under: before)
            let reversedX = ((scroll as? ScrollView)?.contentShift.x ?? 0) > 0 && scroll.bounds.width > 0 && scroll.contentSize.width > 0
            let top = beforeOffset.y + before.top
            let left = reversedX ? beforeOffset.x - max(-before.left, scroll.contentSize.width + before.right - scroll.bounds.width) : beforeOffset.x + before.left
            scroll.contentInset = base.content
            scroll.verticalScrollIndicatorInsets = base.verticalIndicator
            scroll.horizontalScrollIndicatorInsets = base.horizontalIndicator
            scroll.contentInsetAdjustmentBehavior = base.adjustment
            scroll.automaticallyAdjustsScrollIndicatorInsets = base.indicatorsAdjust
            own.writtenWhole = false
            if let view = scroll as? ScrollView {
                view.setCrossAxis(false, left: 0, right: 0, batched: false)
                if let node = collectionNode { view.refitContentSize(for: node) }
            } else { (scroll as? BandConsumer)?.allow(left: 0, right: 0) }
            let now = scroll.adjustedContentInset
            let desiredX = reversedX ? max(-now.left, scroll.contentSize.width + now.right - scroll.bounds.width) + left : left - now.left
            let desired = CGPoint(x: desiredX, y: top - now.top)
            let unclamped = offsetForAxes(desired, in: scroll, keeping: beforeOffset, free: free, clamped: false)
            let target = offsetForAxes(desired, in: scroll, keeping: beforeOffset, free: free, clamped: true)
            if let collectionNode, let m = mark { mark = nil; collectionNode.presenter?.collections.portMoved(collectionNode.id, since: m, at: unclamped) }
            if !PixelGrid.same(scroll.contentOffset, target, in: scroll) { ScrollView.writingOffset { scroll.contentOffset = target } }
            (scroll as? ScrollView)?.kept(under: scroll.adjustedContentInset)
        }
    }

    static func offsetForAxes(_ desired: CGPoint, in scroll: UIScrollView, keeping before: CGPoint,
                              free: (x: Bool, y: Bool), clamped: Bool) -> CGPoint {
        guard !free.x || !free.y else { return before }
        let aligned = PixelGrid.offset(desired, in: scroll, clamped: clamped)
        return CGPoint(x: free.x ? before.x : aligned.x, y: free.y ? before.y : aligned.y)
    }

    /// What a scroll view held as the writer claimed it, which `release` gives back.
    package struct Baseline: Equatable {
        package var content = UIEdgeInsets.zero
        package var verticalIndicator = UIEdgeInsets.zero
        package var horizontalIndicator = UIEdgeInsets.zero
        package var adjustment: UIScrollView.ContentInsetAdjustmentBehavior = .never
        package var indicatorsAdjust = true

        package init() {}

        init(of scroll: UIScrollView) {
            content = scroll.contentInset
            verticalIndicator = scroll.verticalScrollIndicatorInsets
            horizontalIndicator = scroll.horizontalScrollIndicatorInsets
            adjustment = scroll.contentInsetAdjustmentBehavior
            indicatorsAdjust = scroll.automaticallyAdjustsScrollIndicatorInsets
        }
    }

    /// D14's insets from the terms, the rows and the held terms, with the scroller's native `band`,
    /// UIKit's adjustment `platform` (`adjustedContentInset − contentInset`), the depth a native
    /// list's layout clears itself, `consumed` (`BandConsumer`), the device's own band over the
    /// scroller, `device` (the window's safe area), a large title's inline depth, `title`, and a
    /// padding mask's depth, `mask`, each top right bottom left. `signed` names the edges where
    /// UIKit's adjustment holds what the policy excludes, which take the signed branch.
    package static func insets(terms: Terms, rows: Rows, held: [CGFloat] = [0, 0, 0, 0], band: [CGFloat],
                               platform: [CGFloat], consumed: [CGFloat] = [0, 0, 0, 0], device: [CGFloat] = [0, 0, 0, 0],
                               title: CGFloat? = nil, mask: [CGFloat] = [0, 0, 0, 0], writesIndicators: Bool = true,
                               indicatorBand: [CGFloat]? = nil,
                               signed: [Bool] = [false, false, false, false]) -> ScrollInsetsIOS {
        var content = [CGFloat](repeating: 0, count: 4)
        let containers = terms.container(band: band)
        for e in 0..<4 {
            let reaches = terms.bandReaches[e]
            let occupied = max(containers[e], terms.keyboard[e], 0)
            // What the layout clears of an observed region is not the writer's, and UIKit's adjustment over it is
            // cancelled, unclamped; an inset cannot undo what it clears of an ignored one, which it is to clear none of,
            // nor what it clears past a shallower reservation, which it is to clear no more than
            let past = occupied - (terms.container[e] ? min(occupied, consumed[e]) : 0) - platform[e]
            let clamped = terms.container[e] && terms.reserved[e] == nil && terms.carried[e] == nil && reaches && consumed[e] == 0 && !signed[e]
            content[e] = rows.authored[e] + held[e] + (clamped ? max(0, past) : past)
        }
        if !writesIndicators {
            return ScrollInsetsIOS(content: edgeInsets(content), verticalIndicator: .zero, horizontalIndicator: .zero)
        }
        // D14's indicators, written whole with UIKit's adjustment off. A large title's part of the top edge is its inline
        // bar's depth where Exact reserves nothing there or stacks additively onto the live band (`bandExtra`), every
        // other obstruction keeping its whole depth
        let indicatorContainers = indicatorBand.map { terms.container(band: $0) } ?? containers
        var covered = (0..<4).map { max(indicatorContainers[$0], terms.keyboard[$0], 0) }
        if let title {
            if let extra = terms.bandExtra[0], terms.container[0] {
                covered[0] = max(min((indicatorBand ?? band)[0], title) + extra, terms.keyboard[0], 0)
            } else if terms.reserved[0] == nil {
                covered[0] = max(min(indicatorContainers[0], title), terms.keyboard[0], 0)
            }
        }
        let indicator = { (authored: [CGFloat]) in
            (0..<4).map { e -> CGFloat in
                guard rows.indicatorsFollow else { return authored[e] }
                // The whole occupied depth where anything beyond the device's own band covers the content; over that band
                // alone, none, or the band under a positive authored term, as UIKit's adjustment gives a write
                let beyond = covered[e] > device[e] + within
                let sum = (beyond ? covered[e] : authored[e] > 0 ? device[e] : 0) + authored[e]
                // A padding mask's room is a floor: the track stays inside the mask
                return mask[e] > 0 ? max(sum, mask[e]) : sum
            }
        }
        return ScrollInsetsIOS(content: edgeInsets(content), verticalIndicator: edgeInsets(indicator(rows.verticalIndicator)),
                               horizontalIndicator: edgeInsets(indicator(rows.horizontalIndicator)))
    }

    /// D14's native `band` for `scroll`, top right bottom left, in the scroller's own coordinates,
    /// where its insets are written: its bounds' overlap with the unsafe area of its owner's view, as
    /// UIKit gives that view or as `insets` give it (`UIView.ordinaryBand`), at most that area's
    /// depth on each edge however small the scroller (D9), so a scroller scaled under its owner
    /// takes the band at its own scale. A scroll view's own `safeAreaInsets` do not serve: UIKit
    /// gives a view none of the band past its superview's box, so a scroll view that reach outsets
    /// reads less than it overlaps (LLP 1123, the evidence row "Outset scroll view"). It reads the
    /// overlap at the current offsets of the scroll views above, and it holds Exact's own writes to
    /// the owner's controller, which D11's writers are to take out.
    package static func band(of scroll: UIView, in owner: UIView, insets: UIEdgeInsets? = nil, rect: CGRect? = nil) -> [CGFloat] {
        let resolved: UIEdgeInsets
        if let insets {
            resolved = insets
        } else if let controller = ViewPresentation.controller(for: owner, layout: true),
                  controller.viewIfLoaded === owner,
                  let ledger = ContributionsIOS.existing(on: controller), !ledger.entries.isEmpty {
            let raw = owner.safeAreaInsets
            let effect = ledger.entries.map(\.effect).reduce(UIEdgeInsets.zero) {
                UIEdgeInsets(top: $0.top + $1.top, left: $0.left + $1.left, bottom: $0.bottom + $1.bottom, right: $0.right + $1.right)
            }
            resolved = UIEdgeInsets(
                top: max(0, raw.top - effect.top), left: max(0, raw.left - effect.left),
                bottom: max(0, raw.bottom - effect.bottom), right: max(0, raw.right - effect.right)
            )
        } else {
            resolved = owner.safeAreaInsets
        }
        let whole = scroll.convert(owner.bounds, from: owner), frame = rect ?? scroll.bounds
        let safe = scroll.convert(owner.bounds.inset(by: resolved), from: owner)
        let depth = { (value: CGFloat, most: CGFloat) in min(max(0, value), max(0, most)) }
        return [depth(safe.minY - frame.minY, safe.minY - whole.minY), depth(frame.maxX - safe.maxX, whole.maxX - safe.maxX),
                depth(frame.maxY - safe.maxY, whole.maxY - safe.maxY), depth(safe.minX - frame.minX, safe.minX - whole.minX)]
    }

    /// The kernel's terms for one scroller, shared with AppKit's writer.
    package typealias Terms = ScrollTerms

    /// How many writes are under way, which the claim's report leaves out (`claimed`).
    nonisolated(unsafe) static var writing = 0
    /// The transition in which `write` has queued each scroll view's rewrites, both held weakly.
    nonisolated(unsafe) private static let remeasured = NSMapTable<UIScrollView, AnyObject>.weakToWeakObjects()
    #if EXACT_INSPECT
    /// The writes to a property D14's writer holds that another setter made (`UIScrollView.writerHolds`), each its
    /// property's name, which a development build keeps for tests and logs to the session's log.
    nonisolated(unsafe) package static var foreignWrites: [String] = []
    #endif

    /// Reports a change to the held `property` of `scroll`, the scroll view of `node`, made outside the writer, in a
    /// development build; a refresh control's room is UIKit's. Exact's scroll views call it from their setters.
    package static func claimed(_ scroll: some SafeIndicators, of node: NodeView?, _ property: String, _ changed: Bool) {
        #if EXACT_INSPECT
        guard changed, scroll.writtenWhole, writing == 0 else { return }
        #if os(iOS)
        if scroll.refreshControl?.isRefreshing == true { return }
        #endif
        foreignWrites.append(property)
        node?.presenter?.session?.log("\(property) of a scroll view D14's writer holds was written by another setter")
        #endif
    }

    /// What an author wrote on the scroller (D14's rows), each length top right bottom left.
    package struct Rows: Equatable {
        package var authored: [CGFloat] = [0, 0, 0, 0]
        package var verticalIndicator: [CGFloat] = [0, 0, 0, 0]
        package var horizontalIndicator: [CGFloat] = [0, 0, 0, 0]
        package var adjustment: UIScrollView.ContentInsetAdjustmentBehavior = .automatic
        /// Whether each indicator inset adds the occupied depth (`-exact-scroll-indicator-adjustment: auto`).
        package var indicatorsFollow = true

        package init() {}

        /// The rows as the host's style holds them: lengths in points, `-exact-scroll-inset-adjustment`
        /// and `-exact-scroll-indicator-adjustment` by their words; an unset row is its initial value.
        package init(style: NodeStyle) {
            let lengths = { (row: String) in ["top", "right", "bottom", "left"].map { style["\(row)_\($0)"]?.length(basis: 0) ?? 0 } }
            authored = lengths("scroll_content_inset")
            verticalIndicator = lengths("scroll_vertical_indicator_insets")
            horizontalIndicator = lengths("scroll_horizontal_indicator_insets")
            adjustment = switch style["scroll_inset_adjustment"]?.string {
            case "scrollable-axes": .scrollableAxes
            case "always": .always
            case "never": .never
            default: .automatic
            }
            indicatorsFollow = style["scroll_indicator_adjustment"]?.string != "none"
        }
    }

    /// Drives an implicit host viewport (`Presenter.viewport`, `RouteController.contentViewport`)
    /// through D14's writer for its visual-viewport keyboard inset (`amount`). Unclaimed at rest
    /// while `amount == 0` and no reveal room is held (releasing any prior claim so UIKit restores
    /// its default `automaticallyAdjustsScrollIndicatorInsets` at rest). While claimed, top and
    /// side indicators keep clearance beyond the device band without adding container clearance to
    /// `contentInset`.
    @discardableResult
    package static func writeImplicitKeyboard(_ scroll: UIScrollView, in owner: UIView, amount: CGFloat) -> Bool {
        let clamped = max(0, amount)
        let reveal = (scroll as? ScrollView)?.implicitRevealRoom ?? 0
        guard clamped > 0 || reveal > 0 else {
            if (scroll as? any SafeIndicators)?.writtenWhole == true { release(scroll) }
            return false
        }
        guard let window = scroll.window, scroll.isDescendant(of: owner) else { return false }
        var rows = Rows()
        rows.adjustment = .never
        if clamped > 0 {
            let safe = band(of: scroll, in: owner)
            let device = band(of: scroll, in: window)
            for e in [0, 1, 3] where safe[e] > device[e] + within {
                let extra = safe[e] - device[e]
                rows.verticalIndicator[e] = extra
                rows.horizontalIndicator[e] = extra
            }
        }
        let terms = Terms(reach: [0, 0, 0, 0], reserved: [nil, nil, nil, nil],
                          keyboard: [0, 0, clamped, 0], bandReaches: [false, false, false, false],
                          container: [false, false, false, false])
        let wrote = write(scroll, in: owner, terms: terms, rows: rows)
        if wrote {
            let apply: () -> Bool = { [weak scroll, weak owner] in
                guard let scroll, let owner else { return false }
                return writeImplicitKeyboard(scroll, in: owner, amount: clamped)
            }
            (scroll as? any SafeIndicators)?.rewrite = { _ = apply() }
            (scroll as? ScrollView)?.rewriteApplied = apply
        }
        return wrote
    }

    /// The depth of the inline bar of `navigation`'s bar, projected into `scroll`'s frame, when
    /// `item` shows an always-large title in a visible bar whose `prefersLargeTitles` is on. `nil`
    /// otherwise and on tvOS, which has no large titles.
    package static func inlineTitleDepth(for scroll: UIScrollView, in navigation: UINavigationController?,
                                         item: UINavigationItem) -> CGFloat? {
        #if os(iOS)
        guard let window = scroll.window, item.largeTitleDisplayMode == .always,
              let navigation, !navigation.isNavigationBarHidden,
              navigation.navigationBar.prefersLargeTitles else { return nil }
        let bar = navigation.navigationBar
        guard bar.window === window else { return nil }
        let bottom = bar.convert(bar.bounds, to: window).minY + InlineBar.height(beside: bar)
        return max(0, bottom - scroll.convert(scroll.bounds, to: window).minY)
        #else
        return nil
        #endif
    }
    /// How far an occupied depth may pass the device's band and still be the band alone: under half a pixel at 2x.
    private static let within: CGFloat = 0.25

    private static func near(_ first: UIEdgeInsets, _ second: UIEdgeInsets, _ within: CGFloat) -> Bool {
        abs(first.top - second.top) < within && abs(first.left - second.left) < within
            && abs(first.bottom - second.bottom) < within && abs(first.right - second.right) < within
    }

    /// `insets` top right bottom left, the kernel's order.
    static func edges(_ insets: UIEdgeInsets) -> [CGFloat] { [insets.top, insets.right, insets.bottom, insets.left] }

    /// `edges`, top right bottom left, as UIKit's insets.
    static func edgeInsets(_ edges: [CGFloat]) -> UIEdgeInsets {
        UIEdgeInsets(top: edges[0], left: edges[3], bottom: edges[2], right: edges[1])
    }
}

extension UIScrollView {
    /// Whether D14's writer holds the scroll view: from its first write (`SafeIndicators.writtenWhole`) the writer alone
    /// writes its content and indicator insets and both adjustment policies, and the host's other writers leave it
    /// (LLP 1123, the insets model's writer). A development build reports any other write to them (`ScrollView`).
    /// The writer holds a box's scroll view, or a grouped list's collection, from its creation and after it lets it
    /// go, so that no other writer changes what the writer's claim finds or gives back; the document's viewport only
    /// from its first write.
    package var writerHolds: Bool {
        guard let own = self as? any SafeIndicators else { return false }
        return own.writtenWhole || boxScroller
    }

    /// Whether it is a box's scroll view or a grouped list's collection in a live session.
    private var boxScroller: Bool {
        let node = self is Viewport ? nil : (self as? ScrollView)?.scrollingNode ?? (self as? any GroupedScroller)?.scrollingNode
        return node?.presenter?.session != nil
    }

    /// Adjusted content insets excluding content-only reveal room on a host-owned scroll view
    /// (`ScrollView.implicitRevealRoom`), matching `NodeView.scrollPortInsets` for alignment ports.
    package var implicitPortInsets: UIEdgeInsets {
        var inset = adjustedContentInset
        if let room = (self as? ScrollView)?.implicitRevealRoom, room != 0 { inset.bottom -= room }
        return inset
    }

    /// Axes UIKit is driving itself: `(false, false)` at rest, `(true, true)` while zooming, else allowed axes with range, bounce, or refresh.
    package func activeScrollAxes(under inset: UIEdgeInsets) -> (x: Bool, y: Bool) {
        guard scrollsItself else { return (false, false) }
        if isZooming || isZoomBouncing || { if #available(iOS 17.4, tvOS 17.4, *) { isZoomAnimating } else { false } }() { return (true, true) }
        let canX = allowsHorizontalScroll && (alwaysBounceHorizontal || contentSize.width + inset.left + inset.right > bounds.width + 0.5)
        #if os(iOS)
        let hasRefresh = refreshControl != nil
        #else
        let hasRefresh = false
        #endif
        return (canX, allowsVerticalScroll && (alwaysBounceVertical || contentSize.height + inset.top + inset.bottom > bounds.height + 0.5 || hasRefresh))
    }

    /// Whether pull-to-refresh or an active scroll-to-top / held-size sequence owns `contentOffset.y`.
    package func holdsVerticalOffset(for node: NodeView?) -> Bool {
        #if os(iOS)
        if refreshControl?.isRefreshing == true { return true }
        #endif
        return node.map { $0.toTopBegan != nil || $0.heldSize != nil } ?? false
    }
}

#if os(iOS) || os(tvOS)
extension NodeView {
    /// State captured before `OwnerBlocks.writeScrollers()` settles reaches and ancestor cover in
    /// one bottom-up pass (`prepareTermsReach` → `syncCovers` → `finishTerms`).
    struct PreparedTerms {
        let sv: UIScrollView
        let oldReach: UIEdgeInsets
        let sizeBefore: CGSize
        let consumedBefore: [CGFloat]?
        let beforeOffset: CGPoint
        let beforeScreenOrigin: CGPoint?
        let top: CGFloat
        let left: CGFloat
        let free: (x: Bool, y: Bool)
        let portMark: ListPortMark?
    }

    /// Screen-space origin of `sv`'s content in its window at its offset, used to compensate `contentOffset`
    /// only by an actual screen shift of the content during an active drag/deceleration. A scroll view moved to its
    /// node's padding box moves its content back by as much (`ScrollView.portInset`), so that move is none.
    static func scrollScreenOrigin(_ sv: UIScrollView) -> CGPoint? {
        guard let window = sv.window, let superview = sv.superview else { return nil }
        let port = (sv as? ScrollView)?.portInset ?? .zero
        return superview.convert(CGPoint(x: sv.frame.minX - port.left, y: sv.frame.minY - port.top), to: window)
    }

    /// Places `sv` at `scrollFrame` and fits its corners/content without writing `contentOffset` yet.
    func placePreparedScroll(_ state: PreparedTerms) {
        let sv = state.sv
        guard state.oldReach != reach || sv.frame != scrollFrame else { return }
        moveOrPlace {
            let place = {
                self.placeScrollFrame(sv, self.scrollFrame)
                self.syncScrollCorner()
                self.fitScroll()
            }
            if let own = sv as? any SafeIndicators { own.suppressingRewrite(place) } else { place() }
        }
    }

    /// Restores `sv`'s visible position after `sv.frame` and UIKit's `safeAreaInsets` stand: at rest
    /// by CSS `scrollTop`/`scrollLeft`, and during an active drag/deceleration by shifting
    /// `beforeOffset` only by any actual screen-origin change of `sv`'s scrollport. Runs `beforeWrite`
    /// with the unclamped target before writing `contentOffset`.
    func restoreScrollOffset(_ sv: UIScrollView, top: CGFloat, left: CGFloat,
                             beforeOffset: CGPoint, beforeScreenOrigin: CGPoint?, free: (x: Bool, y: Bool),
                             beforeWrite: (CGPoint) -> Void = { _ in }) {
        let shift: CGPoint
        if free.x || free.y {
            shift = beforeScreenOrigin.flatMap { before in
                Self.scrollScreenOrigin(sv).map { CGPoint(x: $0.x - before.x, y: $0.y - before.y) }
            } ?? .zero
        } else {
            shift = .zero
        }
        let aligned = (!free.x || !free.y)
            ? PixelGrid.offset(CGPoint(x: left - scrollLeftInset(sv), y: top - scrollTopInset(sv)), in: sv, clamped: false)
            : .zero
        let target = CGPoint(x: free.x ? beforeOffset.x + shift.x : aligned.x,
                             y: free.y ? beforeOffset.y + shift.y : aligned.y)
        beforeWrite(target)
        if !PixelGrid.same(sv.contentOffset, target, in: sv) {
            let previous = sv.contentOffset
            ScrollView.writingOffset { sv.contentOffset = target }
            // Workaround (`SmoothScrollRetargetIOS.swift`): keep the running animation's destination aligned with a screen-origin shift.
            if free.x || free.y { SmoothScrollRetarget.offsetShifted(by: CGPoint(x: target.x - previous.x, y: target.y - previous.y), on: sv) }
        }
    }

    /// Phase 1 of batched terms settlement: records pre-move state and updates `reach` and
    /// `clipsToBounds` without placing `sv.frame` yet, so `OwnerBlocks.syncCovers()` settles every
    /// scroller and ancestor frame once before `placePreparedScroll(_:)` and `finishTerms(_:)` run.
    func prepareTermsReach() -> PreparedTerms? {
        guard let sv = scrollView else { return nil }
        let next = extras?.scrollTerms.map { ScrollInsetsIOS.edgeInsets($0.reach) } ?? .zero
        let reachMoved = reach != next
        let state = PreparedTerms(sv: sv, oldReach: reach, sizeBefore: sv.bounds.size,
                                  consumedBefore: groupedOwner ? (sv as? BandConsumer)?.consumedBand : nil,
                                  beforeOffset: sv.contentOffset,
                                  beforeScreenOrigin: Self.scrollScreenOrigin(sv),
                                  top: sv.contentOffset.y + scrollTopInset(sv),
                                  left: sv.contentOffset.x + scrollLeftInset(sv),
                                  free: sv.activeScrollAxes(under: sv.adjustedContentInset),
                                  portMark: reachMoved ? presenter?.collections.portMark(id) : nil)
        if extras?.scrollTerms != nil, !reachGiven { more.reachGiven = true }
        if reachMoved { more.reach = next }
        seedCrossAxisX(sv, reach: next, batched: true)
        if surface?.clippedSelf != true, clipsToBounds != clipsItself { clipsToBounds = clipsItself }
        return state
    }

    /// Seeds `ScrollView.crossAxisX` and its clearance from the upcoming reached frame, so the content's children are where
    /// they will be before the strips among them measure their safe areas.
    private func seedCrossAxisX(_ sv: UIScrollView, reach nextReach: UIEdgeInsets, batched: Bool) {
        guard let view = sv as? ScrollView else { return }
        guard let terms = extras?.scrollTerms, view.acceptsCrossAxisX(terms: terms) else {
            return view.setCrossAxis(false, left: 0, right: 0, batched: batched)
        }
        guard let owner = termsOwner, sv.window != nil, sv.isDescendant(of: owner) else {
            return view.setCrossAxis(true, left: view.crossClearance.left, right: view.crossClearance.right, batched: batched)
        }
        // The frame the scroll view will have: the box outset by the reach, or at its padding box (`paddingBoxInset`)
        let port = paddingBoxInset(reach: nextReach)
        let projected = (grid.flatMap { place in superview.map { (place, $0) } }).map { place, parent in
            ScrollInsetsIOS.band(of: parent, in: owner, insets: owner.ordinaryBand, rect: unreachedFrameInParent(at: place)
                .inset(by: UIEdgeInsets(top: port.top - nextReach.top, left: port.left - nextReach.left,
                                        bottom: port.bottom - nextReach.bottom, right: port.right - nextReach.right)))
        } ?? ScrollInsetsIOS.band(of: sv, in: owner, insets: owner.ordinaryBand)
        let containers = portTerms(terms, reach: nextReach).container(band: projected)
        view.setCrossAxis(true, left: containers[3], right: containers[1], batched: batched)
    }

    /// Phase 2 of batched terms settlement: restores `sv`'s scroll offset once cover layout and
    /// UIKit safe-area propagation have settled, then writes or releases D14 insets and notifies
    /// grouped lists when size or horizontal clearance changed.
    @discardableResult
    func finishTerms(_ state: PreparedTerms) -> Bool {
        let sv = state.sv
        if state.oldReach != reach {
            moveOrPlace {
                restoreScrollOffset(sv, top: state.top, left: state.left,
                                    beforeOffset: state.beforeOffset, beforeScreenOrigin: state.beforeScreenOrigin, free: state.free) { target in
                    if let mark = state.portMark { presenter?.collections.portMoved(id, since: mark, at: target) }
                }
            }
        } else if let mark = state.portMark { presenter?.collections.portMoved(id, since: mark) }
        return writeTermsInsets(sv, sizeBefore: state.sizeBefore, oldReach: state.oldReach, consumedBefore: state.consumedBefore)
    }

    /// Applies the kernel's terms (`OwnerBlocks.applyReach`) to its scroll view: their reach first, frame and offset
    /// together (`setReach`), or the frame alone where the box moved and the reach did not, and then, once the scroll
    /// view is in its owner's window, D14's writer for its insets, from the terms and its rows, in the view of the
    /// controller that presents it (`ViewPresentation.controller`), the room a native list keeps around its sections, its
    /// padding and footer space (`mountNativeScrollView`), held (LLP 1123 D13, D14). A scroll view that enters a window
    /// later writes its insets then (`didMoveToWindow`). With its terms withdrawn, it reaches nothing and the writer
    /// gives it back as it found it (`ScrollInsetsIOS.release`).
    @discardableResult
    package func writeTerms() -> Bool {
        guard let sv = scrollView else { return false }
        return SafeAreaSteps.stepping {
            let sizeBefore = sv.bounds.size, oldReach = reach
            let consumedBefore = groupedOwner ? (sv as? BandConsumer)?.consumedBand : nil
            seedCrossAxisX(sv, reach: extras?.scrollTerms.map { ScrollInsetsIOS.edgeInsets($0.reach) } ?? .zero, batched: false)
            let place = {
                if let terms = self.extras?.scrollTerms {
                    let next = ScrollInsetsIOS.edgeInsets(terms.reach)
                    if self.reach != next { self.setReach(next, settleGrouped: false) }
                    else { if !self.reachGiven { self.more.reachGiven = true }; self.placeScroll(sv) }
                } else {
                    if self.reach != .zero { self.setReach(.zero, settleGrouped: false) } else { self.placeScroll(sv) }
                }
            }
            if let own = sv as? any SafeIndicators { own.suppressingRewrite(place) } else { place() }
            return writeTermsInsets(sv, sizeBefore: sizeBefore, oldReach: oldReach, consumedBefore: consumedBefore)
        }
    }

    @discardableResult
    private func writeTermsInsets(_ sv: UIScrollView, sizeBefore: CGSize, oldReach: UIEdgeInsets, consumedBefore: [CGFloat]?) -> Bool {
        if presenter?.scrollFitOwed.remove(id) != nil { ScrollEnd.whileClamping { fitScroll() } }
        if let view = sv as? ScrollView, presenter?.collections.owns(id) == true { view.refitContentSize(for: self) }
        func notifyGroupedIfNeeded() {
            guard groupedOwner else { return }
            let changed = abs(sv.bounds.width - sizeBefore.width) > 0.5
                || (sizeBefore.height == 0) != (sv.bounds.height == 0)
                || oldReach.left != reach.left || oldReach.right != reach.right
                || consumedBefore != (sv as? BandConsumer)?.consumedBand
            if changed { presenter?.groupedLists?.geometryChanged(id) }
        }
        guard let terms = extras?.scrollTerms else {
            presenter?.pinnedRoom.forget(sv, node: self)
            ScrollInsetsIOS.release(sv)
            notifyGroupedIfNeeded()
            return false
        }
        guard let owner = termsOwner else {
            notifyGroupedIfNeeded()
            return false
        }
        let room = extras?.nativeScrollContentInsets ?? .zero
        // A keyboard toolbar's term stays out of the content's least height (`scrollFloor`), so short content rises only
        // by what the toolbar covers of it (LLP 1123 D7, `overlays-content`)
        if syncKeyboardFloor() { fitScroll() }
        let wrote = ScrollInsetsIOS.write(sv, in: owner, terms: terms, rows: ScrollInsetsIOS.Rows(style: style),
                                          held: ScrollInsetsIOS.edges(room.adding(UIEdgeInsets(top: 0, left: 0, bottom: extras?.pinnedRoom ?? 0, right: 0))),
                                          title: { [weak self] in self?.inlineTitleDepth }, ownerNow: { [weak self] in self?.termsOwner })
        if wrote { presenter?.navigation.syncScrollOrigin(for: self) }
        notifyGroupedIfNeeded()
        return wrote
    }

    /// The view D14's writer measures the node's scroller in: its nearest controller's, or the surface of a route the
    /// launch holder still holds, which lies there and not in its own view.
    private var termsOwner: UIView? {
        guard let controller = ViewPresentation.controller(for: self, layout: true) else { return nil }
        return (controller as? any RouteSurface)?.surface ?? controller.view
    }

    /// Whether this batch still owes `self` a reach or cover frame write (`OwnerBlocks.writeScrollers`), so a grouped
    /// list defers placing and laying out its collection until frame and reach settle together (LLP 1123 D13).
    package var scrollFrameDeferred: Bool {
        reachOwed || presenter?.owners.isDeferred(id) == true
    }

    /// Whether the batch has yet to write it a reach other than the one it has. Its box can already stand where that
    /// reach was laid out for, so its scroll view waits for the write (`writeTerms`) to place it with both, as one value
    /// (LLP 1123, the insets model's "Frames"): placed by the new box and the old reach, it would take a frame no
    /// layout gave it.
    package var reachOwed: Bool {
        guard let terms = extras?.scrollTerms, presenter?.owners.owes(id) == true else { return false }
        return !reachGiven || ScrollInsetsIOS.edgeInsets(terms.reach) != reach
    }

    /// Writes the terms its node kept to the scroll view it now has, with the batch's other scrollers: a new backend
    /// reaches as the old one did, without new terms, and one that enters a window writes the insets the writer skipped.
    package func writeKeptTerms() {
        if scrollView != nil, extras?.scrollTerms != nil { presenter?.owners.write(id) }
    }

    /// Places its scroll view at its box and reach where a batch's frame op moved the box and left the placement to this
    /// write (`Presenter.frame`), its content fitted to the port; inside an animation UIKit has open, only if the last
    /// frame showed it (`moveOrPlace`).
    private func placeScroll(_ sv: UIScrollView) {
        guard sv.frame != scrollFrame else { return }
        moveOrPlace {
            placeScrollFrame(sv, scrollFrame)
            syncScrollCorner()
            fitScroll()
        }
    }

    /// The depth of the inline bar of the large title its route's navigation bar collapses with it, projected into its
    /// scroll view's frame: D14's title part, which the top indicator takes as UIKit's own track follows the collapsed
    /// title. `nil` unless it is the scroller a shown navigation bar collapses an always-large title with. Also `nil` on
    /// tvOS, which has no large titles.
    var inlineTitleDepth: CGFloat? {
        #if os(iOS)
        guard let sv = scrollView else { return nil }
        let matches: (any RouteSurface) -> Bool = { $0.collapseScroll === self || self.presenter?.owners.edgeScrollers[$0.node.id]?.top == self.id }
        let route: (any RouteSurface)? = (ViewPresentation.controller(for: self, layout: true) as? any RouteSurface)
            .flatMap { matches($0) ? $0 : nil }
            ?? presenter?.navigation.routeSurfaces.values.first(where: matches)
        guard let route else { return nil }
        return ScrollInsetsIOS.inlineTitleDepth(for: sv, in: route.navigationController, item: route.navigationItem)
        #else
        return nil
        #endif
    }
}

#if os(iOS)

/// The height of a navigation bar showing its title inline, in the configuration of a bar that may be showing a large
/// one: what a bar of its own measures at that bar's width, laid hidden in its window with its size classes and
/// content size category. UIKit gives no public height of the collapsed bar while the title is large, and D14 needs it
/// before the first collapse. Out of a window a bar measures UIKit's former 44 points, not the inline bar's (58 on the
/// iPhone Duo and 54 on the iPhone 18 Pro under iOS 27, measured), so the probe goes into the window for the measure,
/// kept weakly for the last window, width, size classes, and content size category.
enum InlineBar {
    private static let probe: UINavigationBar = {
        let bar = UINavigationBar()
        bar.prefersLargeTitles = false
        bar.items = [UINavigationItem(title: "")]
        bar.isHidden = true
        return bar
    }()
    private struct Key: Equatable {
        weak var window: UIWindow?
        var width: CGFloat
        var horizontal: UIUserInterfaceSizeClass
        var vertical: UIUserInterfaceSizeClass
        var category: UIContentSizeCategory
        static func == (lhs: Key, rhs: Key) -> Bool {
            lhs.window != nil && lhs.window === rhs.window && lhs.width == rhs.width
                && lhs.horizontal == rhs.horizontal && lhs.vertical == rhs.vertical && lhs.category == rhs.category
        }
    }
    private static var measured: (key: Key, height: CGFloat)?

    static func height(beside bar: UINavigationBar) -> CGFloat {
        guard let window = bar.window else { return bar.bounds.height }
        let traits = bar.traitCollection
        let key = Key(window: window, width: bar.bounds.width, horizontal: traits.horizontalSizeClass,
                      vertical: traits.verticalSizeClass, category: traits.preferredContentSizeCategory)
        if let measured, measured.key == key { return measured.height }
        probe.traitOverrides.horizontalSizeClass = traits.horizontalSizeClass
        probe.traitOverrides.verticalSizeClass = traits.verticalSizeClass
        probe.traitOverrides.preferredContentSizeCategory = traits.preferredContentSizeCategory
        window.addSubview(probe)
        defer { probe.removeFromSuperview() }
        let height = probe.sizeThatFits(CGSize(width: bar.bounds.width, height: .greatestFiniteMagnitude)).height
        measured = (key, height)
        return height
    }
}
#endif
#endif
extension UIView {
    nonisolated(unsafe) private static var ordinaryBandKey: UInt8 = 0

    /// The band of an owner view whose host sources it apart from UIKit's, which D14's writer reads in place of the
    /// view's safe area: a paired search's results' ordinary band, whose bottom holds neither the keys nor the search
    /// field UIKit counts in their safe area (LLP 1123, "Paired search"). `nil` for every other view.
    package var ordinaryBand: UIEdgeInsets? {
        get { (objc_getAssociatedObject(self, &Self.ordinaryBandKey) as? NSValue)?.uiEdgeInsetsValue }
        set { objc_setAssociatedObject(self, &Self.ordinaryBandKey, newValue.map { NSValue(uiEdgeInsets: $0) }, .OBJC_ASSOCIATION_RETAIN_NONATOMIC) }
    }
}

#endif
