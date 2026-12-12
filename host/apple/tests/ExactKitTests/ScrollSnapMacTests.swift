#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit

/// LLP 1008 §9 on AppKit: a trackpad's lift eases to the rest the shared
/// rule picks from where the momentum would carry the scroll, and a mouse
/// wheel's notches rest there once they stop.
final class ScrollSnapMacTests: XCTestCase {
    private var window: NSWindow?
    private var presenter: Presenter?
    override func tearDown() { window?.close(); window = nil; presenter = nil; super.tearDown() }

    /// A 300-wide scroller of `areas` (alignment, start, length) along x, or y
    /// when `vertical`, each `scroll-snap-stop: stop`.
    private func strip(_ areas: [(String, Double, Double)], type: String = "x mandatory", stop: String = "normal",
                       vertical: Bool = false) throws -> (NodeView, ChainingScrollView) {
        _ = NSApplication.shared
        let p = Presenter()
        presenter = p
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        self.window = window
        var ops: [[String: Any]] = [["op": "create", "id": 1, "kind": "view", "style": [
            "overflow_x": vertical ? "hidden" : "scroll", "overflow_y": vertical ? "scroll" : "hidden", "scroll_snap_type": type]]]
        for (i, (align, at, length)) in areas.enumerated() {
            ops.append(["op": "create", "id": 10 + i, "kind": "view", "style": ["scroll_snap_align": align, "scroll_snap_stop": stop]])
            ops.append(["op": "frame", "id": 10 + i, "x": vertical ? 0.0 : at, "y": vertical ? at : 0.0, "w": vertical ? 100.0 : length, "h": vertical ? length : 100.0])
        }
        ops += [["op": "children", "id": 1, "ids": areas.indices.map { 10 + $0 }], ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": vertical ? 100.0 : 300.0, "h": vertical ? 300.0 : 100.0],
                ["op": "content", "id": 1, "w": vertical ? 100.0 : 1200.0, "h": vertical ? 1200.0 : 100.0]]
        p.apply(wireBatch(ops))
        let node = try XCTUnwrap(p.views[1])
        return (node, try XCTUnwrap(node.scroll))
    }

    private func spin(until done: () -> Bool) {
        let end = Date().addingTimeInterval(3)
        while !done(), Date() < end { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
    }

    func testTheRuleRestsAtTheNearestPositionOnEitherAxis() throws {
        for vertical in [false, true] {
            let (node, _) = try strip([("start", 0, 150), ("center", 300, 150), ("end", 600, 150), ("start", 750, 450)],
                                      type: vertical ? "y mandatory" : "x mandatory", vertical: vertical)
            for (projected, expected): (CGFloat, CGFloat) in [(40, 0), (200, 225), (500, 450), (820, 820), (950, 900)] {
                let at = vertical ? CGPoint(x: 0, y: projected) : CGPoint(x: projected, y: 0)
                let rest = try XCTUnwrap(node.snappedOrigin(at, release: .zero))
                XCTAssertEqual(vertical ? rest.y : rest.x, expected, accuracy: 0.01, "\(vertical) \(projected)")
            }
        }
    }

    func testABorderedSnapportRestsAtItsPaddingEdge() throws {
        for vertical in [false, true] {
            let (node, _) = try strip((0..<4).map { ("start", 96.0 + Double($0) * 300, 80.0) },
                                      type: vertical ? "y mandatory" : "x mandatory", vertical: vertical)
            let (first, last) = vertical ? ("top", "bottom") : ("left", "right")
            for (lead, trail, padLead, padTrail, starts, centers, ends): (Double, Double, Any, Any, CGFloat, CGFloat, CGFloat) in [
                (0, 0, 0, 0, 96, 286, 176), (8, 12, 0, 0, 88, 288, 188), (8, 12, 10, 6, 78, 286, 194),
                (8, 12, ["pct": 10], 6, 60, 277, 194), (8, 12, ["pct": 10], ["pct": 10], 60, 288, 216),
            ] {
                presenter?.apply(wireBatch([["op": "style", "id": 1, "style": [
                    "overflow_x": vertical ? "hidden" : "scroll", "overflow_y": vertical ? "scroll" : "hidden",
                    "scroll_snap_type": vertical ? "y mandatory" : "x mandatory",
                    "border_width_\(first)": lead, "border_width_\(last)": trail,
                    "scroll_padding_\(first)": padLead, "scroll_padding_\(last)": padTrail,
                ]]]))
                for (align, projected, expected): (String, CGFloat, CGFloat) in [("start", 100, starts), ("center", 300, centers), ("end", 200, ends)] {
                    presenter?.apply(wireBatch((0..<4).map { ["op": "style", "id": 10 + $0, "style": ["scroll_snap_align": align]] }))
                    let at = vertical ? CGPoint(x: 0, y: projected) : CGPoint(x: projected, y: 0)
                    let rest = try XCTUnwrap(node.snappedOrigin(at, release: at))
                    XCTAssertEqual(vertical ? rest.y : rest.x, expected, accuracy: 0.01, "\(vertical) \(align), borders \(lead)/\(trail), padding \(padLead)/\(padTrail)")
                }
            }
            window?.close(); window = nil; presenter = nil
        }
    }

    func testAlwaysAndProximity() throws {
        let cards = (0..<6).map { ("start", Double($0) * 150, 150.0) }
        let (always, _) = try strip(cards, stop: "always")
        XCTAssertEqual(always.snappedOrigin(CGPoint(x: 620, y: 0), release: CGPoint(x: 20, y: 0))?.x, 150, "not past the next `always` area")
        let (normal, _) = try strip(cards)
        XCTAssertEqual(normal.snappedOrigin(CGPoint(x: 620, y: 0), release: CGPoint(x: 20, y: 0))?.x, 600)
        let (near, _) = try strip([("start", 0, 150), ("start", 400, 150), ("start", 800, 150)], type: "x")
        XCTAssertEqual(near.snappedOrigin(CGPoint(x: 330, y: 0), release: .zero)?.x, 400, "within a third of the snapport")
        XCTAssertNil(near.snappedOrigin(CGPoint(x: 200, y: 0), release: .zero), "`proximity` leaves a rest far from every area")
    }

    func testALiftEasesToTheRestItsMomentumProjects() throws {
        let (node, sv) = try strip((0..<8).map { ("start", Double($0) * 150, 150.0) })
        sv.contentView.scroll(to: NSPoint(x: 40, y: 0))
        sv.reflectScrolledClipView(sv.contentView)
        // 0.5 pt/ms projects about 250 points on: 290, nearest 300.
        XCTAssertTrue(node.snapAtLift(velocity: CGPoint(x: 0.5, y: 0), start: NSPoint(x: 40, y: 0)))
        XCTAssertTrue(sv.snapSettling)
        spin { sv.contentView.bounds.minX == 300 && !sv.snapSettling }
        XCTAssertEqual(sv.contentView.bounds.minX, 300, accuracy: 0.01)
        XCTAssertFalse(sv.snapSettling)
        // Momentum AppKit sends after the ease is over is still dropped, until
        // it ends (CGMomentumScrollPhase: 1 begin, 2 continue, 3 end).
        func momentum(_ dx: Int32, phase: Int64) throws -> NSEvent {
            let cg = try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2, wheel1: 0, wheel2: dx, wheel3: 0))
            cg.setIntegerValueField(.scrollWheelEventIsContinuous, value: 1)
            cg.setIntegerValueField(.scrollWheelEventMomentumPhase, value: phase)
            return try XCTUnwrap(NSEvent(cgEvent: cg))
        }
        XCTAssertTrue(sv.snapDropsMomentum)
        for phase: Int64 in [1, 2, 2, 2] { sv.scrollWheel(with: try momentum(-40, phase: phase)) }
        RunLoop.main.run(until: Date().addingTimeInterval(0.2))
        XCTAssertEqual(sv.contentView.bounds.minX, 300, accuracy: 0.01, "the momentum moves nothing")
        XCTAssertTrue(sv.snapDropsMomentum)
        sv.scrollWheel(with: try momentum(0, phase: 3))
        XCTAssertFalse(sv.snapDropsMomentum, "its end ends the dropping")
        XCTAssertEqual(sv.contentView.bounds.minX, 300, accuracy: 0.01)
    }

    /// CSS Scroll Snap 1 §4.1.3: a batch that moves the areas keeps the
    /// scroller on the area it rested on.
    func testALayoutChangeKeepsTheAreaItRestedOn() throws {
        let (node, sv) = try strip((0..<8).map { ("start", Double($0) * 150, 150.0) })
        sv.contentView.scroll(to: try XCTUnwrap(node.snappedOrigin(NSPoint(x: 280, y: 0), release: .zero)))
        XCTAssertEqual(sv.contentView.bounds.minX, 300, accuracy: 0.01)
        node.resnap()
        XCTAssertEqual(sv.contentView.bounds.minX, 300, accuracy: 0.01, "nothing moved")
        presenter?.apply(wireBatch((0..<8).map { ["op": "frame", "id": 10 + $0, "x": Double($0) * 200, "y": 0.0, "w": 200.0, "h": 100.0] }
            + [["op": "content", "id": 1, "w": 1600.0, "h": 100.0]]))
        XCTAssertEqual(sv.contentView.bounds.minX, 400, accuracy: 0.01, "the third card, where it now is")
    }

    private func snapType(_ type: String, both: Bool = false, smooth: Bool = false, display: String? = nil) -> [String: Any] {
        var style = ["overflow_x": "scroll", "overflow_y": both ? "scroll" : "hidden", "scroll_snap_type": type]
        if smooth { style["scroll_behavior"] = "smooth" }
        if let display { style["display"] = display }
        return ["op": "style", "id": 1, "style": style]
    }

    private func scrollLeft(_ offset: Int) -> [String: Any] {
        ["op": "props", "id": 1, "set": ["scrollLeft": String(offset)]]
    }

    func testEnablingMandatorySnapSettlesAndDisablingItForgetsTheArea() throws {
        let (_, sv) = try strip((0..<4).map { ("start", Double($0) * 300, 300) }, type: "none")
        let p = try XCTUnwrap(presenter)
        p.apply(wireBatch([scrollLeft(260)]))
        XCTAssertEqual(sv.contentView.bounds.origin.x, 260, accuracy: 0.01)
        p.apply(wireBatch([snapType("x mandatory")]))
        XCTAssertEqual(sv.contentView.bounds.origin.x, 300, accuracy: 0.01, "the nearest page")
        p.apply(wireBatch([snapType("none")]))
        XCTAssertEqual(sv.contentView.bounds.origin.x, 300, accuracy: 0.01)
        sv.contentView.scroll(to: NSPoint(x: 260, y: 0))
        p.apply(wireBatch([snapType("x")]))
        XCTAssertEqual(sv.contentView.bounds.origin.x, 260, accuracy: 0.01, "neither `none` nor proximity snaps it")
        p.apply(wireBatch([snapType("x mandatory"), ["op": "frame", "id": 11, "x": 580, "y": 0, "w": 300, "h": 100]]))
        XCTAssertEqual(sv.contentView.bounds.origin.x, 0, accuracy: 0.01, "nearest, not the page it rested on before `none`, which moved")
        p.apply(wireBatch([snapType("x")]))
        sv.contentView.scroll(to: NSPoint(x: 510, y: 0))
        p.apply(wireBatch([snapType("x mandatory"), ["op": "style", "id": 10, "style": ["scroll_snap_align": "none"]]]))
        XCTAssertEqual(sv.contentView.bounds.origin.x, 580, accuracy: 0.01, "nearest when the page it rested on is gone")
    }

    func testTurningProximityMandatoryKeepsTheMovedAreaUntilAFreeRelease() throws {
        let (node, sv) = try strip((0..<6).map { ("start", Double($0) * 150, 150) }, type: "x")
        let p = try XCTUnwrap(presenter)
        func cards(_ step: Double) -> [[String: Any]] {
            (0..<6).map { ["op": "frame", "id": 10 + $0, "x": Double($0) * step, "y": 0, "w": 200, "h": 100] }
                + [["op": "content", "id": 1, "w": 6 * step, "h": 100]]
        }
        sv.contentView.scroll(to: try XCTUnwrap(node.snappedOrigin(CGPoint(x: 280, y: 0), release: .zero)))
        XCTAssertEqual(sv.contentView.bounds.origin.x, 300, accuracy: 0.01)
        p.apply(wireBatch([snapType("x mandatory")] + cards(200)))
        XCTAssertEqual(sv.contentView.bounds.origin.x, 400, accuracy: 0.01, "the third card")
        p.apply(wireBatch([snapType("x"), scrollLeft(590)]))
        p.apply(wireBatch([snapType("x mandatory"), ["op": "frame", "id": 12, "x": 450, "y": 0, "w": 200, "h": 100]]))
        XCTAssertEqual(sv.contentView.bounds.origin.x, 600, accuracy: 0.01, "nearest to an authored offset, not the card it had rested on, which moved")
        p.apply(wireBatch([snapType("x")] + cards(600)))
        sv.contentView.scroll(to: NSPoint(x: 290, y: 0))
        XCTAssertNil(node.snappedOrigin(CGPoint(x: 290, y: 0), release: .zero), "a free release")
        p.apply(wireBatch([snapType("x mandatory")]))
        XCTAssertEqual(sv.contentView.bounds.origin.x, 0, accuracy: 0.01, "nearest to the free release, not the card it rested on before it")
    }

    func testATypeChangeSettlesTheAxesItsTypeNames() throws {
        let (_, sv) = try strip((0..<4).map { ("start", Double($0) * 300, 300) }, type: "none")
        let p = try XCTUnwrap(presenter)
        p.apply(wireBatch([snapType("none", both: true),
                           ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 300],
                           ["op": "content", "id": 1, "w": 1200, "h": 900],
                           ["op": "frame", "id": 11, "x": 300, "y": 300, "w": 300, "h": 300],
                           ["op": "props", "id": 1, "set": ["scrollLeft": "260", "scrollTop": "260"]]]))
        XCTAssertEqual(sv.contentView.bounds.origin, CGPoint(x: 260, y: 260))
        p.apply(wireBatch([snapType("x mandatory", both: true)]))
        XCTAssertEqual(sv.contentView.bounds.origin, CGPoint(x: 300, y: 260))
        p.apply(wireBatch([snapType("none", both: true), ["op": "props", "id": 1, "set": ["scrollLeft": "260", "scrollTop": "260"]]]))
        XCTAssertEqual(sv.contentView.bounds.origin, CGPoint(x: 260, y: 260))
        p.apply(wireBatch([snapType("y mandatory", both: true)]))
        XCTAssertEqual(sv.contentView.bounds.origin, CGPoint(x: 260, y: 300))
        p.apply(wireBatch([snapType("both mandatory", both: true)]))
        XCTAssertEqual(sv.contentView.bounds.origin, CGPoint(x: 300, y: 300))
    }

    /// CSS Scroll Snap 1 §4.1.2 (#2839): authored programmatic offsets (`scrollLeft` / `scrollTop`)
    /// snap along each axis `scroll-snap-type` names and ignore `scroll-snap-stop: always` on explicit jumps.
    func testAuthoredOffsetSnapsPerCssScrollSnap() throws {
        let (_, sv) = try strip((0..<4).map { ("start", Double($0) * 300, 300) }, type: "x mandatory", stop: "always")
        let p = try XCTUnwrap(presenter)
        p.apply(wireBatch([snapType("x mandatory", both: true),
                           ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 300],
                           ["op": "content", "id": 1, "w": 1200, "h": 900],
                           ["op": "frame", "id": 11, "x": 300, "y": 300, "w": 300, "h": 300],
                           ["op": "props", "id": 1, "set": ["scrollLeft": "260", "scrollTop": "260"]]]))
        XCTAssertEqual(sv.contentView.bounds.origin, CGPoint(x: 300, y: 260), "x mandatory snaps scrollLeft and leaves scrollTop")

        // Explicit programmatic jump bypasses intermediate `scroll-snap-stop: always` areas.
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["scrollLeft": "860"]]]))
        XCTAssertEqual(sv.contentView.bounds.origin.x, 900, accuracy: 0.01)

        // y mandatory snaps scrollTop and leaves scrollLeft.
        p.apply(wireBatch([snapType("y mandatory", both: true),
                           ["op": "props", "id": 1, "set": ["scrollLeft": "260", "scrollTop": "260"]]]))
        XCTAssertEqual(sv.contentView.bounds.origin, CGPoint(x: 260, y: 300))

        // both mandatory snaps both axes.
        p.apply(wireBatch([snapType("both mandatory", both: true),
                           ["op": "props", "id": 1, "set": ["scrollLeft": "260", "scrollTop": "260"]]]))
        XCTAssertEqual(sv.contentView.bounds.origin, CGPoint(x: 300, y: 300))

        // Proximity snaps within port/3 (100 pt) and leaves farther offsets unsnapped.
        p.apply(wireBatch([snapType("x", both: true), ["op": "props", "id": 1, "set": ["scrollLeft": "260"]]]))
        XCTAssertEqual(sv.contentView.bounds.origin.x, 300, accuracy: 0.01)
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["scrollLeft": "150"]]]))
        XCTAssertEqual(sv.contentView.bounds.origin.x, 150, accuracy: 0.01)
    }

    func testEnablingMandatorySnapWaitsForTheAuthoredAnimation() throws {
        let (node, sv) = try strip((0..<4).map { ("start", Double($0) * 300, 300) }, type: "none")
        let p = try XCTUnwrap(presenter)
        p.apply(wireBatch([snapType("x mandatory", smooth: true), scrollLeft(260)]))
        XCTAssertNotNil(node.scrollEnd?.elementAnimation)
        XCTAssertTrue(node.scrollSnap?.typeChangeOwed == true)
        waitFor("the scroll animation and re-snap") { node.scrollEnd?.elementAnimation == nil && sv.contentView.bounds.origin.x == 300 }
        XCTAssertFalse(node.scrollSnap?.typeChangeOwed == true)
    }

    func testEnablingMandatorySnapWaitsForTheLayoutBox() throws {
        let (node, sv) = try strip((0..<4).map { ("start", Double($0) * 300, 300) }, type: "none")
        let p = try XCTUnwrap(presenter)
        p.apply(wireBatch([scrollLeft(260)]))
        p.apply(wireBatch([snapType("x mandatory", display: "none")]))
        XCTAssertTrue(node.scrollSnap?.typeChangeOwed == true)
        p.apply(wireBatch([snapType("x mandatory")]))
        XCTAssertEqual(sv.contentView.bounds.origin.x, 300, accuracy: 0.01)
    }

    /// LLP 1008 §9 as amended for #219: a flick, or a wheel's notch, reaches
    /// at least the next position its way from where it began.
    func testANotchOrAFlickReachesTheNextPositionItsWay() throws {
        let (node, sv) = try strip((0..<8).map { ("start", Double($0) * 150, 150.0) })
        sv.contentView.scroll(to: NSPoint(x: 40, y: 0))
        node.snapAfterWheel(from: .zero, now: true)
        XCTAssertEqual(sv.contentView.bounds.minX, 150, accuracy: 0.01, "one notch, one card")
        let slow = node.snappedOrigin(NSPoint(x: 195, y: 0), release: NSPoint(x: 190, y: 0), drag: (NSPoint(x: 150, y: 0), NSPoint(x: 0.01, y: 0)))
        XCTAssertEqual(slow?.x, 150, "a slow lift short of half a card goes back")
        let flick = node.snappedOrigin(NSPoint(x: 210, y: 0), release: NSPoint(x: 190, y: 0), drag: (NSPoint(x: 150, y: 0), NSPoint(x: 0.2, y: 0)))
        XCTAssertEqual(flick?.x, 300, "a flick goes on")
    }

    func testWheelNotchesRestOnceTheyStop() throws {
        let (node, sv) = try strip((0..<8).map { ("start", Double($0) * 150, 150.0) })
        sv.contentView.scroll(to: NSPoint(x: 100, y: 0))
        node.snapAfterWheel(from: .zero, now: false)
        XCTAssertEqual(sv.contentView.bounds.minX, 100, "not while the notches come")
        spin { sv.contentView.bounds.minX == 150 }
        XCTAssertEqual(sv.contentView.bounds.minX, 150, accuracy: 0.01)
    }

    func testLayoutResnapSkipsActiveLiveScrollingWithoutScrollEndHandler() throws {
        let (node, sv) = try strip((0..<4).map { ("start", Double($0) * 300, 300.0) })
        let p = try XCTUnwrap(presenter)
        XCTAssertNil(node.scrollEnd, "no scrollend handler attached")
        sv.contentView.scroll(to: NSPoint(x: 140, y: 0))
        sv.wheelAt = 0
        sv.liveScrolling = true
        defer { sv.liveScrolling = false }
        p.apply(wireBatch([["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 300.0, "h": 100.0]]))
        XCTAssertEqual(sv.contentView.bounds.minX, 140, accuracy: 0.01, "live scrolling must not be snapped by a layout batch")
    }
}
#endif
