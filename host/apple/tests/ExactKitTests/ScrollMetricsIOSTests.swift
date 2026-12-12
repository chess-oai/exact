#if os(iOS)
import UIKit
import XCTest
import ExactCore
@testable import ExactCollections
@testable import ExactKit

/// LLP 1051.000 D1, #2785 item 4: `scrollMetrics(id)` on iOS answers for any mounted,
/// visible scrollport, agrees with `scroll=`, handles virtualized lists without mounting
/// extra rows, and rejects non-scrollports, replaced elements, and hidden targets.
@MainActor
final class ScrollMetricsIOSTests: XCTestCase {
    private var window: UIWindow?
    private var session: ExactSession?

    override func tearDown() {
        window?.isHidden = true
        session?.destroy()
        window = nil
        session = nil
    }

    private func slots(of session: ExactSession) throws -> [String: Any] {
        let obj = try JSONSerialization.jsonObject(with: Data(session.runtime.agent("{\"op\":\"state\"}").utf8))
        let state = try XCTUnwrap(obj as? [String: Any])
        return try XCTUnwrap(state["slots"] as? [String: Any])
    }

    private func nums(_ slots: [String: Any], _ key: String) throws -> [Double] {
        try XCTUnwrap(slots[key] as? [NSNumber]).map(\.doubleValue)
    }

    private func assertNums(_ actual: [Double], _ expected: [Double], accuracy: Double = 0.5, _ message: String = "", file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(actual.count, expected.count, message, file: file, line: line)
        for (a, e) in zip(actual, expected) {
            XCTAssertEqual(a, e, accuracy: accuracy, message, file: file, line: line)
        }
    }

    func testScrollMetricsEndToEndAcrossScrollportsVirtualListAndResize() throws {
        let session = ExactApp.shared.makeSession(label: "scroll-metrics-ios")
        self.session = session
        let p = session.presenter
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 600))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        self.window = window

        let boot = session.boot(plan: try fixturePlan("SCROLL_METRICS"), size: window.bounds.size)
        XCTAssertNil(boot.error, "boot failed: \(boot.error ?? "")")
        p.viewport.layoutIfNeeded()

        // Boot `resize=` read the triggering layout before Swift applied the first batch.
        var s = try slots(of: session)
        assertNums(try nums(s, "resizedFeed"), [0, 320, 600, 320, 100], "boot resize= metrics")

        let readBtn = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "read" })
        let feedNode = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "feed" })
        let horizNode = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "horiz" })
        let vlistNode = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "vlist" })
        let rowsBefore = p.listHost.entries[vlistNode.id]?.snapshot.rows.count ?? 0

        p.onPress?(readBtn.id)
        s = try slots(of: session)
        let rowsAfter = p.listHost.entries[vlistNode.id]?.snapshot.rows.count ?? 0

        XCTAssertEqual(rowsAfter, rowsBefore, "scrollMetrics must not mount extra virtual rows")
        XCTAssertLessThan(rowsAfter, 50)
        assertNums(try nums(s, "feed"), [0, 0, 320, 600, 320, 100], "vertical scroll before first scroll")
        assertNums(try nums(s, "horiz"), [0, 0, 500, 80, 200, 80], "horizontal scroll before first scroll")
        assertNums(try nums(s, "fit"), [0, 0, 200, 100, 200, 100], "fitting scroll")
        assertNums(try nums(s, "autoBox"), [0, 0, 200, 240, 200, 60], "overflow-y:auto box")
        assertNums(try nums(s, "hiddenBox"), [0, 0, 200, 300, 200, 80], "overflow:hidden box")
        assertNums(try nums(s, "bordered"), [0, 0, 300, 400, 180, 80], "bordered padding-box scrollport")
        assertNums(try nums(s, "vlist"), [0, 0, 200, 160000, 200, 120], "virtualized list full extent")
        let editor = try nums(s, "editor")
        XCTAssertEqual(editor.count, 6, "mounted textarea still answers")
        XCTAssertGreaterThan(editor[3], editor[5], "overflowing textarea scrollHeight > clientHeight")
        assertNums(try nums(s, "visNested"), [0, 0, 100, 150, 100, 50], "visibility:visible inside visibility:hidden")
        assertNums(try nums(s, "popFeed"), [], "closed popover scrollport answers none")
        let nones = try XCTUnwrap(s["nones"] as? [Bool])
        XCTAssertEqual(nones, Array(repeating: true, count: 9), "non-scrollports, replaced, hidden, closed dialog answer none")

        // Scroll feed vertically, horiz horizontally, and vlist; verify exact agreement with `scroll=`.
        let feedScroll = try XCTUnwrap(feedNode.scrollView)
        feedScroll.setContentOffset(CGPoint(x: 0, y: 140), animated: false)
        feedNode.scrollViewDidScroll(feedScroll)
        feedNode.sendScrollEvent()

        let horizScroll = try XCTUnwrap(horizNode.scrollView)
        horizScroll.setContentOffset(CGPoint(x: 120, y: 0), animated: false)
        horizNode.scrollViewDidScroll(horizScroll)
        horizNode.sendScrollEvent()

        let vlistScroll = try XCTUnwrap(vlistNode.scrollView)
        vlistScroll.setContentOffset(CGPoint(x: 0, y: 400), animated: false)
        vlistNode.scrollViewDidScroll(vlistScroll)
        vlistNode.sendScrollEvent()

        p.onPress?(readBtn.id)
        s = try slots(of: session)
        assertNums(try nums(s, "feedEvent"), [0, 140, 320, 600, 320, 100], "feed scroll= event")
        assertNums(try nums(s, "feedInside"), try nums(s, "feedEvent"), "scrollMetrics inside feed scroll=")
        assertNums(try nums(s, "feed"), try nums(s, "feedEvent"), "scrollMetrics after feed scroll")
        assertNums(try nums(s, "horizEvent"), [120, 0, 500, 80, 200, 80], "horiz scroll= event")
        assertNums(try nums(s, "horizInside"), try nums(s, "horizEvent"), "scrollMetrics inside horiz scroll=")
        assertNums(try nums(s, "horiz"), try nums(s, "horizEvent"), "scrollMetrics after horiz scroll")
        assertNums(try nums(s, "vlistEvent"), [0, 400, 200, 160000, 200, 120], "vlist scroll= event")
        assertNums(try nums(s, "vlistInside"), try nums(s, "vlistEvent"), "scrollMetrics inside vlist scroll=")
        assertNums(try nums(s, "vlist"), try nums(s, "vlistEvent"), "scrollMetrics after vlist scroll")

        // Resizing the session updates `resize=` metrics to the new triggering layout.
        session.resize(CGSize(width: 440, height: 600))
        s = try slots(of: session)
        assertNums(try nums(s, "resizedFeed"), [140, 440, 600, 440, 100], "post-resize resize= metrics")
    }

    func testReachInsetsDormantScrollerAndDirectNonScrollportGuards() throws {
        let p = Presenter()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        self.window = window

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "scroll", "handlers": ["scroll"], "style": ["overflow_x": "auto", "overflow_y": "scroll"]],
            ["op": "create", "id": 3, "kind": "image", "style": ["overflow_y": "auto"]],
            ["op": "create", "id": 4, "kind": "view"],
            ["op": "create", "id": 5, "kind": "view", "props": ["swipeContent": "body", "swipeTrailing": "delete"], "style": ["overflow_x": "scroll", "overflow_y": "hidden"]],
            ["op": "create", "id": 6, "kind": "view", "props": ["id": "body"]],
            ["op": "create", "id": 7, "kind": "button", "handlers": ["press"], "props": ["id": "delete", "accessibilityLabel": "Delete"]],
            ["op": "children", "id": 5, "ids": [6, 7]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 400],
            ["op": "frame", "id": 2, "x": 0, "y": 40, "w": 300, "h": 200],
            ["op": "content", "id": 2, "w": 800, "h": 1000],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 100, "h": 100],
            ["op": "frame", "id": 4, "x": 0, "y": 0, "w": 100, "h": 100],
            ["op": "frame", "id": 5, "x": 0, "y": 240, "w": 200, "h": 90],
            ["op": "frame", "id": 6, "x": 0, "y": 0, "w": 200, "h": 90],
            ["op": "frame", "id": 7, "x": 200, "y": 0, "w": 90, "h": 90],
            ["op": "content", "id": 5, "w": 290, "h": 90],
        ]))

        let node = try XCTUnwrap(p.views[2]), sv = try XCTUnwrap(node.scroll)
        let reach = UIEdgeInsets(top: 40, left: 0, bottom: 0, right: 0)
        node.setReach(reach)
        ScrollInsetsIOS.write(sv, in: window, terms: .init(reach: [40, 0, 0, 0], reserved: [40, nil, nil, nil]), rows: .init())

        var lastEvent: [Double]?
        p.onScroll = { id, values in if id == 2 { lastEvent = values } }
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["scrollLeft": "75", "scrollTop": "120"]]]))
        node.sendScrollEvent()
        let got = try XCTUnwrap(p.scrollMetrics(2))
        assertNums(got, [75, 120, 800, 1000, 300, 200], "reached scroller metrics")
        assertNums(try XCTUnwrap(lastEvent), got, "reached scroll= matches scrollMetrics")

        // Dormant swipe-owner scroller answers without materializing a UIScrollView.
        let dormant = try XCTUnwrap(p.views[5])
        XCTAssertTrue(dormant.scrollDormant)
        assertNums(try XCTUnwrap(p.scrollMetrics(5)), [0, 0, 290, 90, 200, 90], "dormant scroller metrics")
        XCTAssertTrue(dormant.scrollDormant, "reading scrollMetrics leaves dormant scroller dormant")
        XCTAssertNil(dormant.scroll, "reading scrollMetrics materializes no scroll view")

        // Replaced element, non-scrolling box, hidden, and detached nodes answer nil.
        XCTAssertNil(p.scrollMetrics(3), "image overflow=auto is not a scrollport")
        XCTAssertNil(p.scrollMetrics(4), "plain view is not a scrollport")
        XCTAssertNil(p.scrollMetrics(999), "unmounted view answers nil")
        node.isHidden = true
        XCTAssertNil(p.scrollMetrics(2), "hidden view answers nil")
    }
}
#endif
