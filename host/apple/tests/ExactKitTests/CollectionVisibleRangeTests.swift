import Foundation
import XCTest
@testable import ExactKit
@testable import ExactCollections
@testable import ExactCore
#if os(macOS)
import AppKit
#elseif os(iOS)
import UIKit
#endif

/// `visiblerangechange` on Apple hosts (expo/exact#3127): quiet travel stays
/// silent inside a row (0 FFI feedback calls, 0 action commits), crosses a row
/// boundary immediately, and updates on data changes.
final class CollectionVisibleRangeTests: XCTestCase {
    func testWindowVisibleRangeDecodingAndQuietBounds() throws {
        let json = #"{"ops":[{"op":"collections","items":[{"view":1,"revision":1,"scrollSequence":1,"totalExtent":680000,"count":4000,"pending":false,"window":{"built":[0,2550],"retire":[170,2380],"reveal":[0,680000],"edges":[170,679830],"margin":[850,850],"mask":0,"leadSeconds":0.25,"maxLead":1700,"visibleRange":[0,170],"visibleRangeMask":3},"rows":[]}]}]}"#
        let batch = Batch.decode(Data(json.utf8))
        XCTAssertNil(batch.error)
        let window = try XCTUnwrap(batch.ops.first?.collections?.first?.window)
        XCTAssertEqual(window.visibleRange, [0, 170])
        XCTAssertEqual(window.visibleRangeMask, 3)
        // Strict open interval (0, 170): quiet inside, owes at both boundaries.
        XCTAssertTrue(window.owesVisibleRange(offset: 0, port: 850, extent: 680000, paddingStart: 0, paddingEnd: 0))
        XCTAssertFalse(window.owesVisibleRange(offset: 1, port: 850, extent: 680000, paddingStart: 0, paddingEnd: 0))
        XCTAssertFalse(window.owesVisibleRange(offset: 169.5, port: 850, extent: 680000, paddingStart: 0, paddingEnd: 0))
        XCTAssertTrue(window.owesVisibleRange(offset: 170, port: 850, extent: 680000, paddingStart: 0, paddingEnd: 0))
    }

    #if os(macOS)
    func testMacOSVisibleRangeStaysQuietInsideRowAndFiresOnBoundaryAndDataChange() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "visible-range-mac")
        defer { session.destroy() }
        let p = session.presenter
        // 400 x 440 -> 40 pt header + 400 pt list port (= 4 rows of 100 pt).
        XCTAssertNil(session.boot(plan: try fixturePlan("VISIBLE_RANGE"), size: CGSize(width: 400, height: 440)).error)
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 440),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        defer { window.close() }
        p.viewport.frame = window.contentView!.bounds
        let list = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "grid" })
        list.scroll?.scrollerStyle = .overlay
        waitFor("initial visible range window") {
            p.viewport.layoutSubtreeIfNeeded()
            p.settlePump()
            p.listHost.changed(list.id, user: false)
            p.listHost.flushIfNeeded()
            return p.listHost.snapshot(list.id)?.window != nil
        }

        let status = { () -> String in
            p.views.values.first { $0.props["testId"] == "status" }?.props["text"] ?? ""
        }
        XCTAssertEqual(status(), "0:4:1")
        XCTAssertEqual(p.listHost.snapshot(list.id)?.window?.visibleRange, [-100, 0])
        XCTAssertEqual(p.listHost.snapshot(list.id)?.window?.visibleRangeMask, 1)

        let clip = try XCTUnwrap(list.scroll?.contentView)

        // Move 1 pt: row 4 enters -> (0, 5), call #2, quiet band becomes (0, 100).
        clip.scroll(to: NSPoint(x: 0, y: 1))
        p.listHost.changed(list.id, user: true)
        p.listHost.flushIfNeeded()
        waitFor("cross into row 4") {
            p.settlePump()
            return status() == "0:5:2" && p.listHost.snapshot(list.id)?.window?.visibleRange == [0, 100]
        }
        XCTAssertEqual(status(), "0:5:2")
        XCTAssertEqual(p.listHost.snapshot(list.id)?.window?.visibleRange, [0, 100])
        XCTAssertEqual(p.listHost.snapshot(list.id)?.window?.visibleRangeMask, 3)

        // Verify quiet travel inside (0, 100): ZERO feedback calls and ZERO action dispatches!
        var quietFeedbacks = 0
        let origFeedback = p.listHost.onFeedback
        p.listHost.onFeedback = { quietFeedbacks += 1; origFeedback?($0) }
        defer { p.listHost.onFeedback = origFeedback }

        for y in stride(from: 5.0, through: 95.0, by: 10.0) {
            clip.scroll(to: NSPoint(x: 0, y: y))
            p.listHost.changed(list.id, user: true)
            p.listHost.flushIfNeeded()
        }
        XCTAssertEqual(quietFeedbacks, 0, "sub-row scroll inside (0, 100) must stay quiet with 0 FFI feedback calls")
        XCTAssertEqual(status(), "0:5:2")

        // Cross row 0's end at y = 100: quiet travel breaks immediately -> (1, 5), call #3.
        clip.scroll(to: NSPoint(x: 0, y: 100))
        p.listHost.changed(list.id, user: true)
        p.listHost.flushIfNeeded()
        waitForMainQueue("cross out of row 0")
        XCTAssertGreaterThan(quietFeedbacks, 0)
        XCTAssertEqual(status(), "1:5:3")

        // Data change: clear list to 0 items -> (0, 0).
        let clear = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "clear" })
        p.press(clear.id)
        p.viewport.layoutSubtreeIfNeeded()
        p.listHost.flushIfNeeded()
        waitForMainQueue("clear data change")
        p.listHost.flushIfNeeded()
        waitForMainQueue("clear visible range report")
        XCTAssertTrue(status().hasPrefix("0:0:"), "expected 0:0:*, got \(status())")
    }
    #endif

    #if os(iOS)
    func testIOSVisibleRangeStaysQuietInsideRowAndFiresOnBoundaryAndDataChange() throws {
        let session = ExactApp.shared.makeSession(label: "visible-range-ios")
        defer { session.destroy() }
        let p = session.presenter
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 440))
        defer { window.isHidden = true }
        window.addSubview(p.viewport)
        p.viewport.frame = window.bounds
        window.makeKeyAndVisible()
        XCTAssertNil(session.boot(plan: try fixturePlan("VISIBLE_RANGE"), size: window.bounds.size).error)
        window.layoutIfNeeded()
        p.scrollPump.settle()
        waitForMainQueue("initial iOS visible range settle")

        let status = { () -> String in
            p.views.values.first { $0.props["testId"] == "status" }?.props["text"] ?? ""
        }
        XCTAssertEqual(status(), "0:4:1")

        let list = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "grid" })
        let scroll = try XCTUnwrap(list.scrollView)
        waitFor("initial iOS visible range window") {
            window.layoutIfNeeded()
            p.listHost.changed(list.id, user: false)
            p.scrollPump.settle()
            return p.listHost.snapshot(list.id)?.window != nil
        }
        XCTAssertEqual(p.listHost.snapshot(list.id)?.window?.visibleRange, [-100, 0])
        XCTAssertEqual(p.listHost.snapshot(list.id)?.window?.visibleRangeMask, 1)

        // Move 1 pt: row 4 enters -> (0, 5), call #2, quiet band becomes (0, 100).
        scroll.contentOffset.y = 1
        p.listHost.changed(list.id, user: true)
        waitFor("iOS cross into row 4") { !session.ownerInFlight && status() == "0:5:2" }
        XCTAssertEqual(status(), "0:5:2")
        XCTAssertEqual(p.listHost.snapshot(list.id)?.window?.visibleRange, [0, 100])
        XCTAssertEqual(p.listHost.snapshot(list.id)?.window?.visibleRangeMask, 3)

        // Sub-row scroll inside (0, 100) stays quiet (0 FFI calls, 0 action calls).
        var quietFeedbacks = 0
        let origFeedback = p.listHost.onFeedback
        p.listHost.onFeedback = { quietFeedbacks += 1; origFeedback?($0) }
        defer { p.listHost.onFeedback = origFeedback }

        for y in stride(from: 5.0, through: 95.0, by: 10.0) {
            scroll.contentOffset.y = CGFloat(y)
            p.listHost.changed(list.id, user: true)
        }
        XCTAssertEqual(quietFeedbacks, 0, "iOS sub-row scroll must stay quiet with 0 FFI calls")
        XCTAssertEqual(status(), "0:5:2")

        // Cross y = 100 -> immediately breaks quiet travel and fires (1, 5), call #3.
        scroll.contentOffset.y = 100
        p.listHost.changed(list.id, user: true)
        waitFor("iOS cross out of row 0") { !session.ownerInFlight && status() == "1:5:3" }
        XCTAssertGreaterThan(quietFeedbacks, 0)
        XCTAssertEqual(status(), "1:5:3")

        // Data change: clear list -> (0, 0).
        let clear = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "clear" })
        p.press(clear.id)
        waitFor("iOS clear data change") {
            window.layoutIfNeeded()
            p.scrollPump.settle()
            return !session.ownerInFlight && status().hasPrefix("0:0:")
        }
        XCTAssertTrue(status().hasPrefix("0:0:"), "expected 0:0:*, got \(status())")
    }
    #endif
}
