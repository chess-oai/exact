// Where a wheel event goes.
//
// This target exists for one class of defect: a host routing decision that
// no other check in this repository can see. The six checks compile and run
// Rust; the agent's wheel
// carries a delta and no gesture phase; a screenshot shows a stretched rubber
// band and a scrolled pane as the same picture. So a lift dropped before
// AppKit could see it — the zero-delta `.ended` that ends every trackpad
// scroll — left a band stretched forever, passed every check, drove
// perfectly under the agent, and was found by a person scrolling.
//
// `ChainingScrollView.routing` is a pure function of the event and the
// geometry. Its assertions need no window or clock. Presenter fixtures
// also check hit testing, wheel delivery and overflow changes in a window;
// their wheels use the agent's synchronous delivery seam.
//
// @ref LLP 1033 D4a, LLP 1010 (nested chaining), `rules/RULES.md` §Loop shape
#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit
@testable import ExactCollections

final class ScrollRoutingTests: XCTestCase {
    func testAScrollNodeStartingHiddenChangesOverflowWithoutLosingChildren() throws {
        try overflowLifecycle(starting: "hidden", other: "visible")
    }

    func testAScrollNodeStartingVisibleChangesOverflowWithoutLosingChildren() throws {
        try overflowLifecycle(starting: "visible", other: "hidden")
    }

    /// A gesture a scroller passes on has somewhere to go on an axis where a
    /// scroll view around it has a range: another `scroll` node, the viewport
    /// once its document overflows, or an embedder's scroll view, whose
    /// content insets count. A pane that contains the axis with nothing to
    /// scroll, and a dialog's backdrop, end the search: nothing beyond them
    /// would get the gesture.
    func testChainDestinationsFollowTheEnclosingScrollRanges() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "scroll-chain")
        defer { session.destroy() }
        let p = session.presenter
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let embedder = NSScrollView(frame: NSRect(x: 0, y: 0, width: 400, height: 300))
        embedder.automaticallyAdjustsContentInsets = false
        window.contentView = embedder
        p.viewport.frame = embedder.contentView.bounds
        embedder.documentView = p.viewport
        defer { window.close() }
        let paneStyle = ["overflow_x": "scroll", "overflow_y": "scroll", "scrollbar_width": "none"]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "scroll", "style": ["overflow_x": "scroll", "overflow_y": "scroll"]],
            ["op": "create", "id": 3, "kind": "scroll", "style": paneStyle],
            ["op": "create", "id": 4, "kind": "scroll", "style": ["overflow_x": "scroll", "overflow_y": "scroll"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "children", "id": 3, "ids": [4]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 300],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 160, "h": 120],
            ["op": "frame", "id": 3, "x": 170, "y": 0, "w": 200, "h": 220],
            ["op": "frame", "id": 4, "x": 0, "y": 0, "w": 160, "h": 120],
            ["op": "content", "id": 2, "w": 320, "h": 360],
            ["op": "content", "id": 3, "w": 200, "h": 460],
            ["op": "content", "id": 4, "w": 320, "h": 360]]))
        let standalone = try XCTUnwrap(p.views[2]?.scroll)
        let nested = try XCTUnwrap(p.views[4]?.scroll)
        XCTAssertFalse(standalone.extent.chains(.horizontal, 1))
        XCTAssertFalse(standalone.extent.chains(.vertical, 1))
        XCTAssertFalse(nested.extent.chains(.horizontal, 1))
        XCTAssertTrue(nested.extent.chains(.vertical, 1))

        embedder.contentInsets = NSEdgeInsets(top: 0, left: 0, bottom: 20, right: 0)
        XCTAssertLessThanOrEqual(p.viewport.frame.height, embedder.contentView.bounds.height)
        XCTAssertFalse(standalone.extent.chains(.horizontal, 1))
        XCTAssertTrue(standalone.extent.chains(.vertical, 1))
        embedder.contentInsets = NSEdgeInsetsZero

        p.apply(wireBatch([["op": "frame", "id": 1, "x": 0, "y": 0, "w": 600, "h": 600]]))
        XCTAssertTrue(standalone.extent.chains(.horizontal, 1))
        XCTAssertTrue(standalone.extent.chains(.vertical, 1))
        XCTAssertTrue(nested.extent.chains(.horizontal, 1))
        var containedStyle = paneStyle
        containedStyle["overscroll_behavior_x"] = "contain"
        p.apply(wireBatch([["op": "style", "id": 3, "style": containedStyle]]))
        let pane = try XCTUnwrap(p.views[3]?.scroll)
        XCTAssertTrue(pane.containX)
        XCTAssertEqual(pane.extent.maxX, 0)
        XCTAssertFalse(nested.extent.chains(.horizontal, 1))
        XCTAssertTrue(nested.extent.chains(.vertical, 1))

        p.dialogs.painted = true
        p.apply(wireBatch([
            ["op": "create", "id": 5, "kind": "view", "props": ["semanticTag": "dialog"]],
            ["op": "children", "id": 3, "ids": []], ["op": "children", "id": 5, "ids": [4]],
            ["op": "children", "id": 1, "ids": [2, 3, 5]],
            ["op": "frame", "id": 5, "x": 0, "y": 0, "w": 240, "h": 180]]))
        let dialog = try XCTUnwrap(p.views[5])
        XCTAssertTrue(nested.extent.chains(.horizontal, 1))
        XCTAssertTrue(nested.extent.chains(.vertical, 1))
        p.dialogs.show(dialog)
        XCTAssertTrue(p.dialogs.active === dialog)
        XCTAssertTrue(dialog.superview is DialogBackdrop)
        XCTAssertFalse(nested.extent.chains(.horizontal, 1))
        XCTAssertFalse(nested.extent.chains(.vertical, 1))
    }

    private func overflowLifecycle(starting initial: String, other: String) throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "scroll-overflow")
        defer { session.destroy() }
        let p = session.presenter
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        defer { window.close() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "scroll", "overflow_x": "hidden"]],
            ["op": "create", "id": 2, "kind": "scroll", "style": ["overflow_x": initial, "overflow_y": initial]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "create", "id": 4, "kind": "view"],
            ["op": "children", "id": 2, "ids": [3, 4]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 300],
            ["op": "frame", "id": 2, "x": 40, "y": 40, "w": 200, "h": 160],
            ["op": "frame", "id": 3, "x": 10, "y": 10, "w": 100, "h": 30],
            ["op": "frame", "id": 4, "x": 10, "y": 180, "w": 100, "h": 40],
            ["op": "content", "id": 1, "w": 400, "h": 1000],
            ["op": "content", "id": 2, "w": 200, "h": 600]]))
        let root = try XCTUnwrap(p.views[1]), port = try XCTUnwrap(p.views[2])
        let outer = try XCTUnwrap(root.scroll)
        let inside = try XCTUnwrap(p.views[3]), outside = try XCTUnwrap(p.views[4])
        let frames = [inside.frame, outside.frame]
        let wheel = try XCTUnwrap(NSEvent(cgEvent: try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .line, wheelCount: 1, wheel1: -1, wheel2: 0, wheel3: 0))))
        func hit(_ point: NSPoint) throws -> NSView {
            try XCTUnwrap(root.hitTest(try XCTUnwrap(root.superview).convert(point, from: port)))
        }
        var previous: ChainingScrollView?
        // Every directed transition, including recreation after each non-scrolling mode.
        for (index, overflow) in [initial, other, "scroll", initial, "scroll", other, initial, "auto", other, "auto", initial].enumerated() {
            let context = "starting \(initial), step \(index): \(overflow)"
            if index > 0 {
                // Geometry is unchanged: the host must reuse the content extent it already received.
                p.apply(wireBatch([["op": "style", "id": 2, "style": ["overflow_x": overflow, "overflow_y": overflow]]]))
            }
            p.viewport.layoutSubtreeIfNeeded()
            outer.contentView.scroll(to: .zero)
            XCTAssertTrue(p.views[3] === inside && p.views[4] === outside, context)
            XCTAssertEqual([inside.frame, outside.frame], frames, context)
            XCTAssertTrue(inside.superview === port.container && outside.superview === port.container, context)
            XCTAssertEqual(port.container.subviews.compactMap { ($0 as? NodeView)?.id }, [3, 4], context)
            XCTAssertEqual(port.clipsToBounds, overflow == "hidden", context)
            XCTAssertEqual(port.layer?.masksToBounds, overflow == "hidden", context)
            XCTAssertTrue(try hit(NSPoint(x: 20, y: 20)) === inside, context)
            XCTAssertTrue(try hit(NSPoint(x: 20, y: 190)) === (overflow == "visible" ? outside as NSView : outer), context)
            let wheelTarget = try hit(NSPoint(x: 20, y: 20))
            if overflow == "scroll" || overflow == "auto" {
                let scroll = try XCTUnwrap(port.scroll, context)
                XCTAssertFalse(scroll === previous, "a removed scroller is recreated: \(context)")
                XCTAssertTrue(scroll.superview === port, context)
                XCTAssertTrue(scroll.documentView === port.container, context)
                XCTAssertTrue(scroll.contentView.clipsToBounds, context)
                XCTAssertTrue(scroll.scrollsX && scroll.scrollsY, context)
                XCTAssertTrue(scroll.hasHorizontalScroller && scroll.hasVerticalScroller, context)
                XCTAssertEqual(scroll.documentView?.frame.height, 600, context)
                XCTAssertEqual(scroll.contentView.bounds.origin, .zero, context)
                XCTAssertTrue(p.scrollers.contains(port.id), context)
                atOnce { wheelTarget.scrollWheel(with: wheel) }
                XCTAssertEqual(scroll.contentView.bounds.minY, scroll.verticalLineScroll, context)
                XCTAssertEqual(outer.contentView.bounds.minY, 0, context)
                previous = scroll
            } else {
                XCTAssertNil(port.scroll, context)
                XCTAssertFalse(p.scrollers.contains(port.id), context)
                XCTAssertNil(previous?.superview, context)
                XCTAssertTrue(previous?.documentView?.subviews.isEmpty ?? true, context)
                XCTAssertFalse(port.subviews.contains { $0 is NSScrollView }, context)
                atOnce { wheelTarget.scrollWheel(with: wheel) }
                XCTAssertEqual(outer.contentView.bounds.minY, outer.verticalLineScroll, context)
            }
        }
    }

    func testEmptyScrollPortDeliversPointerPressAndCancellableWheel() throws {
        _ = NSApplication.shared
        clicksArriveAsInTheKeyWindow()
        for (kind, axis, width, height) in [("view", "y", 300, 60), ("view", "x", 60, 240), ("view", "y", 300, 240), ("view", "y", 300, 480), ("list", "y", 0, 0)] {
            let session = ExactApp.shared.makeSession(label: "empty-scroll")
            defer { session.destroy() }
            let p = session.presenter
            let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 240), styleMask: [.titled], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.contentView = p.viewport
            defer { window.close() }
            p.apply(wireBatch([
                ["op": "collections", "items": kind == "list" ? [["view": 2, "revision": 1, "scrollSequence": 0, "count": 0, "totalExtent": 0, "rows": []]] : []],
                ["op": "create", "id": 1, "kind": "view"],
                ["op": "create", "id": 2, "kind": kind, "style": ["overflow_" + axis: "scroll"]],
                ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 240],
                ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 300, "h": 240],
                ["op": "content", "id": 2, "w": width, "h": height]]))
            let outer = try XCTUnwrap(p.views[1]), port = try XCTUnwrap(p.views[2])
            if kind == "list" { XCTAssertTrue(p.listHost.owns(2)) }
            window.orderFrontRegardless()
            var heard: [String] = []
            p.onPointer = { id, kind, _ in heard.append("\(kind == .down ? "down" : kind == .up ? "up" : "move") \(id)") }
            p.onPress = { heard.append("press \($0)") }
            for target in [outer, port] {
                outer.handlers = []; port.handlers = []
                target.handlers = ["pointerdown", "pointermove", "pointerup", "press"]
                heard = []
                for (type, y) in [(NSEvent.EventType.leftMouseDown, 150.0), (.leftMouseDragged, 151.0), (.leftMouseUp, 151.0)] {
                    let point = port.convert(NSPoint(x: 100, y: y), to: nil)
                    window.sendEvent(try XCTUnwrap(NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                        windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1)))
                }
                XCTAssertEqual(heard, ["down \(target.id)", "move \(target.id)", "up \(target.id)", "press \(target.id)"], "\(kind) \(axis) \(width)x\(height)")
                XCTAssertNil(p.pointerHeld)
            }
            if height > 240 {
                // The empty area is the scroll view's own hit: the wheel scrolls it there, and the node's
                // `wheel` listener hears it first and can prevent it.
                let scroll = try XCTUnwrap(port.scroll)
                let point = port.convert(NSPoint(x: 100, y: 150), to: nil)
                XCTAssertTrue(window.contentView?.hitTest(point) === scroll)
                port.handlers = ["wheel"]
                var wheels: [UInt32] = [], prevent = false
                p.onClipboard = { [unowned p] id, kind, _ in
                    guard kind == 37 else { return }
                    wheels.append(id)
                    if prevent { p.defaultPrevented = true }
                }
                XCTAssertTrue(atOnce { Agent.wheel([(0, 0, 10)], gesture: false, at: point, in: window, flags: []) })
                XCTAssertEqual(wheels, [port.id])
                XCTAssertEqual(scroll.contentView.bounds.minY, 10)

                prevent = true
                XCTAssertTrue(atOnce { Agent.wheel([(0, 0, 10)], gesture: false, at: point, in: window, flags: []) })
                XCTAssertEqual(wheels, [port.id, port.id])
                XCTAssertEqual(scroll.contentView.bounds.minY, 10)
                // A lift (CGScrollPhase 4) has no move to prevent: it goes on to the scroll view, which a gesture's end needs.
                let handled = scroll.wheelAt
                XCTAssertTrue(atOnce { Agent.wheel([(4, 0, 0)], gesture: true, at: point, in: window, flags: []) })
                XCTAssertEqual(wheels, [port.id, port.id, port.id])
                XCTAssertGreaterThan(scroll.wheelAt, handled)
            }
        }
    }

    func testEmptyScrollPortKeepsTheMouseTargetWhenPointerDownHidesOverflow() throws {
        _ = NSApplication.shared
        clicksArriveAsInTheKeyWindow()
        let session = ExactApp.shared.makeSession(label: "removed-scroll")
        defer { session.destroy() }
        let p = session.presenter
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 240), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        defer { window.close() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["pointerdown", "pointermove", "pointerup"], "style": ["overflow_y": "scroll"]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 240],
            ["op": "content", "id": 1, "w": 300, "h": 60]]))
        let port = try XCTUnwrap(p.views[1])
        weak var removed = port.scroll
        window.orderFrontRegardless()
        var heard: [String] = []
        p.onPointer = { _, kind, _ in
            heard.append(kind == .down ? "down" : kind == .up ? "up" : "move")
            if kind == .down { port.applyStyle(["overflow_x": .string("hidden"), "overflow_y": .string("hidden")]) }
        }
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseDragged, .leftMouseUp] {
            let point = port.convert(NSPoint(x: 100, y: 150), to: nil)
            window.sendEvent(try XCTUnwrap(NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1)))
        }
        XCTAssertNil(port.scroll)
        XCTAssertEqual(heard, ["down", "move", "up"])
        XCTAssertNil(p.pointerHeld)
        XCTAssertNil(p.pointerSource)
        XCTAssertNil(removed?.superview, "the obsolete mouse target leaves after release")
    }

    /// The T3 Code clone's abort on a thread change under a press on its
    /// timeline's empty area (X87): a batch replaces the panel the scroll
    /// node is in, and the node is freed. AppKit asks the scroll view to
    /// leave as it frees the node (`-[NSView _finalize]`); one that stayed
    /// would reach its own dealloc with a superview, which AppKit raises.
    /// With no node hearing the pointer the node is freed in the batch;
    /// with an ancestor that does, at the up that ends the hold. AppKit's
    /// calls are made directly, as `GesturePrecedenceMacTests` makes them:
    /// a test's window ordered in keeps the removed views past the batch.
    func testAnEmptyScrollPortFreedUnderAPressGoesWithItsNode() throws {
        _ = NSApplication.shared
        clicksArriveAsInTheKeyWindow()
        for hears in [false, true] {
            let session = ExactApp.shared.makeSession(label: "freed-scroll")
            defer { session.destroy() }
            let p = session.presenter
            let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 240), styleMask: [.titled], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.contentView = p.viewport
            defer { window.close() }
            weak var node: NodeView?
            weak var scroll: ChainingScrollView?
            var point = NSPoint.zero
            autoreleasepool {
                p.apply(wireBatch([
                    ["op": "create", "id": 1, "kind": "view", "handlers": hears ? ["pointerdown", "pointerup"] : []],
                    ["op": "create", "id": 2, "kind": "view"],
                    ["op": "create", "id": 3, "kind": "view", "style": ["overflow_y": "scroll"]],
                    ["op": "children", "id": 2, "ids": [3]], ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
                    ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 240],
                    ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 300, "h": 240],
                    ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 300, "h": 240],
                    ["op": "content", "id": 3, "w": 300, "h": 60]]))
                node = p.views[3]
                scroll = node?.scroll
                // The empty port, below its 60 points of content.
                point = node?.convert(NSPoint(x: 100, y: 150), to: nil) ?? .zero
            }
            var heard: [String] = []
            p.onPointer = { id, kind, _ in heard.append("\(kind == .down ? "down" : kind == .up ? "up" : "move") \(id)") }
            p.onPress = { heard.append("press \($0)") }
            func event(_ type: NSEvent.EventType) throws -> NSEvent {
                try XCTUnwrap(NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1))
            }
            func hit() throws -> NSView { try XCTUnwrap(p.viewport.hitTest(try XCTUnwrap(p.viewport.superview).convert(point, from: nil))) }
            try autoreleasepool {
                let pressed = try hit()
                XCTAssertTrue(pressed === scroll, "the empty port's hit is its scroll view")
                pressed.mouseDown(with: try event(.leftMouseDown))
            }
            // The batch a key starts while the button is held (thread.jump):
            // another panel, and the scroll node's destroyed.
            autoreleasepool {
                p.apply(wireBatch([
                    ["op": "create", "id": 4, "kind": "view"],
                    ["op": "create", "id": 5, "kind": "button", "handlers": ["press"]],
                    ["op": "children", "id": 4, "ids": [5]], ["op": "children", "id": 1, "ids": [4]],
                    ["op": "destroy", "id": 3], ["op": "destroy", "id": 2],
                    ["op": "frame", "id": 4, "x": 0, "y": 0, "w": 300, "h": 240],
                    ["op": "frame", "id": 5, "x": 0, "y": 0, "w": 300, "h": 240]]))
            }
            XCTAssertEqual(node == nil, !hears, "only a hold keeps the node the button went down on")
            XCTAssertEqual(scroll == nil, !hears)
            // No up for that press: AppKit sends it to no view, the one
            // pressed having left the window. The next click is on the new
            // panel, and its up ends a hold.
            try autoreleasepool {
                let button = try hit()
                XCTAssertTrue(button === p.views[5])
                button.mouseDown(with: try event(.leftMouseDown))
                button.mouseUp(with: try event(.leftMouseUp))
            }
            XCTAssertNil(node, "the scroll node is freed")
            XCTAssertNil(scroll, "its scroll view went with it")
            XCTAssertEqual(heard, hears ? ["down 1", "up 1", "press 5"] : ["press 5"])
            XCTAssertNil(p.pointerHeld)
            XCTAssertNil(p.pointerSource)
        }
    }

    /// A person's wheel, which AppKit scrolls; `atOnce` is the agent's.
    override func setUp() { ChainingScrollView.appliesAtOnce = false }
    override func tearDown() { ChainingScrollView.appliesAtOnce = ExactEnv.agentMode }
    private func atOnce<T>(_ body: () -> T) -> T {
        ChainingScrollView.appliesAtOnce = true
        defer { ChainingScrollView.appliesAtOnce = false }
        return body()
    }

    /// A scroller with both axes able to move, and 400 points of room on each.
    private func scroller(containX: Bool = false, containY: Bool = false) -> ChainingScrollView {
        let sv = ChainingScrollView(frame: NSRect(x: 0, y: 0, width: 300, height: 300))
        sv.scrollsX = true
        sv.scrollsY = true
        sv.containX = containX
        sv.containY = containY
        return sv
    }

    /// 400 points of travel on each axis, sitting at `origin`; `chainsX` and
    /// `chainsY` put something around it that takes a gesture on that axis.
    private func extent(at origin: NSPoint = .zero, chainsX: Bool = false, chainsY: Bool = false) -> ChainingScrollView.Extent {
        ChainingScrollView.Extent(maxX: 400, maxY: 400, origin: origin) { axis, _ in
            axis == .vertical ? chainsY : chainsX
        }
    }

    /// The regression this file exists for: the lift that ends a trackpad
    /// gesture carries no delta, and a contained scroller must still see it
    /// or AppKit never learns the gesture is over and holds the stretch.
    func testAZeroDeltaLiftReachesAppKitOnAContainedAxis() {
        let sv = scroller(containY: true)
        XCTAssertEqual(sv.routing(dx: 0, dy: 0, phased: true, in: extent(at: NSPoint(x: 0, y: 400))), .appKit)
        // Even sitting past the end, which is where a stretched band is.
        XCTAssertEqual(sv.routing(dx: 0, dy: 0, phased: true, in: extent(at: NSPoint(x: 0, y: -60))), .appKit)
    }

    /// Before a gesture is any scroller's, a delta-less event is not begun at
    /// an `auto` scroller, which may yet pass the gesture to the one around
    /// it (it gets the lift once the gesture is its own: the latch's test);
    /// and it must not become a chained event either.
    func testAZeroDeltaEventIsDroppedWhenNoAxisIsContained() {
        XCTAssertEqual(scroller().routing(dx: 0, dy: 0, phased: true, in: extent()), .drop)
        // And a delta-less event with no phase at all is nobody's.
        XCTAssertEqual(scroller(containY: true).routing(dx: 0, dy: 0, phased: false, in: extent()), .drop)
    }

    /// A contained axis hands a *gesture* to AppKit — its scrolling, its
    /// momentum, and its rubber band — rather than clamping by hand.
    func testAContainedAxisWithRoomGivesAGestureToAppKit() {
        let sv = scroller(containY: true)
        XCTAssertEqual(sv.routing(dx: 0, dy: -50, phased: true, in: extent()), .appKit)
        // At the end of its travel too: that is when the band forms.
        XCTAssertEqual(sv.routing(dx: 0, dy: -50, phased: true, in: extent(at: NSPoint(x: 0, y: 400))), .appKit)
    }

    /// A wheel with no phases is a mouse wheel: AppKit scrolls it, by its own
    /// step, as it scrolls the page (LLP 1115.000 D8.2; it was clamped here
    /// by hand, 40 points a notch). Only the agent's is applied here, at
    /// once, which is what a drive can read back without racing AppKit.
    func testAPhaselessWheelOnAContainedAxisIsAppKitsAndStopsAtItsEnd() {
        let sv = scroller(containY: true)
        XCTAssertEqual(sv.routing(dx: 0, dy: -50, phased: false, in: extent()), .appKit)
        XCTAssertEqual(atOnce { sv.routing(dx: 0, dy: -50, phased: false, in: extent()) }, .here)
        // Still contained: at its end it stops rather than moving the page.
        XCTAssertEqual(sv.routing(dx: 0, dy: -50, phased: false, in: extent(at: NSPoint(x: 0, y: 400))), .drop)
    }

    /// `contain` forbids passing the rest of a gesture to an ancestor, so a
    /// contained axis with nothing to scroll stops the gesture rather than
    /// chaining it.
    func testAContainedAxisWithNoRoomDropsRatherThanChains() {
        let sv = scroller(containY: true)
        let none = ChainingScrollView.Extent(maxX: 0, maxY: 0, origin: .zero)
        XCTAssertEqual(sv.routing(dx: 0, dy: -50, phased: true, in: none), .drop)
    }

    /// LLP 1115.000 D8.2: an `auto` axis with room is scrolled by AppKit, a
    /// trackpad's gesture and a mouse's wheel alike (it was scrolled here by
    /// hand, so it had no rubber band and a wheel step of its own). What
    /// begins at its end still goes to the scroller around it, which
    /// Caltrain's fixture depends on. Under the agent it is applied at once.
    func testAnAutoAxisIsScrolledByAppKitAndChainsOnlyFromItsEnd() {
        let sv = scroller()
        let top = extent(chainsY: true), bottom = extent(at: NSPoint(x: 0, y: 400), chainsY: true)
        for phased in [false, true] {
            XCTAssertEqual(sv.routing(dx: 0, dy: -50, phased: phased, in: top), .appKit, "phased \(phased)")
            XCTAssertEqual(atOnce { sv.routing(dx: 0, dy: -50, phased: phased, in: top) }, .here, "the agent's, phased \(phased)")
            // Scrolled to the bottom, a further downward delta belongs to the page.
            XCTAssertEqual(sv.routing(dx: 0, dy: -50, phased: phased, in: bottom), .chain)
            // And at the top, an upward one does.
            XCTAssertEqual(sv.routing(dx: 0, dy: 50, phased: phased, in: top), .chain)
        }
    }

    /// A trackpad's pull that begins at the end of a scroller with nothing
    /// around it is AppKit's, which bands it as it does any Mac scroll
    /// view's. The agent's own wheel chains there, and only the driver's,
    /// which comes through the window server, bands. A mouse wheel does not
    /// band, and an axis with nothing to scroll has no band to draw.
    func testOnlyAppKitKeepsAnEndPullWithNowhereToChain() {
        let sv = scroller()
        let ends: [(CGFloat, CGFloat)] = [(0, 50), (400, -50)]
        for (offset, delta) in ends {
            for vertical in [false, true] {
                let origin = vertical ? NSPoint(x: 0, y: offset) : NSPoint(x: offset, y: 0)
                let dx = vertical ? 0 : delta, dy = vertical ? delta : 0
                let alone = extent(at: origin)
                let nested = extent(at: origin, chainsX: !vertical, chainsY: vertical)
                XCTAssertEqual(sv.routing(dx: dx, dy: dy, phased: true, in: alone), .appKit)
                XCTAssertEqual(atOnce { sv.routing(dx: dx, dy: dy, phased: true, in: alone) }, .chain)
                XCTAssertEqual(atOnce { sv.routing(dx: dx, dy: dy, phased: true, in: alone, driver: true) }, .appKit)
                XCTAssertEqual(sv.routing(dx: dx, dy: dy, phased: true, in: nested), .chain)
                XCTAssertEqual(sv.routing(dx: dx, dy: dy, phased: false, in: alone), .chain)
            }
        }
        let noVerticalRange = ChainingScrollView.Extent(maxX: 400, maxY: 0, origin: .zero)
        XCTAssertEqual(sv.routing(dx: -10, dy: -50, phased: true, in: noVerticalRange), .chain)
    }

    /// The search for a destination can ask the runtime where Forward goes,
    /// so only the routing it decides runs it: a person's pull from an end,
    /// on that pull's dominant axis.
    func testOnlyAnAppKitEndPullSearchesForADestinationOnItsDominantAxis() {
        var axes: [NSEvent.GestureAxis] = []
        var edge = extent()
        edge.chains = { axis, _ in
            axes.append(axis)
            return false
        }
        var middle = edge, fitting = edge
        middle.origin.y = 200
        fitting.maxY = 0
        let sv = scroller()
        XCTAssertEqual(sv.routing(dx: 0, dy: 50, phased: false, in: edge), .chain)
        XCTAssertEqual(sv.routing(dx: 0, dy: 50, phased: true, in: middle), .appKit)
        XCTAssertEqual(scroller(containY: true).routing(dx: 0, dy: 50, phased: true, in: edge), .appKit)
        XCTAssertEqual(sv.routing(dx: 0, dy: 50, phased: true, in: fitting), .chain)
        XCTAssertEqual(atOnce { sv.routing(dx: 0, dy: 50, phased: true, in: edge) }, .chain)
        XCTAssertTrue(axes.isEmpty)

        XCTAssertEqual(sv.routing(dx: 20, dy: 50, phased: true, in: edge), .appKit)
        XCTAssertEqual(axes, [.vertical])
    }

    /// LLP 1142 D3: the driver's trackpad comes through the window server,
    /// marked, and AppKit runs it under the agent too; it is counted where a
    /// scroller hands it over, which is how the driver confirms delivery.
    func testTheDriversMarkedWheelIsAppKitsUnderTheAgent() throws {
        let sv = scroller()
        sv.documentView = NSView(frame: NSRect(x: 0, y: 0, width: 700, height: 700))
        XCTAssertEqual(atOnce { sv.routing(dx: 0, dy: -50, phased: true, in: extent(), driver: true) }, .appKit)
        let bottom = extent(at: NSPoint(x: 0, y: 400), chainsY: true)
        XCTAssertEqual(atOnce { sv.routing(dx: 0, dy: -50, phased: true, in: bottom, driver: true) }, .chain)
        func began(mark: Int64) throws -> NSEvent {
            let cg = try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: -50, wheel2: 0, wheel3: 0))
            cg.setIntegerValueField(.scrollWheelEventIsContinuous, value: 1)
            cg.setIntegerValueField(.scrollWheelEventScrollPhase, value: 1)
            cg.setIntegerValueField(.eventSourceUserData, value: mark)
            return try XCTUnwrap(NSEvent(cgEvent: cg))
        }
        let before = ChainingScrollView.driverWheels
        let marked = try began(mark: ChainingScrollView.driverMark), unmarked = try began(mark: 0)
        atOnce { sv.scrollWheel(with: marked) }
        XCTAssertEqual(ChainingScrollView.driverWheels, before + 1)
        XCTAssert(ChainingScrollView.driverOwner === sv)
        atOnce { sv.scrollWheel(with: unmarked) }
        XCTAssertEqual(ChainingScrollView.driverWheels, before + 1, "an unmarked wheel is the agent's own, applied here")
        ChainingScrollView.latch = .init()
    }

    /// An axis that does not scroll at all chains, whatever the room.
    func testAnAxisThatDoesNotScrollChains() {
        let sv = scroller()
        sv.scrollsY = false
        XCTAssertEqual(sv.routing(dx: 0, dy: -50, phased: false, in: extent()), .chain)
        XCTAssertEqual(sv.routing(dx: 0, dy: -50, phased: true, in: extent()), .chain)
    }

    /// A gesture is one thing: the larger delta decides which axis's rules
    /// apply, so a sideways gesture over a vertically-contained pane still
    /// chains.
    func testTheDominantAxisDecides() {
        let vertical = scroller(containY: true)
        let end = extent(at: NSPoint(x: 400, y: 400), chainsX: true, chainsY: true)
        XCTAssertEqual(vertical.routing(dx: -80, dy: -10, phased: true, in: end), .chain, "sideways, at that axis's end: the page's")
        XCTAssertEqual(vertical.routing(dx: -10, dy: -80, phased: true, in: end), .appKit, "downward, contained: kept, and AppKit's band")

        let horizontal = scroller(containX: true)
        XCTAssertEqual(horizontal.routing(dx: -80, dy: -10, phased: true, in: end), .appKit)
        XCTAssertEqual(horizontal.routing(dx: -10, dy: -80, phased: true, in: end), .chain)
    }

    /// An equal-magnitude gesture is vertical, so a pane contained only on y
    /// keeps it. Stated because "dominant" needs a tie-break and this is it.
    func testATieIsVertical() {
        let end = extent(at: NSPoint(x: 400, y: 400), chainsY: true)
        XCTAssertEqual(scroller(containY: true).routing(dx: -50, dy: -50, phased: true, in: end), .appKit)
        XCTAssertEqual(scroller(containX: true).routing(dx: -50, dy: -50, phased: true, in: end), .chain)
    }

    /// A phase-less tick is not split (LLP 1070 G2, Chrome's rule, its
    /// §2): over a strip that scrolls only sideways, a mostly-vertical
    /// diagonal still scrolls the strip by its x and drops its y, and a
    /// purely vertical tick chains to the feed.
    func testAPhaselessTickGoesToTheDeepestScrollerThatCanTakeAnyOfIt() {
        let strip = scroller()
        strip.scrollsY = false
        let sideways = ChainingScrollView.Extent(maxX: 400, maxY: 0, origin: .zero)
        XCTAssertEqual(strip.routing(dx: -60, dy: -100, phased: false, in: sideways), .appKit)
        XCTAssertEqual(atOnce { strip.routing(dx: -60, dy: -100, phased: false, in: sideways) }, .here)
        XCTAssertEqual(strip.routing(dx: 0, dy: -120, phased: false, in: sideways), .chain)
        // At its end the strip takes no more x: the tick chains.
        let end = ChainingScrollView.Extent(maxX: 400, maxY: 0, origin: NSPoint(x: 400, y: 0))
        XCTAssertEqual(strip.routing(dx: -60, dy: -100, phased: false, in: end), .chain)
        // A gesture still goes by its dominant axis (latching is LLP 1070 G1).
        XCTAssertEqual(strip.routing(dx: -60, dy: -100, phased: true, in: sideways), .chain)
    }

    /// LLP 1115.000 D8.2: a gesture AppKit runs is AppKit's whole. Once an
    /// `auto` scroller owns it, every event of it goes to AppKit: past the
    /// scroller's end, where AppKit rubber-bands and does not hand the rest
    /// to the page, and the zero-delta lift and momentum's end, which its
    /// elastic machine needs or the band stays stretched.
    func testAGestureAppKitRunsReachesItWholeToItsLift() {
        let outer = scroller(), inner = scroller()
        outer.addSubview(inner)
        var latch = ChainingScrollView.Latch()
        XCTAssertEqual(ChainingScrollView.latched(&latch, view: inner, began: true, over: false, moving: false, routing: .drop), .drop, "nobody's yet")
        XCTAssertEqual(ChainingScrollView.latched(&latch, view: inner, began: false, over: false, moving: true, routing: .appKit), .appKit)
        // At its end its routing would chain; the gesture is AppKit's, which holds it there.
        XCTAssertEqual(ChainingScrollView.latched(&latch, view: inner, began: false, over: false, moving: true, routing: .chain), .appKit)
        // The lift, and momentum's end, which frees the latch.
        XCTAssertEqual(ChainingScrollView.latched(&latch, view: inner, began: false, over: false, moving: false, routing: .drop), .appKit)
        XCTAssertEqual(ChainingScrollView.latched(&latch, view: inner, began: false, over: true, moving: false, routing: .drop), .appKit)
        XCTAssertFalse(latch.active)
        // A gesture that begins at the inner list's end is the page's, and AppKit's there.
        _ = ChainingScrollView.latched(&latch, view: inner, began: true, over: false, moving: false, routing: .drop)
        XCTAssertEqual(ChainingScrollView.latched(&latch, view: inner, began: false, over: false, moving: true, routing: .chain), .chain)
        XCTAssertEqual(ChainingScrollView.latched(&latch, view: outer, began: false, over: false, moving: true, routing: .appKit), .appKit)
        XCTAssertEqual(ChainingScrollView.latched(&latch, view: inner, began: false, over: false, moving: true, routing: .appKit), .chain, "the inner list passes the rest up")
        XCTAssertEqual(ChainingScrollView.latched(&latch, view: outer, began: false, over: false, moving: false, routing: .drop), .appKit, "and the page gets the lift")
    }

    /// A gesture the latch already gives to AppKit, or to another view, is
    /// routed without asking where it would go.
    func testALatchSkipsRoutingForItsAppKitOwnerAndOtherViews() {
        let outer = scroller(), inner = scroller()
        outer.addSubview(inner)
        var latch = ChainingScrollView.Latch()
        XCTAssertEqual(ChainingScrollView.latched(&latch, view: outer, began: true, over: false, moving: true, routing: .appKit), .appKit)
        func unexpectedRoute() -> ChainingScrollView.Routing {
            XCTFail("The latch already owns the gesture")
            return .drop
        }
        XCTAssertEqual(ChainingScrollView.latched(&latch, view: outer, began: false, over: false, moving: true, routing: unexpectedRoute()), .appKit)
        XCTAssertEqual(ChainingScrollView.latched(&latch, view: outer, began: true, over: false, moving: true, routing: .here), .here)
        XCTAssertEqual(ChainingScrollView.latched(&latch, view: inner, began: false, over: false, moving: true, routing: unexpectedRoute()), .chain)
    }

    /// A trackpad gesture latches (LLP 1070 G1, Chrome's rule): the first
    /// scroller that takes a moving event owns the rest of the gesture, its
    /// zero-delta lift and momentum included; an inner list that reaches
    /// its end mid-gesture does not hand the rest to the page. Here scrolled
    /// by hand, as the agent's gesture is.
    func testAGestureLatchesToItsFirstOwnerUntilItEnds() {
        let outer = scroller(), inner = scroller()
        outer.addSubview(inner)
        var latch = ChainingScrollView.Latch()
        // Began, zero-delta: nobody owns it yet.
        XCTAssertEqual(ChainingScrollView.latched(&latch, view: inner, began: true, over: false, moving: false, routing: .drop), .drop)
        // The inner list takes the first moving event: it owns the gesture.
        XCTAssertEqual(ChainingScrollView.latched(&latch, view: inner, began: false, over: false, moving: true, routing: .here), .here)
        // At its end it would chain; latched, the rest is dropped.
        atOnce {
            let end = extent(at: NSPoint(x: 0, y: 400))
            let route = inner.routing(dx: 0, dy: -50, phased: true, in: end)
            XCTAssertEqual(route, .chain)
            XCTAssertEqual(ChainingScrollView.latched(&latch, view: inner, began: false, over: false, moving: true, routing: route), .drop)
        }
        // The lift and the momentum still reach it; the momentum's end frees it.
        XCTAssertEqual(ChainingScrollView.latched(&latch, view: inner, began: false, over: false, moving: false, routing: .appKit), .appKit)
        XCTAssertEqual(ChainingScrollView.latched(&latch, view: inner, began: false, over: true, moving: true, routing: .here), .here)
        XCTAssertFalse(latch.active)
        // A gesture that starts at the inner list's end goes to the page: the
        // inner list chains, and the outer one owns it.
        _ = ChainingScrollView.latched(&latch, view: inner, began: true, over: false, moving: false, routing: .drop)
        XCTAssertEqual(ChainingScrollView.latched(&latch, view: inner, began: false, over: false, moving: true, routing: .chain), .chain)
        XCTAssertEqual(ChainingScrollView.latched(&latch, view: outer, began: false, over: false, moving: true, routing: .here), .here)
        // Later events arrive at the inner list first: it passes them up
        // even where it could now scroll.
        XCTAssertEqual(ChainingScrollView.latched(&latch, view: inner, began: false, over: false, moving: true, routing: .here), .chain)
        XCTAssertEqual(ChainingScrollView.latched(&latch, view: outer, began: false, over: false, moving: true, routing: .here), .here)
    }

    /// An owner destroyed mid-gesture takes the rest of the gesture with it.
    func testAGestureWhoseOwnerIsGoneIsDropped() {
        var latch = ChainingScrollView.Latch()
        let page = scroller()
        do {
            let gone = scroller()
            _ = ChainingScrollView.latched(&latch, view: gone, began: true, over: false, moving: true, routing: .here)
        }
        XCTAssertEqual(ChainingScrollView.latched(&latch, view: page, began: false, over: false, moving: true, routing: .here), .drop)
    }

    /// The readers' panes, as they are declared: `overflow-x: hidden` with
    /// `overscroll-behavior: contain` (LLP 1033 D4). A sideways gesture must
    /// not escape to the page, and must not scroll the pane either.
    func testAReaderPaneNeitherScrollsSidewaysNorLeaks() {
        let sv = scroller(containX: true, containY: true)
        sv.scrollsX = false
        let onlyVertical = ChainingScrollView.Extent(maxX: 0, maxY: 400, origin: .zero)
        XCTAssertEqual(sv.routing(dx: -80, dy: 0, phased: true, in: onlyVertical), .drop)
        XCTAssertEqual(sv.routing(dx: 0, dy: -80, phased: true, in: onlyVertical), .appKit)
        XCTAssertEqual(sv.routing(dx: 0, dy: -80, phased: false, in: onlyVertical), .appKit)
    }

    /// LLP 1115.000 D8.2: a mouse wheel's notch is AppKit's to apply, by its
    /// own line (`verticalLineScroll`, 10 points unless set; the hand-rolled
    /// tick was 40). AppKit applies it on its own frames, some tens of
    /// milliseconds on, which a test off screen cannot wait on steadily; the
    /// agent's is applied here at once, by the same line.
    func testAMouseWheelsNotchIsAppKitsLine() throws {
        func pane() -> (NSWindow, ChainingScrollView) {
            let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            let sv = scroller()
            sv.scrollsX = false
            sv.documentView = FlippedView(frame: NSRect(x: 0, y: 0, width: 300, height: 3000))
            sv.contentView.postsBoundsChangedNotifications = true
            window.contentView = sv
            return (window, sv)
        }
        func notch() throws -> NSEvent {
            try XCTUnwrap(NSEvent(cgEvent: try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .line, wheelCount: 1, wheel1: -1, wheel2: 0, wheel3: 0))))
        }
        let (window, sv) = pane()
        defer { window.close() }
        XCTAssertEqual(sv.verticalLineScroll, 10, "AppKit's line, which nothing here sets")
        let notched = try notch()
        XCTAssertFalse(notched.hasPreciseScrollingDeltas)
        XCTAssertEqual(sv.routing(dx: 0, dy: notched.deltaY * sv.verticalLineScroll, phased: false, in: sv.extent), .appKit, "a person's notch is AppKit's to apply")
        atOnce { sv.scrollWheel(with: notched) }
        XCTAssertEqual(sv.contentView.bounds.minY, 10, "the agent's is applied at once, by AppKit's line")
    }

    /// A `list` scrolls a line as AppKit's table does: `NSTableView` sets its
    /// scroll view's line to its row height (`tile()`), and a SwiftUI `List`
    /// keeps an untouched table's, whatever its rows' heights (24 points on
    /// macOS 27, measured with a line-unit wheel event). A `scroll` keeps
    /// `NSScrollView`'s 10, as a SwiftUI `ScrollView` and an `NSTextView` do.
    func testAListsNotchIsAppKitsTableLine() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "wheel-line")
        defer { session.destroy() }
        let p = session.presenter
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 240), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        defer { window.close() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 3, "kind": "scroll", "style": ["overflow_y": "scroll"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 240],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 150, "h": 240],
            ["op": "frame", "id": 3, "x": 150, "y": 0, "w": 150, "h": 240],
            ["op": "content", "id": 2, "w": 150, "h": 3000],
            ["op": "content", "id": 3, "w": 150, "h": 3000]]))
        let list = try XCTUnwrap(p.views[2]?.scroll), scroll = try XCTUnwrap(p.views[3]?.scroll)
        let table = NSTableView(), line = table.rowHeight + table.intercellSpacing.height
        XCTAssertEqual([list.verticalLineScroll, list.horizontalLineScroll], [line, line], "the table's line")
        XCTAssertEqual([scroll.verticalLineScroll, scroll.horizontalLineScroll], [10, 10], "the scroll view's own")
        let notch = try XCTUnwrap(NSEvent(cgEvent: try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .line, wheelCount: 1, wheel1: -1, wheel2: 0, wheel3: 0))))
        atOnce { list.scrollWheel(with: notch); scroll.scrollWheel(with: notch) }
        XCTAssertEqual(list.contentView.bounds.minY, line)
        XCTAssertEqual(scroll.contentView.bounds.minY, 10)
    }

    /// A wheel no box hears goes on up the scroll chain of the box under the pointer, through
    /// its containing blocks (CSS Overscroll Behavior §3), as Chrome scrolls it. From a box
    /// straight inside a scroller's document view it goes to the document view, without
    /// AppKit's hit test of each sibling beneath the box: plain views beneath the rows up to
    /// the one under the pointer count those tests, and the window's own hit test meets that
    /// row first. A box over a sibling nested scroller scrolls its own scroller, not the one
    /// beneath; a box in the nested scroller scrolls that one; sideways deltas go to a
    /// horizontal scroller in a vertical one and the rest chains on; a `position: fixed` box
    /// keeps AppKit's forwarding, which gives the wheel to what lies beneath; a prevented
    /// wheel scrolls nothing; and a box its handler removes passes the wheel on to nothing.
    func testAWheelNoBoxHearsGoesUpTheScrollChainOfTheBoxUnderThePointer() throws {
        _ = NSApplication.shared
        final class Counter: NSView {
            var tests = 0
            override func hitTest(_ point: NSPoint) -> NSView? { tests += 1; return nil }
        }
        let session = ExactApp.shared.makeSession(label: "wheel-chain")
        defer { session.destroy() }
        let p = session.presenter
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        defer { window.close() }
        let rows = Array(0..<8)
        var ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "scroll", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 3, "kind": "scroll", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 10, "kind": "scroll", "style": ["overflow_x": "scroll"]],
            ["op": "create", "id": 9, "kind": "view", "props": ["fixedHost": "block:1:2"]],
            ["op": "roots", "ids": [1]],
            ["op": "children", "id": 1, "ids": [2, 9]],
            ["op": "children", "id": 2, "ids": rows.map { 100 + $0 } + [3, 4, 10]],
            ["op": "children", "id": 3, "ids": [7, 8]], ["op": "children", "id": 4, "ids": [5]], ["op": "children", "id": 5, "ids": [6]],
            ["op": "children", "id": 10, "ids": [11]], ["op": "children", "id": 11, "ids": [12]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 400],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 300, "h": 400],
            ["op": "content", "id": 2, "w": 300, "h": 2000],
            ["op": "frame", "id": 3, "x": 0, "y": 160, "w": 300, "h": 80],
            ["op": "content", "id": 3, "w": 300, "h": 800],
            ["op": "frame", "id": 7, "x": 0, "y": 0, "w": 300, "h": 800],
            ["op": "frame", "id": 8, "x": 200, "y": 10, "w": 80, "h": 20],
            ["op": "frame", "id": 4, "x": 20, "y": 170, "w": 150, "h": 40],
            ["op": "frame", "id": 5, "x": 0, "y": 0, "w": 150, "h": 40],
            ["op": "frame", "id": 6, "x": 10, "y": 10, "w": 100, "h": 20],
            ["op": "frame", "id": 10, "x": 0, "y": 250, "w": 300, "h": 60],
            ["op": "content", "id": 10, "w": 900, "h": 60],
            ["op": "frame", "id": 11, "x": 0, "y": 0, "w": 900, "h": 60],
            ["op": "frame", "id": 12, "x": 10, "y": 10, "w": 100, "h": 20],
            ["op": "frame", "id": 9, "x": 150, "y": 30, "w": 100, "h": 30]]
        for id in [4, 5, 6, 7, 8, 11, 12] { ops.insert(["op": "create", "id": id, "kind": "view"], at: 0) }
        for r in rows {
            ops = [["op": "create", "id": 100 + r, "kind": "view", "handlers": ["press"]], ["op": "create", "id": 200 + r, "kind": "view"],
                    ["op": "create", "id": 300 + r, "kind": "view", "handlers": ["press"]],
                    ["op": "children", "id": 100 + r, "ids": [200 + r]], ["op": "children", "id": 200 + r, "ids": [300 + r]],
                    ["op": "frame", "id": 100 + r, "x": 0, "y": r * 20, "w": 300, "h": 20],
                    ["op": "frame", "id": 200 + r, "x": 0, "y": 0, "w": 300, "h": 20],
                    ["op": "frame", "id": 300 + r, "x": 10, "y": 2, "w": 100, "h": 16]] + ops
        }
        p.apply(wireBatch(ops))
        window.orderFrontRegardless()
        window.layoutIfNeeded()
        let outer = try XCTUnwrap(p.views[2]?.scroll), nested = try XCTUnwrap(p.views[3]?.scroll), sideways = try XCTUnwrap(p.views[10]?.scroll)
        let document = try XCTUnwrap(outer.documentView)
        var counters: [Counter] = []
        for r in 0...5 {
            let counter = Counter(frame: document.bounds)
            document.addSubview(counter, positioned: .below, relativeTo: try XCTUnwrap(p.views[UInt32(100 + r)]))
            counters.append(counter)
        }
        // Window points from the layout above: the page is 400 points tall and starts at the top.
        func at(_ x: CGFloat, _ y: CGFloat) -> NSPoint { NSPoint(x: x, y: 400 - y) }
        func hits(_ point: NSPoint, inside id: UInt32) -> Bool {
            guard let box = p.views[id], let hit = window.contentView?.hitTest(point) else { return false }
            return hit === box || hit.isDescendant(of: box)
        }
        func wheel(at point: NSPoint, dx: Double = 0, dy: Double = 10) -> [CGFloat] {
            for sv in [outer, nested, sideways] { sv.contentView.scroll(to: .zero); sv.reflectScrolledClipView(sv.contentView) }
            XCTAssertTrue(atOnce { Agent.wheel([(0, dx, dy)], gesture: false, at: point, in: window, flags: []) })
            return [outer.contentView.bounds.minY, nested.contentView.bounds.minY, sideways.contentView.bounds.minX]
        }
        let row = at(60, 110), box = at(80, 190), nestedContent = at(250, 220), inNested = at(240, 180), sidewaysBox = at(60, 270), fixed = at(200, 45)
        for (point, id) in [(row, UInt32(305)), (box, 6), (nestedContent, 7), (inNested, 8), (sidewaysBox, 12), (fixed, 9)] {
            XCTAssertTrue(hits(point, inside: id), "\(point) hits #\(id)")
        }
        for counter in counters { counter.tests = 0 }
        XCTAssertEqual(wheel(at: row), [10, 0, 0], "a row's box: its list")
        XCTAssertEqual(counters.map(\.tests), [0, 0, 0, 0, 0, 0], "no sibling beneath the row was hit-tested")
        XCTAssertEqual(wheel(at: box), [10, 0, 0], "a box over a sibling nested scroller: its own scroller")
        XCTAssertEqual(wheel(at: nestedContent), [0, 10, 0], "the nested scroller's content")
        XCTAssertEqual(wheel(at: inNested), [0, 10, 0], "a box in the nested scroller")
        XCTAssertEqual(wheel(at: sidewaysBox, dx: 10, dy: 0), [0, 0, 10], "sideways: the horizontal scroller")
        XCTAssertEqual(wheel(at: sidewaysBox), [10, 0, 0], "down over the horizontal scroller: the one around it")
        XCTAssertTrue(p.views[9]?.superview is FixedHolder, "the fixed box is lifted over the rows")
        XCTAssertEqual(wheel(at: fixed), [10, 0, 0], "a fixed box: AppKit gives it to the row beneath")

        var heard: [UInt32] = [], prevent = true, remove = false
        p.onClipboard = { [unowned p] id, kind, _ in
            guard kind == 37 else { return }
            heard.append(id)
            if prevent { p.defaultPrevented = true }
            if remove { p.apply(wireBatch([["op": "destroy", "id": 6], ["op": "destroy", "id": 5], ["op": "destroy", "id": 4], ["op": "children", "id": 2, "ids": rows.map { 100 + $0 } + [3, 10]]])) }
        }
        p.views[4]?.handlers = ["wheel"]
        XCTAssertEqual(wheel(at: box), [0, 0, 0], "prevented")
        XCTAssertEqual(heard, [4])
        heard = []; prevent = false; remove = true
        p.views[6]?.handlers = ["wheel"]
        XCTAssertEqual(wheel(at: box), [0, 0, 0], "a box its handler removed takes the wheel no further")
        XCTAssertEqual(heard, [6], "nor does its old parent hear it")
        XCTAssertNil(p.views[6])
    }

    /// A scroller with `overflow-x: hidden` and reversed horizontal overflow (`row-reverse` or `direction: rtl`)
    /// still shifts its document by `-contentOrigin.x` so programmatic `scrollLeft` reaches the negative overflow.
    func testReversedHiddenAxisShiftsDocumentForScriptScroll() throws {
        _ = NSApplication.shared
        let p = Presenter()
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 240), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        defer { window.close() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "scroll",
             "style": ["overflow_x": "hidden", "overflow_y": "auto", "direction": "rtl"]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 200, "h": 120],
            ["op": "content", "id": 1, "w": 500, "h": 400, "x": -300, "y": 0],
        ]))
        let node = try XCTUnwrap(p.views[1]), sv = try XCTUnwrap(node.scroll), doc = try XCTUnwrap(sv.documentView)
        XCTAssertFalse(sv.scrollsX)
        XCTAssertTrue(sv.scrollsY)
        XCTAssertEqual(sv.contentShift.x, 300, accuracy: 0.5, "reversed hidden X axis shifts document")
        XCTAssertEqual(doc.bounds.origin.x, -300, accuracy: 0.5)
        XCTAssertEqual(sv.contentView.bounds.minX, 300, accuracy: 0.5, "starts at scrollLeft = 0")
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["scrollLeft": "-120"]]]))
        XCTAssertEqual(sv.contentView.bounds.minX, 180, accuracy: 0.5, "script scrollLeft reaches reversed hidden overflow")
        XCTAssertEqual(sv.contentView.bounds.minX - sv.contentShift.x - sv.scrollRange.minX, -120, accuracy: 0.5)
    }

    /// While AppKit runs a scroll gesture on a `ChainingScrollView`, `RangeClipView` holds any axis whose style
    /// hides scrolling (`!scrollsX` / `!scrollsY`), while programmatic writes through `writingOffset` still land.
    func testAppKitLiveScrollHoldsHiddenAxisOriginWhileAllowingScriptWrites() throws {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 200, height: 200), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        let sv = scroller()
        sv.scrollsX = false
        sv.scrollsY = true
        sv.documentView = FlippedView(frame: NSRect(x: 0, y: 0, width: 500, height: 600))
        window.contentView = sv
        sv.layoutSubtreeIfNeeded()
        // A script sets scrollLeft on the hidden X axis first.
        ChainingScrollView.writingOffset { sv.contentView.scroll(to: NSPoint(x: 75, y: 0)) }
        XCTAssertEqual(sv.contentView.bounds.origin.x, 75, accuracy: 0.5)
        // During AppKit's live scroll, diagonal deltas move Y and leave the hidden X axis at 75.
        sv.liveScrolling = true
        defer { sv.liveScrolling = false }
        let constrained = sv.contentView.constrainBoundsRect(NSRect(x: 140, y: 120, width: 200, height: 200))
        XCTAssertEqual(constrained.origin.x, 75, accuracy: 0.5, "constrainBoundsRect holds hidden X")
        XCTAssertEqual(constrained.origin.y, 120, accuracy: 0.5, "constrainBoundsRect allows scrolling Y")
        sv.contentView.scroll(to: NSPoint(x: 140, y: 120))
        XCTAssertEqual(sv.contentView.bounds.origin.x, 75, accuracy: 0.5, "scroll(to:) holds hidden X during live scroll")
        XCTAssertEqual(sv.contentView.bounds.origin.y, 120, accuracy: 0.5, "scroll(to:) moves Y during live scroll")
        sv.contentView.setBoundsOrigin(NSPoint(x: 10, y: 160))
        XCTAssertEqual(sv.contentView.bounds.origin.x, 75, accuracy: 0.5, "setBoundsOrigin holds hidden X during live scroll")
        XCTAssertEqual(sv.contentView.bounds.origin.y, 160, accuracy: 0.5, "setBoundsOrigin moves Y during live scroll")
        // A host write through `writingOffset` still moves the hidden X axis even during live scrolling.
        ChainingScrollView.writingOffset { sv.contentView.scroll(to: NSPoint(x: 40, y: 160)) }
        XCTAssertEqual(sv.contentView.bounds.origin.x, 40, accuracy: 0.5, "writingOffset lands on hidden X")
    }
}
#endif
