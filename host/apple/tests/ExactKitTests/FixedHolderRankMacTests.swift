// expo/exact#3084: on macOS, a host-given block's FixedHolder stays after NodeViews in
// `orderChildren` and ranks among the block's children one rank under its lowest
// positive-z direct child, matching iOS's `FixedOverlayIOS.swift`.
#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit

final class FixedHolderRankMacTests: XCTestCase {
    private var window: NSWindow?
    private var presenter: Presenter?
    private typealias Box = (id: Int, rank: Int?, fixed: String?, style: [String: Any]?, frame: [Double])

    override func tearDown() {
        presenter?.reset()
        window?.close()
        (presenter, window) = (nil, nil)
        super.tearDown()
    }

    private func b(_ id: Int, _ r: Int? = nil, _ f: String? = nil, s: [String: Any]? = nil, at rect: [Double] = [0, 0, 200, 200]) -> Box {
        (id, r, f, s, rect)
    }
    private func apply(_ ops: [[String: Any]]) { presenter?.apply(wireBatch(ops)) }
    private func op(_ name: String, _ id: Int) -> [String: Any] { ["op": name, "id": id] }
    private func children(_ id: Int, _ ids: [Int]) -> [String: Any] { ["op": "children", "id": id, "ids": ids] }
    private func rank(_ id: Int, _ r: Int) -> [String: Any] { ["op": "rank", "id": id, "rank": r] }
    private func style(_ id: Int, _ s: [String: Any]) -> [String: Any] { ["op": "style", "id": id, "style": s] }
    private func setHost(_ id: Int, _ host: String?) -> [String: Any] {
        host.map { ["op": "props", "id": id, "set": ["fixedHost": $0]] } ?? ["op": "props", "id": id, "clear": ["fixedHost"]]
    }
    private func v(_ id: UInt32) throws -> NodeView { try XCTUnwrap(presenter?.views[id]) }
    private func holder(_ id: UInt32) throws -> FixedHolder { try XCTUnwrap(try v(id).superview as? FixedHolder) }
    private func hit(_ x: Double = 50, _ y: Double = 50) -> NSView? {
        guard let root = window?.contentView else { return nil }
        return root.hitTest(root.superview?.convert(NSPoint(x: x, y: y), from: root) ?? NSPoint(x: x, y: y))
    }

    private func add(_ boxes: [Box], _ lists: [(Int, [Int])] = [], roots: [Int]? = nil, before: [[String: Any]] = []) {
        var ops = before
        for x in boxes {
            ops.append(["op": "create", "id": x.id, "kind": "view",
                        "props": x.fixed.map { ["testId": "n\(x.id)", "fixedHost": $0] } ?? ["testId": "n\(x.id)"]])
            if let r = x.rank { ops.append(rank(x.id, r)) }
            if let s = x.style { ops.append(style(x.id, s)) }
        }
        for (parent, ids) in lists { ops.append(children(parent, ids)) }
        if let roots { ops.append(["op": "roots", "ids": roots]) }
        for x in boxes {
            ops.append(["op": "frame", "id": x.id, "x": x.frame[0], "y": x.frame[1], "w": x.frame[2], "h": x.frame[3]])
        }
        apply(ops)
        window?.contentView?.layoutSubtreeIfNeeded()
    }

    @discardableResult
    private func mountBare(_ boxes: [Box], _ lists: [(Int, [Int])], roots: [Int] = [1]) -> Presenter {
        _ = NSApplication.shared
        presenter?.reset()
        window?.close()
        let p = Presenter()
        presenter = p
        let rect = NSRect(x: 0, y: 0, width: 400, height: 400)
        let w = NSWindow(contentRect: rect, styleMask: [.titled], backing: .buffered, defer: false)
        w.isReleasedWhenClosed = false
        let host = FlippedHostView(frame: rect)
        host.wantsLayer = true
        p.viewport.frame = rect
        p.fixedOverlay.viewportHolder.frame = rect
        host.addSubview(p.viewport)
        host.addSubview(p.fixedOverlay.viewportHolder)
        w.contentView = host
        window = w
        add(boxes, lists, roots: roots)
        return p
    }

    private func assertOver(_ hi: NSView, _ lo: NSView, _ x: Double = 50, _ y: Double = 50, hit target: NSView,
                            file: StaticString = #filePath, line: UInt = #line) {
        let hz = hi.layer?.zPosition ?? 0, lz = lo.layer?.zPosition ?? 0
        XCTAssertGreaterThan(hz, lz, file: file, line: line)
        XCTAssertTrue(hit(x, y)?.isDescendant(of: target) == true, file: file, line: line)
    }

    private func assertDepthZero(_ h: FixedHolder, _ x: Double = 50, _ y: Double = 50, hit target: NSView,
                                 file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(h.layer?.zPosition ?? 0, 0, file: file, line: line)
        XCTAssertTrue(hit(x, y)?.isDescendant(of: target) == true, file: file, line: line)
    }

    func testOrderChildrenKeepsFixedHolderAfterNodeViews() throws {
        mountBare([b(1), b(2, 0), b(3, 4, "block:1:1")], [(1, [2, 3])])
        let block = try v(1), h = try holder(3)
        XCTAssertTrue(block.subviews.last === h, "FixedHolder must stay after NodeViews after initial children op")
        // Adding and reordering sibling children must not move FixedHolder ahead of NodeViews.
        add([b(4, 0, at: [0, 0, 100, 100])], [(1, [4, 2, 3])])
        XCTAssertTrue(block.subviews.last === h, "orderChildren must not sort FixedHolder before NodeViews")
    }

    func testUnqualifyingHoldersStayAtDepthZero() throws {
        for (host, fixedRank, hitsFixed) in [("block:1:1", 1, false), ("block:1:1", -2, false), ("cb:1:1", 4, false), ("viewport:1", 4, true)] {
            mountBare([b(1), b(2, 1), b(3, fixedRank, host)], [(1, [2, 3])])
            assertDepthZero(try holder(3), hit: hitsFixed ? try v(3) : try v(2))
        }
        // A nested fixed box under a sibling keeps the block holder at depth 0.
        mountBare([b(1), b(2, 1), b(3, 4, "block:1:1"), b(4, 4, "block:1:2", at: [0, 0, 50, 50])], [(2, [4]), (1, [2, 3])])
        assertDepthZero(try holder(3), 100, 100, hit: try v(2))
    }

    func testBlockHolderRanksAmongSplitPaneChildrenByLowestPositiveRank() throws {
        let ranks = [0, 1, 2, 4, 10]
        mountBare([b(1, at: [0, 0, 300, 100]), b(7, 4, "block:1:1", at: [0, 0, 300, 100])]
            + ranks.enumerated().map { b($0.offset + 2, $0.element, at: [Double($0.offset * 60), 0, 60, 100]) },
            [(1, [2, 3, 4, 5, 6, 7])])
        let h = try holder(7)
        for (i, r) in ranks.enumerated() {
            let child = try v(UInt32(i + 2))
            assertOver(r < 4 ? h : child, r < 4 ? child : h, Double(i * 60 + 30), 50, hit: r < 4 ? try v(7) : child)
        }
    }

    func testTwoBoxesLowestDecidesAndLifecycleTransitionsUpdatePlane() throws {
        mountBare([b(10, at: [0, 0, 400, 200]), b(1), b(2, at: [200, 0, 200, 200]),
                   b(11, 2, at: [0, 0, 100, 200]), b(12, 4, at: [100, 0, 100, 200]),
                   b(21, 1), b(30, 6, "block:1:1"), b(31, 4, "block:1:1")],
                  [(1, [11, 12, 30, 31]), (2, [21]), (10, [1, 2])], roots: [10])
        let h1 = try holder(31)
        XCTAssertEqual(h1.subviews, [try v(31), try v(30)])
        assertOver(h1, try v(11), hit: try v(30))
        assertOver(try v(12), h1, 150, 50, hit: try v(12))

        // Lowering one box to rank 1 drops the holder to depth 0; raising it restores the plane.
        apply([rank(31, 1)])
        assertDepthZero(h1, hit: try v(11))
        apply([rank(31, 4)])
        assertOver(h1, try v(11), hit: try v(30))

        // Destroying one box keeps the remaining box's plane; moving to pane 2 updates both holders.
        apply([op("destroy", 30)])
        XCTAssertGreaterThan(h1.layer?.zPosition ?? 0, try v(11).layer?.zPosition ?? 0)
        apply([setHost(31, "block:2:2"), children(1, [11, 12]), children(2, [21, 31])])
        let h2 = try holder(31), zBefore = h2.layer?.zPosition ?? 0
        XCTAssertTrue(h2 !== h1)
        assertDepthZero(h1, hit: try v(11))
        assertOver(h2, try v(21), 250, 50, hit: try v(31))

        // Emptying via destroy keeps the holder's rank; a later unqualifying child resets it to 0.
        apply([op("destroy", 31)])
        XCTAssertTrue(try h2.entries.isEmpty && (h2.layer?.zPosition ?? 0) == zBefore && hit(250, 50) === v(21))
        add([b(32, 1, "block:2:2")], [(2, [21, 32])])
        assertDepthZero(h2, 250, 50, hit: try v(21))
    }

    func testRestoreOverflowToggleCoversAndExitingCleanup() throws {
        // Restore keeps ranked holder ahead of a restored rank-1 sibling and leaves depth-0 holder behind a rank-0 restore.
        for initialRank in [1, 4] {
            mountBare([b(1), b(2, initialRank, "block:1:1"), b(3, 2, "block:1:1")], [(1, [2, 3])])
            apply(initialRank == 1 ? [setHost(2, nil)] : [setHost(2, nil), rank(2, 1)])
            assertOver(try holder(3), try v(2), hit: try v(3))
        }
        mountBare([b(1), b(2, -2, "block:1:1"), b(3, 0, "block:1:1")], [(1, [2, 3])])
        apply([setHost(3, nil)])
        assertDepthZero(try holder(2), hit: try v(3))

        // Overflow visible <-> auto preserves paint/hit order and `fixedOverlay.covers(_:via:)`.
        let auto: [String: Any] = ["overflow_y": "auto"]
        let p = mountBare([b(1), b(4, 1, at: [0, 0, 100, 200]), b(2, 6, at: [100, 0, 100, 200]), b(3, 4, "block:1:1")], [(1, [4, 2, 3])])
        for phase in 0..<2 {
            if phase == 1 {
                apply([style(1, auto)])
                XCTAssertTrue(hit(50, 50) === (try v(3)))
                apply([style(1, ["overflow_y": "visible"])])
                XCTAssertNil(try v(1).scroll)
            }
            assertOver(try v(2), try holder(3), 150, 50, hit: try v(2))
            assertOver(try holder(3), try v(4), 50, 50, hit: try v(3))
            XCTAssertTrue(p.fixedOverlay.covers(try v(4), via: try holder(3)))
            XCTAssertFalse(p.fixedOverlay.covers(try v(2), via: try holder(3)))
        }

        // Destroying an exiting wrapper with many nested fixed descendants detaches them and ranks the holder once.
        let many = Array(71...80)
        mountBare([b(1), b(2, 1), b(70, 0), b(91, 4, "block:1:1")] + many.map { b($0, 6, "block:1:70") },
                  [(70, many), (2, [70]), (1, [2, 91])])
        let h = try holder(91)
        let manyViews = try many.map { try v(UInt32($0)) }
        assertDepthZero(h, hit: try v(2))
        apply([rank(71, 8), op("exit", 70), children(2, [])])
        let ranksBefore = try XCTUnwrap(presenter?.fixedOverlay.rankCount)
        apply([op("destroy", 70)])
        XCTAssertEqual(try XCTUnwrap(presenter?.fixedOverlay.rankCount) - ranksBefore, 1)
        XCTAssertTrue(manyViews.allSatisfy { $0.superview == nil })
        XCTAssertEqual(h.subviews, [try v(91)])
        assertOver(h, try v(2), hit: try v(91))
    }
}

private final class FlippedHostView: NSView {
    override var isFlipped: Bool { true }
}
#endif
