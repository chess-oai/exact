#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

/// Plain UIKit scrollers keep the reader's content still when a box above
/// the port changes size or is inserted, as CSS scroll anchoring does in
/// Chrome (#138 X23d).
final class ScrollAnchoringIOSTests: XCTestCase {
    private var window: UIWindow!

    /// A 200-point scroller: a 48-point header (id 2), then twenty 30-point
    /// rows (ids 10…29), scrolled to `top`.
    private func fixture(top: CGFloat) -> (Presenter, UIScrollView) {
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        var ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["id": "header"], "style": ["height": 48.0]],
        ]
        // A prop keeps each row a view, not a flat leaf (LLP 1068 §6.1).
        for i in 0..<20 { ops.append(["op": "create", "id": 10 + i, "kind": "view", "props": ["id": "r\(i)"], "style": ["height": 30.0]]) }
        ops += [
            ["op": "children", "id": 1, "ids": [2] + Array(10..<30)],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
        ]
        p.apply(wireBatch(ops + rows(header: 48)))
        let sv = p.views[1]!.scroll!
        sv.contentOffset = CGPoint(x: 0, y: top)
        return (p, sv)
    }
    private func rows(header: Double, inserted: Double = 0) -> [[String: Any]] {
        var ops: [[String: Any]] = [["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": header]]
        for i in 0..<20 { ops.append(["op": "frame", "id": 10 + i, "x": 0.0, "y": header + inserted + Double(30 * i), "w": 300.0, "h": 30.0]) }
        ops.append(["op": "content", "id": 1, "w": 300.0, "h": header + inserted + 600])
        return ops
    }

    /// A strip keeps its place only as far as each layout's range allows, as a UIKit scroll view does: a fold's step
    /// that narrows the range clamps a scrolled strip, and the range growing back leaves it where the clamp put it, as
    /// a hand-built UIKit split and Apple's Landmarks sample do on an iPhone Duo. A strip at rest keeps its first card
    /// at the edge of the sidebar's band through the steps.
    func testAFoldsStepClampsAScrolledStripAndARestingStripRestsAtTheBand() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "D14's writer writes in a window") }
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 951, height: 600)
        let root = UIViewController()
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window
        root.view.layoutIfNeeded()
        let p = Presenter()
        defer { p.reset(); window.isHidden = true }
        root.view.addSubview(p.viewport)
        // Europe's strip, scrolled (1), and a strip at rest (3): three 196-point cards 14 apart, padded 28 and 14
        var created: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_x": "scroll", "overflow_y": "hidden"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["id": "scrolled-card"], "style": [:]],
            ["op": "create", "id": 3, "kind": "view", "style": ["overflow_x": "scroll", "overflow_y": "hidden"]],
            ["op": "create", "id": 4, "kind": "view", "props": ["id": "resting-card"], "style": [:]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "roots", "ids": [1, 3]],
            ["op": "frame", "id": 2, "x": 28.0, "y": 0.0, "w": 196.0, "h": 140.0],
            ["op": "frame", "id": 4, "x": 28.0, "y": 0.0, "w": 196.0, "h": 140.0],
            ["op": "content", "id": 1, "w": 658.0, "h": 140.0],
            ["op": "content", "id": 3, "w": 658.0, "h": 140.0],
        ]
        // A layout of a window `width` wide with side bands `left` and `right`, each strip's box beside them and
        // reaching into them, as one step of a fold or an unfold gives it. A band is at least the window's own (an
        // open Duo keeps 84 points on its right edge). Its range: Europe's 658 points less the box.
        var range: CGFloat = 0, bandLeft: CGFloat = 0
        func layout(width: CGFloat, left: CGFloat, right: CGFloat) {
            window.frame.size.width = width
            window.layoutIfNeeded()
            let own = window.safeAreaInsets, left = max(left, own.left), right = max(right, own.right)
            root.additionalSafeAreaInsets = UIEdgeInsets(top: 0, left: left - own.left, bottom: 0, right: right - own.right)
            root.view.layoutIfNeeded()
            p.viewport.frame = root.view.bounds
            var batch = created
            created = []
            for (id, y) in [(1, 60.0), (3, 260.0)] {
                batch.append(["op": "frame", "id": id, "x": Double(left), "y": y, "w": Double(width - left - right), "h": 140.0])
                batch.append(["op": "scrollTerms", "id": id, "scrollTerms": [
                    "reach": [0, Double(right), 0, Double(left)], "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
                    "keyboard": [0, 0, 0, 0], "bandReaches": [false, true, false, true], "container": [true, true, true, true],
                ]])
            }
            p.apply(wireBatch(batch))
            root.view.layoutIfNeeded()
            (range, bandLeft) = (max(0, 658 - (width - left - right)), left)
        }
        layout(width: 951, left: 320, right: 84)
        let scrolled = try XCTUnwrap(p.views[1]?.scroll)
        let resting = try XCTUnwrap(p.views[4])
        func scrollLeft() -> CGFloat { scrolled.contentOffset.x + scrolled.adjustedContentInset.left }
        func winX(_ v: UIView) -> CGFloat { v.convert(v.bounds, to: window).minX }
        XCTAssertEqual(winX(resting), bandLeft + 28, accuracy: 0.5, "open, a resting strip's first card is at the band's edge")

        // Open, at its end; the fold collapses the split while the window is still 951 wide, then narrows it. Each
        // step clamps the strip to its range, and a range that grows back leaves it where the clamp put it.
        scrolled.contentOffset.x = scrolled.contentSize.width + scrolled.adjustedContentInset.right - scrolled.bounds.width
        XCTAssertEqual(scrollLeft(), 111, accuracy: 0.5, "open, the strip's range is 111")
        layout(width: 951, left: 0, right: 84)
        var place = min(111, range)
        XCTAssertEqual(scrollLeft(), place, accuracy: 0.5, "the collapse's step clamps the strip to its range")
        XCTAssertEqual(winX(resting), bandLeft + 28, accuracy: 0.5)
        layout(width: 466, left: 0, right: 84)
        XCTAssertEqual(scrollLeft(), place, accuracy: 0.5, "the folded range leaves the strip where the clamp put it")
        XCTAssertEqual(winX(resting), bandLeft + 28, accuracy: 0.5, "folded, a resting strip's first card is at the band's edge")

        // Folded, scrolled to 220; the unfold widens the window, then gives the split's band. The wide step clamps the
        // strip to its range, and the open range leaves it where the clamp put it.
        scrolled.contentOffset.x = 220 - scrolled.adjustedContentInset.left
        layout(width: 951, left: 0, right: 84)
        XCTAssertLessThan(range, 220, "the wide step leaves less range than the place")
        place = range
        XCTAssertEqual(scrollLeft(), place, accuracy: 0.5, "the wide step clamps the strip to its range")
        layout(width: 951, left: 320, right: 84)
        XCTAssertEqual(scrollLeft(), place, accuracy: 0.5, "the open range leaves the strip where the clamp put it")
        XCTAssertEqual(winX(resting), bandLeft + 28, accuracy: 0.5, "unfolded, a resting strip's first card is at the band's edge")
    }

    /// A batch is one layout: a scroller whose box and content grow together in it, or whose box passes through a
    /// width on the way, keeps its `scrollLeft` as far as the batch's last range allows, though UIKit clamps the offset
    /// when the box is placed before its content stands. A batch that ends with less range clamps it, as CSS does.
    func testABatchKeepsTheSidewaysPlaceItsFrameWriteClampsOnTheWay() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "D14's writer writes in a window") }
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 800, height: 400)
        let root = UIViewController()
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window
        let p = Presenter()
        defer { p.reset(); window.isHidden = true }
        p.viewport.frame = root.view.bounds
        root.view.addSubview(p.viewport)
        let noReach: [String: Any] = ["reach": [0, 0, 0, 0], "reserved": [NSNull(), NSNull(), NSNull(), NSNull()], "keyboard": [0, 0, 0, 0],
                                      "bandReaches": [false, false, false, false], "container": [true, true, true, true]]
        func frame(_ id: Int, _ w: Double) -> [String: Any] { ["op": "frame", "id": id, "x": 0.0, "y": Double(id - 1) * 120, "w": w, "h": 100.0] }
        func content(_ id: Int, _ w: Double) -> [String: Any] { ["op": "content", "id": id, "w": w, "h": 100.0] }
        // A strip with no terms (1), one the kernel gives terms (2), and a page whose style hides x (3)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_x": "scroll", "overflow_y": "hidden"]],
            ["op": "create", "id": 2, "kind": "view", "style": ["overflow_x": "scroll", "overflow_y": "hidden"]],
            ["op": "create", "id": 3, "kind": "view", "style": ["overflow_x": "hidden", "overflow_y": "auto"]],
            ["op": "roots", "ids": [1, 2, 3]],
            frame(1, 300), frame(2, 300), frame(3, 300), content(1, 600), content(2, 600), content(3, 600),
            ["op": "scrollTerms", "id": 2, "scrollTerms": noReach],
        ]))
        root.view.layoutIfNeeded()
        let plain = try XCTUnwrap(p.views[1]?.scroll), termed = try XCTUnwrap(p.views[2]?.scroll), hidden = try XCTUnwrap(p.views[3]?.scroll)

        plain.contentOffset.x = 296
        termed.contentOffset.x = 296
        p.apply(wireBatch([frame(1, 600), content(1, 1200), frame(2, 600), content(2, 1200)]))
        root.view.layoutIfNeeded()
        XCTAssertEqual(plain.contentOffset.x, 296, accuracy: 0.5, "a box and content that grow together in one batch keep the place")
        XCTAssertEqual(termed.contentOffset.x, 296, accuracy: 0.5, "and so does a scroller with terms")
        p.apply(wireBatch([frame(1, 956), frame(1, 600)]))
        XCTAssertEqual(plain.contentOffset.x, 296, accuracy: 0.5, "a width the batch passes through clamps nothing")
        p.apply(wireBatch([frame(1, 956)]))
        XCTAssertEqual(plain.contentOffset.x, 244, accuracy: 0.5, "a batch that ends with less range clamps the place, as CSS does")

        p.apply(wireBatch([["op": "props", "id": 3, "set": ["scrollLeft": "296"]]]))
        XCTAssertEqual(hidden.contentOffset.x, 296, accuracy: 0.5)
        p.apply(wireBatch([frame(3, 356), frame(3, 300)]))
        XCTAssertEqual(hidden.contentOffset.x, 296, accuracy: 0.5, "a script's place survives the passed-through width on hidden x")
    }

    func testScrollLayoutBoxCachesUntilItsAncestryOrDisplayChanges() throws {
        let (p, _) = fixture(top: 200)
        defer { p.reset(); window.isHidden = true }
        let node = try XCTUnwrap(p.views[1])
        XCTAssertTrue(node.hasLayoutBox)
        let walks = NodeView.scrollLayoutWalksForTests
        for _ in 0..<120 { XCTAssertTrue(node.hasLayoutBox) }
        XCTAssertEqual(NodeView.scrollLayoutWalksForTests, walks)
        let parent = NodeView(id: 100, kind: "view", presenter: p)
        parent.style = ["display": .string("none")]
        parent.addSubview(p.viewport)
        XCTAssertFalse(node.hasLayoutBox, "moving an ancestor invalidates descendants")
        parent.style = [:]
        XCTAssertTrue(node.hasLayoutBox, "a direct ancestor style write invalidates descendants")
        p.apply(wireBatch([["op": "style", "id": 1, "style": ["display": "none"]]]))
        XCTAssertFalse(node.hasLayoutBox)
        p.apply(wireBatch([["op": "style", "id": 1, "style": ["display": "block"]]]))
        XCTAssertTrue(node.hasLayoutBox)
        window.addSubview(p.viewport)
        XCTAssertTrue(node.hasLayoutBox)
    }

    func testAFoldAboveThePortLeavesTheContentStill() {
        let (p, sv) = fixture(top: 200)
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["height": 0.0]]] + rows(header: 0)))
        XCTAssertEqual(sv.contentOffset.y, 152)
    }

    func testRetiringNavigationRestoresTheReaderBeforeDeliveringCovers() {
        for followEnd in [false, true] {
            let (p, sv) = fixture(top: 200)
            p.apply(wireBatch([["op": "props", "id": 1, "set": ["scrollFollowEnd": String(followEnd)]]]))
            sv.contentOffset.y = 200
            // The retired navigation had covered the header before this batch.
            p.navigationHost.covers = [2: .whole]
            p.navigationHost.delivered = p.navigationHost.covers
            var deliveries = 0
            p.onCovers = { changes in
                deliveries += 1
                XCTAssertFalse(p.applying)
                XCTAssertEqual(changes.count, 1)
                XCTAssertEqual(changes.first?.0, 2)
                XCTAssertNil(changes.first?.1)
                XCTAssertEqual(sv.contentOffset.y, 152, accuracy: 0.5)
                p.apply(wireBatch(self.rows(header: 0, inserted: 60)))
            }
            // Retirement runs while the batch still holds its scroll captures.
            p.onViewportFit = { p.navigationHost.reset() }
            defer { p.onViewportFit = nil; p.onCovers = nil; p.reset() }
            p.apply(wireBatch([["op": "props", "id": 1, "set": ["viewportFit": "cover"]]] + rows(header: 0)))
            XCTAssertEqual(deliveries, 1)
            XCTAssertEqual(sv.contentOffset.y, 212, accuracy: 0.5, "followEnd=\(followEnd)")
        }
    }

    func testAReplacementCoverWinsOverTheRetiredNavigationsCover() {
        let (p, _) = fixture(top: 200)
        let replacement = HostCover.inset(top: 20, bottom: 0)
        p.navigationHost.covers = [2: .whole]
        p.navigationHost.delivered = p.navigationHost.covers
        var deliveries: [[(UInt32, HostCover?)]] = []
        p.onCovers = { changes in
            XCTAssertFalse(p.applying)
            deliveries.append(changes)
        }
        p.onViewportFit = {
            p.navigationHost.reset()
            p.navigationHost.covers = [2: replacement]
        }
        defer { p.onViewportFit = nil; p.onCovers = nil; p.reset() }
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["viewportFit": "cover"]]]))
        XCTAssertEqual(deliveries.count, 1)
        XCTAssertEqual(deliveries.first?.count, 1)
        XCTAssertEqual(deliveries.first?.first?.0, 2)
        XCTAssertEqual(deliveries.first?.first?.1, replacement)
        p.navigationHost.reset()
        XCTAssertEqual(deliveries.count, 2, "outside a batch, retirement delivers immediately")
        XCTAssertNil(deliveries.last?.first?.1)
    }

    func testRowsInsertedAboveThePortLeaveTheContentStill() {
        let (p, sv) = fixture(top: 200)
        var ops: [[String: Any]] = []
        for i in 0..<5 { ops.append(["op": "create", "id": 50 + i, "kind": "view", "props": ["id": "n\(i)"], "style": ["height": 40.0]]) }
        ops.append(["op": "children", "id": 1, "ids": [2] + Array(50..<55) + Array(10..<30)])
        for i in 0..<5 { ops.append(["op": "frame", "id": 50 + i, "x": 0.0, "y": 48.0 + Double(40 * i), "w": 300.0, "h": 40.0]) }
        p.apply(wireBatch(ops + rows(header: 48, inserted: 200)))
        XCTAssertEqual(sv.contentOffset.y, 400)
    }

    func testAtTheStartNothingIsAnchored() {
        let (p, sv) = fixture(top: 0)
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["height": 100.0]]] + rows(header: 100)))
        XCTAssertEqual(sv.contentOffset.y, 0)
    }

    func testALayoutChangeOnTheAnchorSuppressesTheAdjustment() {
        let (p, sv) = fixture(top: 200)
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["height": 0.0]], ["op": "style", "id": 15, "style": ["height": 31.0]]] + rows(header: 0)))
        XCTAssertEqual(sv.contentOffset.y, 200)
    }

    func testSettingOrClearingPopoverSuppressesTheSameBatchsAnchorCorrection() {
        for clearing in [false, true] {
            let (p, sv) = fixture(top: 200)
            if clearing { p.apply(wireBatch([["op": "props", "id": 2, "set": ["popover": "manual"]]])) }
            sv.contentOffset.y = 200
            let prop: [String: Any] = clearing
                ? ["op": "props", "id": 2, "clear": ["popover"]]
                : ["op": "props", "id": 2, "set": ["popover": "manual"]]
            p.apply(wireBatch([prop] + rows(header: 0)))
            XCTAssertEqual(sv.contentOffset.y, 200, clearing ? "back into flow" : "out of flow")
        }
    }

    func testAnExplicitScrollTopWins() {
        let (p, sv) = fixture(top: 200)
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["height": 0.0]], ["op": "props", "id": 1, "set": ["scrollTop": "100"]]] + rows(header: 0)))
        XCTAssertEqual(sv.contentOffset.y, 100)
    }

    func testPresentedTransformsDoNotMoveTheScrollOffset() {
        for (property, x, y) in [("translate", 0.0, 20.0), ("scale", 1.0, 1.5), ("rotate", 10.0, 0.0)] {
            let (p, sv) = fixture(top: 200)
            p.apply(wireBatch([["op": "present", "id": 15, "property": property, "x": x, "y": y]]))
            XCTAssertEqual(sv.contentOffset.y, 200, "changing the anchor's \(property) suppresses anchoring")
        }
    }

    func testUnchangedAndUnrelatedPresentationDoesNotSuppressAnchoring() {
        for (id, property, x, y) in [(15, "translate", 0.0, 0.0), (15, "scale", 1.0, 1.0), (15, "rotate", 0.0, 0.0),
                                     (15, "opacity", 0.5, 0.0), (17, "translate", 20.0, 0.0)] {
            let (p, sv) = fixture(top: 200)
            p.apply(wireBatch([["op": "present", "id": id, "property": property, "x": x, "y": y],
                               ["op": "style", "id": 2, "style": ["height": 0.0]]] + rows(header: 0)))
            XCTAssertEqual(sv.contentOffset.y, 152, "\(property) on \(id) leaves the fold above anchored")
        }
    }

    func testPresentedTransformOnTheAnchorsAncestorSuppressesAnchoring() {
        let (p, sv) = fixture(top: 200)
        p.apply(wireBatch([["op": "create", "id": 100, "kind": "view", "props": ["id": "child"]],
                           ["op": "children", "id": 15, "ids": [100]],
                           ["op": "frame", "id": 100, "x": 0.0, "y": 3.0, "w": 100.0, "h": 20.0]]))
        p.apply(wireBatch([["op": "present", "id": 15, "property": "translate", "y": 20.0]]))
        XCTAssertEqual(sv.contentOffset.y, 200)
    }

    /// A list's `scrollTop` written outside its mounted rows reports from
    /// its scroll callback, and the session applies the batch that answers
    /// at once, inside this batch's restore. Here the first authored scroll
    /// applies that batch; the follow-end scrollers the restore reaches in
    /// any order among the authored ones keep where their readers left them.
    func testABatchAppliedFromAnAuthoredScrollKeepsTheOtherScrollersPlaces() {
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        let authored = Array(2..<7), followers = Array(10..<16)
        var ops: [[String: Any]] = [["op": "create", "id": 1, "kind": "view"]]
        for id in authored + followers {
            ops.append(["op": "create", "id": id, "kind": "view", "style": ["overflow_y": "scroll"],
                        "props": ["scrollFollowEnd": String(followers.contains(id))]])
        }
        ops += [
            ["op": "children", "id": 1, "ids": authored + followers],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
        ]
        for id in authored + followers {
            ops.append(["op": "frame", "id": id, "x": 0.0, "y": 0.0, "w": 400.0, "h": 100.0])
            ops.append(["op": "content", "id": id, "w": 400.0, "h": 1000.0])
        }
        p.apply(wireBatch(ops))
        defer { p.onScrolled = nil; p.reset() }
        for id in followers { p.views[UInt32(id)]!.scroll!.contentOffset.y = 200 }
        var nested = false
        p.onScrolled = { id, _, top in
            guard let id, authored.contains(Int(id)), abs(top - 500) < 0.5, !nested else { return }
            nested = true
            XCTAssertTrue(p.applying)
            p.apply(wireBatch([["op": "props", "id": 1, "set": ["id": "root"]]]))
        }
        p.apply(wireBatch(authored.map { ["op": "props", "id": $0, "set": ["scrollTop": "500"]] }))
        XCTAssertTrue(nested)
        for id in authored { XCTAssertEqual(p.views[UInt32(id)]!.scroll!.contentOffset.y, 500, "authored \(id)") }
        for id in followers { XCTAssertEqual(p.views[UInt32(id)]!.scroll!.contentOffset.y, 200, "follower \(id)") }
    }

    /// While `scrollsItself` is true (including the drag-lift frame `isDragging` alone and a UIKit
    /// `isScrollAnimating` animation such as status-bar tap scroll-to-top), neither `restoreScrollAnchor`
    /// nor `scrollFollowEnd`'s `restoreScrollPosition` calls `setContentOffset` or clamps rubber-band
    /// overscroll.
    func testLiveDragLiftAndScrollAnimationSkipSetContentOffsetAndPreserveOverscroll() throws {
        final class MovingScroll: ScrollView {
            var fakeDragging = false
            var fakeAnimating = false
            var setOffsetCalls = 0
            override var isDragging: Bool { fakeDragging }
            @available(iOS 17.4, tvOS 17.4, *)
            override var isScrollAnimating: Bool { fakeAnimating }
            override func setContentOffset(_ contentOffset: CGPoint, animated: Bool) {
                setOffsetCalls += 1
                super.setContentOffset(contentOffset, animated: animated)
            }
        }

        let (p, _) = fixture(top: 200)
        let node = try XCTUnwrap(p.views[1])
        let old = try XCTUnwrap(node.scroll)
        let moving = MovingScroll(frame: old.frame)
        moving.contentSize = old.contentSize
        moving.holdChildren()
        for sub in old.content?.subviews ?? [] { moving.content?.addSubview(sub) }
        old.removeFromSuperview()
        node.addSubview(moving)
        node.scroll = moving

        // Plain scroller under lift frame (`isDragging` only) shifts directly without calling `setContentOffset`
        moving.fakeDragging = true
        moving.contentOffset.y = 200
        moving.setOffsetCalls = 0
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["height": 0.0]]] + rows(header: 0)))
        XCTAssertEqual(moving.setOffsetCalls, 0, "dragging lift frame must not call setContentOffset")
        XCTAssertEqual(moving.contentOffset.y, 152, accuracy: 0.5, "anchor shift still preserves reading position")

        // `scrollFollowEnd` under lift frame (`isDragging` only) defers end follow and keeps rubber-band overscroll
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["scrollFollowEnd": "true"]]]))
        moving.contentOffset.y = 400
        moving.setOffsetCalls = 0
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["height": 100.0]]] + rows(header: 100)))
        XCTAssertEqual(moving.setOffsetCalls, 0, "scrollFollowEnd under isDragging must not call setContentOffset")
        XCTAssertEqual(moving.contentOffset.y, 400, accuracy: 0.5, "scrollFollowEnd defers end follow until interaction ends")

        moving.bounds.origin.y = -30
        moving.setOffsetCalls = 0
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["aria-label": "Header"]]]))
        XCTAssertEqual(moving.setOffsetCalls, 0, "top rubber band under isDragging does not call setContentOffset")
        XCTAssertEqual(moving.contentOffset.y, -30, accuracy: 0.5, "top rubber band is not clamped")

        if #available(iOS 17.4, tvOS 17.4, *) {
            moving.fakeDragging = false
            moving.fakeAnimating = true
            moving.contentOffset.y = 500
            moving.setOffsetCalls = 0
            p.apply(wireBatch([["op": "style", "id": 2, "style": ["height": 148.0]]] + rows(header: 148)))
            XCTAssertEqual(moving.setOffsetCalls, 0, "scrollFollowEnd under isScrollAnimating must not cancel scroll-to-top")
            XCTAssertEqual(moving.contentOffset.y, 500, accuracy: 0.5)
        }
    }

    /// A band/chrome-only `OwnerBlocks.tell()` update (where the owner's containing block did not
    /// resize, e.g. UIKit's navigation bar retracting or expanding during a scroll) must not run
    /// CSS scroll anchoring to shift `contentOffset` against live safe-area-padded layout — doing
    /// so feeds straight back into UIKit's scroll-coupled bar observer and locks `CA::Transaction`.
    /// When the owner's containing block actually resizes, scroll anchoring remains active.
    func testBandOnlyOwnerUpdateSuppressesScrollAnchoringWhileResizedOwnerKeepsIt() throws {
        let (p, sv) = fixture(top: 200)
        defer { p.reset(); window.isHidden = true }

        // Band-only update (`resizedOwners: []`): content shifts +58 pt as safe-area top grows,
        // without changing any authored style key on the scroller's ancestors.
        p.owners.applyFromOwners(resizedOwners: []) {
            p.apply(wireBatch(rows(header: 106)))
        }
        XCTAssertEqual(sv.contentOffset.y, 200, accuracy: 0.5, "band-only owner update must not counter-scroll")

        // Band-only update on an unrelated resized owner ID still suppresses anchoring for owner 1.
        p.owners.applyFromOwners(resizedOwners: [999]) {
            p.apply(wireBatch(rows(header: 48)))
        }
        XCTAssertEqual(sv.contentOffset.y, 200, accuracy: 0.5, "unrelated resized owner still suppresses anchoring")

        // Actual resize of owner 1 keeps CSS scroll anchoring active.
        p.owners.applyFromOwners(resizedOwners: [1]) {
            p.apply(wireBatch(rows(header: 106)))
        }
        XCTAssertEqual(sv.contentOffset.y, 258, accuracy: 0.5, "resized owner keeps scroll anchoring")

        // Ordinary non-owner batch keeps CSS scroll anchoring active.
        p.apply(wireBatch(rows(header: 48)))
        XCTAssertEqual(sv.contentOffset.y, 200, accuracy: 0.5, "non-owner batch keeps scroll anchoring")
    }

    /// The keys are not a band: under `resizes-content` they end a route's content at their top (LLP 1123 D3, D7), so an
    /// owner update that reports them coming or going resizes the owner, and anchoring keeps what the reader sees. A
    /// page at its end whose picture is half the route's height, as Landmarks' home page is, keeps its last card where
    /// it was as the keys shorten the picture and as they give its height back. The system keyboard drives it: UIKit
    /// lays its guide out before it posts the notifications, and the order of the reports follows from that.
    func testAPageAtItsEndKeepsItsLastCardAsTheKeysComeAndGo() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the system keyboard needs the hosted app's window scene") }
        let plan = try fixturePlan("KEYS_ANCHOR")
        let session = ExactApp.shared.makeSession(label: "keys-anchor")
        let view = ExactView(session: session), host = UIViewController()
        window = UIWindow(windowScene: scene)
        window.frame = window.screen.bounds
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.addSubview(view)
        defer { session.destroy(); window.isHidden = true }
        XCTAssertNil(session.boot(plan: plan, size: window.bounds.size).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        let p = session.presenter, agent = Agent(session: session)
        let node = { (id: String) in try XCTUnwrap(p.views.values.first { $0.props["testId"] == id }, "no \(id)") }
        _ = agent.clock(["settle": true])
        let page = try XCTUnwrap(node("page").scroll), picture = try node("picture"), card = try node("card-6")
        let field = try XCTUnwrap(node("field").field)
        page.contentOffset.y = page.contentSize.height + page.adjustedContentInset.bottom - page.bounds.height
        _ = agent.clock(["settle": true])
        let place = { card.convert(card.bounds, to: nil).minY }, height = { picture.bounds.height }
        let atEnd = place(), tall = height()
        let shown = expectation(forNotification: UIResponder.keyboardDidShowNotification, object: nil)
        XCTAssertTrue(field.becomeFirstResponder())
        wait(for: [shown], timeout: 10)
        _ = agent.clock(["settle": true])
        XCTAssertLessThan(height(), tall - 50, "the keys shorten the picture")
        XCTAssertEqual(place(), atEnd, accuracy: 0.5, "the last card stays as the keys come")
        let hidden = expectation(forNotification: UIResponder.keyboardDidHideNotification, object: nil)
        XCTAssertTrue(field.resignFirstResponder())
        wait(for: [hidden], timeout: 10)
        _ = agent.clock(["settle": true])
        XCTAssertEqual(height(), tall, accuracy: 0.5, "the picture grows back")
        XCTAssertEqual(place(), atEnd, accuracy: 0.5, "the last card stays as the keys go")
    }

    /// A `scrollFollowEnd` scroller scrolled mid-list suppresses reading-anchor shifts during a
    /// band-only owner update, while one resting at the end still stays pinned to the end.
    func testBandOnlyOwnerUpdateSuppressesFollowEndMidListAnchoringWhileKeepingEndPinning() throws {
        let (p, sv) = fixture(top: 200)
        defer { p.reset(); window.isHidden = true }
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["scrollFollowEnd": "true"]]]))

        // Mid-list: band-only shift leaves contentOffset alone.
        sv.contentOffset.y = 200
        p.owners.applyFromOwners(resizedOwners: []) {
            p.apply(wireBatch(rows(header: 106)))
        }
        XCTAssertEqual(sv.contentOffset.y, 200, accuracy: 0.5, "mid-list follow-end skips reading anchor on band-only update")

        // At end: end-pinning still tracks the grown content maximum.
        let endBefore = sv.contentSize.height - sv.bounds.height
        sv.contentOffset.y = endBefore
        p.owners.applyFromOwners(resizedOwners: []) {
            p.apply(wireBatch(rows(header: 156)))
        }
        XCTAssertEqual(sv.contentOffset.y, endBefore + 50, accuracy: 0.5, "at-end follow-end stays pinned at end")
    }

    /// Simulates the unfolded `transparent-bar` feedback loop: a safe-area-padded hero (`height: 320`
    /// with a caption child that moves ±58 pt as `safeAreaInsets.top` changes `24 <-> 82`, plus
    /// sibling rows below) inside a scroller observed for every `contentOffset` write. Band-only
    /// owner updates must produce zero `contentOffset` writes across repeated retract/expand cycles
    /// for both plain and mid-list `scrollFollowEnd` scrollers.
    func testBandOnlyBarObserverLoopWritesZeroContentOffsets() throws {
        final class ObservedScroll: ScrollView {
            var offsetWrites = 0
            override var contentOffset: CGPoint {
                didSet { if oldValue != contentOffset { offsetWrites += 1 } }
            }
        }

        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        defer { p.reset(); window.isHidden = true }

        var ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["id": "safe-hero"], "style": ["height": 320.0]],
            ["op": "create", "id": 4, "kind": "view", "props": ["id": "hero-caption"]],
        ]
        for i in 0..<16 { ops.append(["op": "create", "id": 10 + i, "kind": "view", "props": ["id": "r\(i)"]]) }
        ops += [
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 2, "ids": [3] + Array(10..<26)],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 320.0],
            ["op": "frame", "id": 4, "x": 16.0, "y": 32.0, "w": 368.0, "h": 44.0],
        ]
        for i in 0..<16 { ops.append(["op": "frame", "id": 10 + i, "x": 0.0, "y": 320.0 + Double(30 * i), "w": 400.0, "h": 30.0]) }
        ops.append(["op": "content", "id": 2, "w": 400.0, "h": 800.0])
        p.apply(wireBatch(ops))

        let scrollerNode = try XCTUnwrap(p.views[2])
        let old = try XCTUnwrap(scrollerNode.scroll)
        let observed = ObservedScroll(frame: old.frame)
        observed.contentSize = old.contentSize
        observed.holdChildren()
        for sub in old.content?.subviews ?? [] { observed.content?.addSubview(sub) }
        old.removeFromSuperview()
        scrollerNode.addSubview(observed)
        scrollerNode.scroll = observed

        func bandBatch(topInset: Double, autoHero: Bool) -> Batch {
            let heroHeight = autoHero ? 296.0 + topInset : 320.0
            var frames: [[String: Any]] = [
                ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": heroHeight],
                ["op": "frame", "id": 4, "x": 16.0, "y": topInset + 8.0, "w": 368.0, "h": 44.0],
            ]
            for i in 0..<16 {
                frames.append(["op": "frame", "id": 10 + i, "x": 0.0, "y": heroHeight + Double(30 * i), "w": 400.0, "h": 30.0])
            }
            frames.append(["op": "content", "id": 2, "w": 400.0, "h": heroHeight + 480.0])
            return wireBatch(frames)
        }

        for followEnd in [false, true] {
            p.apply(wireBatch([["op": "props", "id": 2, "set": ["scrollFollowEnd": String(followEnd)]]]))
            // Scrolled partway down so caption (id 4) is inside the scrollport (exact transparent-bar trigger)
            observed.contentOffset = CGPoint(x: 0, y: 20)
            observed.offsetWrites = 0
            for step in 0..<10 {
                let inset = step % 2 == 0 ? 82.0 : 24.0
                p.owners.applyFromOwners(resizedOwners: []) {
                    p.apply(bandBatch(topInset: inset, autoHero: false))
                }
            }
            XCTAssertEqual(observed.offsetWrites, 0, "fixed-height hero caption shifts must trigger zero contentOffset writes (followEnd=\(followEnd))")
            XCTAssertEqual(observed.contentOffset.y, 20, accuracy: 0.5)

            // Scrolled past the hero so a sibling row is the anchor under a height:auto safe-area hero
            observed.contentOffset = CGPoint(x: 0, y: 240)
            observed.offsetWrites = 0
            for step in 0..<10 {
                let inset = step % 2 == 0 ? 82.0 : 24.0
                p.owners.applyFromOwners(resizedOwners: []) {
                    p.apply(bandBatch(topInset: inset, autoHero: true))
                }
            }
            XCTAssertEqual(observed.offsetWrites, 0, "auto-height hero sibling shifts must trigger zero contentOffset writes (followEnd=\(followEnd))")
            XCTAssertEqual(observed.contentOffset.y, 240, accuracy: 0.5)
        }
    }

    func testPresentedRotateAxisChangeSuppressesScrollAnchoring() throws {
        let p = Presenter()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 300))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        defer { p.reset(); window.isHidden = true }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["id": "above"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["id": "anchor"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 300.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 320.0, "h": 100.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 100.0, "w": 320.0, "h": 600.0],
            ["op": "content", "id": 1, "w": 320.0, "h": 700.0],
            ["op": "present", "id": 3, "property": "rotate", "x": 0.5, "y": 0.0, "w": 0.0, "h": 1.0],
        ]))
        let sv = try XCTUnwrap(p.views[1]?.scroll)
        sv.contentOffset = CGPoint(x: 0, y: 120)
        // Same angle, different axis: transform changed on anchor 3, so scroll anchoring is suppressed.
        p.apply(wireBatch([
            ["op": "present", "id": 3, "property": "rotate", "x": 0.5, "y": 1.0, "w": 0.0, "h": 0.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 320.0, "h": 160.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 160.0, "w": 320.0, "h": 600.0],
            ["op": "content", "id": 1, "w": 320.0, "h": 760.0],
        ]))
        XCTAssertEqual(sv.contentOffset.y, 120, accuracy: 0.5, "rotate axis change suppresses scroll anchoring")
        // Scroll past box 2 so box 3 is the anchor again; unchanged angle and axis lets scroll anchoring adjust by +40.
        sv.contentOffset = CGPoint(x: 0, y: 180)
        p.apply(wireBatch([
            ["op": "present", "id": 3, "property": "rotate", "x": 0.5, "y": 1.0, "w": 0.0, "h": 0.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 320.0, "h": 200.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 200.0, "w": 320.0, "h": 600.0],
            ["op": "content", "id": 1, "w": 320.0, "h": 800.0],
        ]))
        XCTAssertEqual(sv.contentOffset.y, 220, accuracy: 0.5, "unchanged rotate angle and axis keeps scroll anchoring")
    }
}
#endif
