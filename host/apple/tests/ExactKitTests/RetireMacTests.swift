#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit
@testable import ExactAnimations

/// A batch that destroys many plain boxes retires them in bulk and leaves
/// them to `Teardown` (`DirectRetire`); what else it destroys goes through
/// `destroyOne`. `PageShiftBenchMacTests` covers plain and non-plain kinds.
final class RetireMacTests: XCTestCase {
    override class func setUp() { super.setUp(); ExactAnimations.install() } // LLP 1047.001 D4
    private var windows: [NSWindow] = []
    override func tearDown() { for window in windows { window.close() }; windows = [] }

    private func show(_ viewport: NSView, width: CGFloat = 400, height: CGFloat = 600) {
        _ = NSApplication.shared
        viewport.frame = NSRect(x: 0, y: 0, width: width, height: height)
        let window = NSWindow(contentRect: viewport.frame, styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = viewport
        windows.append(window)
    }

    func testABulkRetireLeavesWhatTheBatchStillNamesToDestroyOneAndIsolatesHeldState() throws {
        let p = Presenter()
        show(p.viewport)
        // Boxes 9101 to 9105 and 32 plain rows, each a child of root 9001 beside 9004 and 9005.
        let tops: [UInt32] = [9101, 9102, 9103, 9104, 9105]
        let rows: [UInt32] = Array(9300..<9300 + UInt32(Presenter.DirectRetire.minimumDestroys))
        func create(_ id: UInt32, _ style: [String: Any] = [:]) -> [String: Any] { ["op": "create", "id": id, "kind": "view", "style": style] }
        var made: [[String: Any]] = [create(9001), create(9004), create(9005), create(9101, ["clip_path": "inset(2px)"])]
        made += ([9102, 9103, 9104, 9105] + rows).map { create($0) }
        let children: [UInt32] = [9004, 9005] + tops + rows
        made += [
            ["op": "children", "id": 9001, "ids": children], ["op": "roots", "ids": [9001]],
            ["op": "frame", "id": 9001, "x": 0.0, "y": 0.0, "w": 400.0, "h": 600.0],
            ["op": "frame", "id": 9101, "x": 0.0, "y": 0.0, "w": 40.0, "h": 40.0],
        ]
        p.apply(wireBatch(made))
        p.boxAnimations.setClip(9101, CAShapeLayer(), clock: nil)
        XCTAssertTrue(p.boxAnimations.tracks(9101))
        // Another presenter holds an active state on a node with the same number (9104).
        let other = Presenter()
        show(other.viewport, width: 200, height: 200)
        other.apply(wireBatch([["op": "create", "id": 9104, "kind": "view", "style": [String: Any](), "handlers": ["press"]], ["op": "roots", "ids": [9104]]]))
        let otherView = try XCTUnwrap(other.views[9104])
        MainActor.assumeIsolated { XCTAssertEqual(HeldState.hold("active", on: 9104, in: other, dropped: nil).held, "active") }
        defer { MainActor.assumeIsolated { HeldState.letGo(nil) } }

        // The batch restyles 9102, moves 9103 into 9004 and names 9105 in an adapter's payload (`height-drag`)
        // before destroying them; 9101 carries a clip `BoxAnimations` tracks; 9104 and the rows are plain.
        let views = try (tops + rows).map { try XCTUnwrap(p.views[$0]) }
        var retire: [[String: Any]] = [
            ["op": "style", "id": 9102, "style": ["opacity": 0.5]],
            ["op": "children", "id": 9004, "ids": [9103]],
            ["op": "height-drag", "id": 9005, "target": 9105],
        ]
        retire += (tops + rows).map { ["op": "destroy", "id": $0] }
        retire.append(["op": "children", "id": 9001, "ids": [9004, 9005]])
        p.apply(wireBatch(retire))
        for (id, view) in zip(tops + rows, views) {
            XCTAssertNil(p.views[id], "#\(id)")
            let plain = id == 9104 || rows.contains(id)
            XCTAssertEqual(view.held, plain, "#\(id): only a plain box waits for Teardown")
            XCTAssertEqual(view.superview != nil, plain, "#\(id)")
        }
        XCTAssertFalse(p.boxAnimations.tracks(9101), "BoxAnimations forgets the clip")
        MainActor.assumeIsolated { XCTAssertTrue(HeldState.view === otherView, "the other presenter keeps its hold") }
        p.finishTeardown()
        for view in views { XCTAssertNil(view.superview) }
    }
}
#endif
