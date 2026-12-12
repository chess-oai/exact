// @ref LLP 1115.002 D7.3 — a popover that is not a menu is an `NSPopover`.
// In a whole session (`SheetFixture`'s page): the popover's own subtree is in
// AppKit's popover, laid out there by the kernel at its content's size;
// `auto` is transient and `manual` application-defined; its edge is its
// `position-area`; the page's rules still close it (Escape, a click
// elsewhere, its invoker's toggle, its own hide button) and so does AppKit;
// it is a Tab loop of its own. `PopoverMacTests` holds the painted popover,
// which the driver's own chrome keeps, and the menu.
#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit

final class PopoverNativeMacTests: XCTestCase {
    private var fixture: SheetFixture?
    override func tearDown() { fixture?.close(); fixture = nil; super.tearDown() }
    private func make() throws -> SheetFixture {
        let f = try SheetFixture()
        fixture = f
        // On the screen (AppKit shows no popover in a window that is not), with room on every
        // side of it to put a popover where it was asked.
        f.window.setFrameOrigin(NSPoint(x: 200, y: 120))
        f.window.orderFrontRegardless()
        f.settle()
        return f
    }
    private func escape(in window: NSWindow) -> NSEvent {
        NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil,
                         characters: "\u{1b}", charactersIgnoringModifiers: "\u{1b}", isARepeat: false, keyCode: 53)!
    }
    private func release(in window: NSWindow) -> NSEvent {
        NSEvent.keyEvent(with: .keyUp, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil,
                         characters: "\u{1b}", charactersIgnoringModifiers: "\u{1b}", isARepeat: false, keyCode: 53)!
    }
    private func click(_ p: Presenter, on node: NodeView) {
        let point = node.convert(NSPoint(x: node.bounds.midX, y: node.bounds.midY), to: nil)
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            p.menus.pointer(NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: 0, windowNumber: node.window!.windowNumber,
                                               context: nil, eventNumber: 5, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0)!)
        }
    }
    /// AppKit takes a popover away in its own time; its subtree goes home when it has.
    private func gone(_ native: NativePopover) {
        let limit = Date().addingTimeInterval(3)
        while native.popover.isShown, Date() < limit { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01)) }
        XCTAssertFalse(native.popover.isShown)
    }
    private func onScreen(_ view: NSView) -> NSRect { view.window!.convertToScreen(view.convert(view.bounds, to: nil)) }

    func testFrameReadsTheNativePopoversPresentationPosition() throws {
        let source = SheetFixture.page
            .replacingOccurrences(of: "  state notes", with: "  state presentedX = 0\n  action inspect\n    presentedX = frame(\"pinned-pop\").x\n  state notes")
            .replacingOccurrences(of: "      input testId=\"page-field\"", with: "      button testId=\"read-frame\" press=inspect\n        text \"Read frame\"\n      text `${presentedX}` testId=\"read-x\"\n      input testId=\"page-field\"")
        let f = try SheetFixture(page: source)
        defer { f.close() }
        f.window.setFrameOrigin(NSPoint(x: 200, y: 120))
        f.window.orderFrontRegardless()
        f.settle()
        try f.press("pinned")
        let native = try XCTUnwrap(f.presenter.menus.windowed.first)
        native.content.wantsLayer = true
        let layer = try XCTUnwrap(native.content.layer)
        let box = try XCTUnwrap(f.presenter.openTopLayerFrames.first?.1)
        let motion = CABasicAnimation(keyPath: "position.x")
        motion.fromValue = layer.position.x - 80
        motion.toValue = layer.position.x
        motion.duration = 1; motion.speed = 0; motion.timeOffset = 0.5
        motion.fillMode = .both; motion.isRemovedOnCompletion = false
        layer.add(motion, forKey: "native-placement-test")
        CATransaction.flush()
        let deadline = Date(timeIntervalSinceNow: 30)
        while layer.presentation() == nil, Date() < deadline { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.05)) }
        let shown = try XCTUnwrap(layer.presentation())
        XCTAssertEqual(shown.position.x, layer.position.x - 40, accuracy: 0.1)
        try f.press("read-frame")
        let value = try XCTUnwrap(Double(try f.node("read-x").props["text"] ?? ""))
        XCTAssertEqual(value, box.minX - 40, accuracy: 0.1, "frame follows the held native animation between endpoints")
        layer.removeAnimation(forKey: "native-placement-test")
        try f.press("read-frame")
        XCTAssertEqual(Double(try f.node("read-x").props["text"] ?? "") ?? .nan, box.minX, accuracy: 0.1)
    }

    func testNativePresentationCoordinatesAcrossFlippedAndUnflippedViews() throws {
        _ = NSApplication.shared
        let window = NSWindow(contentRect: NSRect(x: 200, y: 120, width: 500, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        let parent = NSView(frame: NSRect(x: 0, y: 0, width: 500, height: 400))
        parent.wantsLayer = true
        window.contentView = parent
        let pane = BlockView(frame: NSRect(x: 100, y: 120, width: 160, height: 80))
        pane.wantsLayer = true
        parent.addSubview(pane)
        let flipped = BlockView(frame: parent.bounds)
        parent.addSubview(flipped)
        window.orderFrontRegardless()
        window.displayIfNeeded()
        CATransaction.flush()
        XCTAssertTrue(pane.isFlipped)
        XCTAssertFalse(parent.isFlipped)
        let layer = try XCTUnwrap(pane.layer)
        let end = layer.position
        let motion = CABasicAnimation(keyPath: "position")
        motion.fromValue = NSValue(point: NSPoint(x: end.x - 60, y: end.y - 80))
        motion.toValue = NSValue(point: end)
        motion.duration = 1; motion.speed = 0; motion.timeOffset = 0.5
        motion.fillMode = .both; motion.isRemovedOnCompletion = false
        layer.add(motion, forKey: "flipped-placement-test")
        CATransaction.flush()
        let deadline = Date(timeIntervalSinceNow: 30)
        while layer.presentation() == nil, Date() < deadline { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.05)) }
        let shown = try XCTUnwrap(layer.presentation())
        XCTAssertEqual(shown.position.x, end.x - 30, accuracy: 0.1)
        XCTAssertEqual(shown.position.y, end.y - 40, accuracy: 0.1)
        for destination in [parent, flipped] {
            let expected = destination.convert(pane.frame.offsetBy(dx: -30, dy: -40), from: parent)
            let sampled = destination.convertNativePresentation(pane.bounds, from: pane)
            XCTAssertEqual(sampled.minX, expected.minX, accuracy: 0.1)
            XCTAssertEqual(sampled.minY, expected.minY, accuracy: 0.1, "destination flipped=\(destination.isFlipped)")
            XCTAssertEqual(sampled.size, expected.size)
        }
        layer.removeAnimation(forKey: "flipped-placement-test")
        XCTAssertEqual(flipped.convertNativePresentation(pane.bounds, from: pane), flipped.convert(pane.bounds, from: pane))
    }

    func testDynamicFallbacksChangePresentationWithoutClosingOrLosingFocus() throws {
        let f = try SheetFixture(page: """
        component Proof
          state flips = none
          action enable
            flips = some("flip-block, flip-inline, flip-block flip-inline")
          action reset
            flips = none
          action clear
            flips = some("unset")
          view
            column width="100%" height="100%" box-sizing="border-box" padding=8 justify-content="flex-end" align-items="flex-end"
              button testId="open" popovertarget="pop" width=80 height=32 appearance="none"
                text "Open"
              column id="pop" testId="pop" popover="auto" position="absolute" position-area="bottom span-right" position-try-fallbacks=(match flips { case some(value) => value, case none => none }) width=322 height=122 box-sizing="border-box" margin=0 padding=0
                input testId="field" value="draft text" width=200 height=24
                button testId="enable" press=enable
                  text "Use flips"
                button testId="reset" press=reset
                  text "Use platform"
                button testId="clear" press=clear
                  text "Explicit unset"
        """, size: CGSize(width: 420, height: 600))
        fixture = f
        f.window.setFrameOrigin(NSPoint(x: 200, y: 120))
        f.window.makeKeyAndOrderFront(nil)
        f.settle()
        let p = f.presenter, pop = try f.node("pop"), home = pop.superview
        try f.press("open")
        let entry = try XCTUnwrap(p.menus.entries.first)
        let native = try XCTUnwrap(entry.native)
        XCTAssertNil(pop.style["position_try_fallbacks"])
        XCTAssertFalse(pop.wrote("position_try_fallbacks"))
        let field = try XCTUnwrap(try f.node("field").field)
        XCTAssertTrue(try XCTUnwrap(native.window).makeFirstResponder(field))
        let selection = NSRange(location: 2, length: 4)
        try XCTUnwrap(field.currentEditor() as? NSTextView).setSelectedRange(selection)
        var events: [String] = []
        pop.handlers.insert("toggle")
        p.onClipboard = { _, kind, payload in if kind == 50 { events.append(payload) } }

        try f.press("enable")
        XCTAssertTrue(p.menus.isOpen(pop) && p.menus.entries.first === entry)
        XCTAssertNil(entry.native, "an authored fallback row must take effect while open")
        XCTAssertTrue(pop.window === f.window && pop.superview === entry.layer)
        XCTAssertEqual(pop.frame, NSRect(x: 90, y: 438, width: 322, height: 122))
        XCTAssertFalse(pop.isHidden)
        XCTAssertEqual(try XCTUnwrap(field.currentEditor() as? NSTextView).selectedRange(), selection)
        XCTAssertTrue((f.window.firstResponder as? NSTextView)?.delegate === field)
        XCTAssertEqual(field.stringValue, "draft text")
        XCTAssertNil(p.blocks.used[pop.id])

        try f.press("clear")
        XCTAssertEqual(pop.style["position_try_fallbacks"]?.string, "none")
        XCTAssertTrue(pop.wrote("position_try_fallbacks"), "explicit unset keeps the authored declaration")
        XCTAssertNil(entry.native, "an explicitly cleared fallback row still chooses painted presentation")
        XCTAssertTrue(p.menus.isOpen(pop) && p.menus.entries.first === entry)
        XCTAssertTrue(pop.window === f.window && pop.superview === entry.layer && !pop.isHidden)
        XCTAssertEqual(try XCTUnwrap(field.currentEditor() as? NSTextView).selectedRange(), selection)
        XCTAssertTrue((f.window.firstResponder as? NSTextView)?.delegate === field)
        XCTAssertEqual(field.stringValue, "draft text")
        XCTAssertNil(p.blocks.used[pop.id])

        try f.press("reset")
        let restored = try XCTUnwrap(entry.native, "removing the row restores platform presentation while open")
        XCTAssertNil(pop.style["position_try_fallbacks"])
        XCTAssertFalse(pop.wrote("position_try_fallbacks"))
        XCTAssertTrue(restored !== native && restored.popover.isShown)
        XCTAssertTrue(pop.superview === restored.content && p.menus.isOpen(pop))
        XCTAssertEqual(try XCTUnwrap(field.currentEditor() as? NSTextView).selectedRange(), selection)
        XCTAssertTrue((restored.window?.firstResponder as? NSTextView)?.delegate === field)
        XCTAssertEqual(p.menus.presentation(of: pop), 1)
        XCTAssertTrue(events.isEmpty, "changing presentation emits no close/open toggle")
        restored.popover.animates = false
        try f.press("open")
        gone(restored)
        XCTAssertTrue(pop.isHidden && pop.superview === home)
        XCTAssertTrue(p.menus.windowed.isEmpty && p.menus.leaving.isEmpty)
    }

    /// A press in the popover's own window bubbles to its authored ancestors
    /// (LLP 1005 §Events) with the point where the page has it: the page's
    /// `clientX`/`clientY`, and offsets from the ancestor's content box.
    func testAPressInThePopoverReachesThePageWithThePagesPoint() throws {
        let f = try make(), p = f.presenter
        let pop = try f.node("tags-pop"), page = try f.node("page")
        page.handlers.insert("pointerdown")
        var downs: [UInt32: PointerSample] = [:]
        p.onPointer = { id, kind, sample in if kind == .down { downs[id] = sample } }
        try f.press("tags")
        let native = try XCTUnwrap(p.menus.windowed.first), window = try XCTUnwrap(native.window)
        let at = pop.convert(NSPoint(x: pop.bounds.midX, y: 4), to: nil)
        let event = { (type: NSEvent.EventType) in
            NSEvent.mouseEvent(with: type, location: at, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
                               context: nil, eventNumber: 7, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0)!
        }
        pop.mouseDown(with: event(.leftMouseDown))
        pop.mouseUp(with: event(.leftMouseUp))
        let screen = window.convertPoint(toScreen: at), clip = onScreen(p.viewport.contentView), box = onScreen(page)
        let sample = try XCTUnwrap(downs[page.id], "the page hears the press in the popover")
        XCTAssertEqual(sample.clientX, Double(screen.x - clip.minX), accuracy: 0.5)
        XCTAssertEqual(sample.clientY, Double(clip.maxY - screen.y), accuracy: 0.5)
        // Its padding is 20.
        XCTAssertEqual(sample.x, Double(screen.x - box.minX - 20), accuracy: 0.5)
        XCTAssertEqual(sample.y, Double(box.maxY - screen.y - 20), accuracy: 0.5)
        native.popover.animates = false
        native.popover.close()
        gone(native)
    }

    /// A double click and a free move in the popover's own window reach its
    /// authored ancestors' `dblclick` and `pointermove` in the page, the
    /// move through the popover's own tracking (`BlockView.pointerTracking`):
    /// no tracking area of the page's is in that window.
    func testADoubleClickAndAFreeMoveInThePopoverReachThePage() throws {
        let f = try make(), p = f.presenter
        let pop = try f.node("tags-pop"), page = try f.node("page")
        page.handlers.formUnion(["dblclick", "pointermove"])
        var log: [String] = []
        p.onPointer = { id, kind, _ in if kind == .move { log.append("move \(id)") } }
        p.onDblclick = { log.append("dblclick \($0)") }
        try f.press("tags")
        let native = try XCTUnwrap(p.menus.windowed.first), window = try XCTUnwrap(native.window)
        let at = pop.convert(NSPoint(x: pop.bounds.midX, y: 4), to: nil)
        let event = { (type: NSEvent.EventType, clicks: Int) in
            NSEvent.mouseEvent(with: type, location: at, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                               windowNumber: window.windowNumber, context: nil, eventNumber: 7, clickCount: clicks, pressure: clicks == 0 ? 0 : 1)!
        }
        for clicks in [1, 2] {
            pop.mouseDown(with: event(.leftMouseDown, clicks))
            pop.mouseUp(with: event(.leftMouseUp, clicks))
        }
        XCTAssertEqual(log, ["dblclick \(page.id)"])
        log = []
        native.content.mouseMoved(with: event(.mouseMoved, 0))
        p.flushHoverMove()
        XCTAssertEqual(log, ["move \(page.id)"])
        native.popover.animates = false
        native.popover.close()
        gone(native)
    }

    func testAPressInTheNativePopoverUsesItsContentBoxAndNearestAuthoredAncestor() throws {
        let f = try SheetFixture(page: """
        component Proof
          view
            column testId="outer" width="100%" height="100%"
              column testId="ancestor" width=200 height=160
                button testId="open" popovertarget="pop"
                  text "Open"
                column id="pop" testId="pop" popover="auto" padding=16 gap=8 width=240
                  input testId="field" value="draft" width=200 height=24
                  text "Plain content" testId="content" width=200 height=32
        """)
        fixture = f
        f.window.setFrameOrigin(NSPoint(x: 200, y: 120))
        f.window.makeKeyAndOrderFront(nil)
        f.settle()
        try f.node("outer").handlers.insert("press")
        let p = f.presenter, popover = try f.node("pop"), ancestor = try f.node("ancestor")
        var native: NativePopover?
        try assertPresentationPresses(p, content: f.node("content"), ancestor: ancestor, presentation: popover, open: {
            try f.press("open")
            let shown = try XCTUnwrap(p.menus.windowed.first), window = try XCTUnwrap(shown.window)
            native = shown
            XCTAssertTrue(window !== f.window)
            XCTAssertTrue(window.makeFirstResponder(try XCTUnwrap(try f.node("field").field)))
            shown.popover.animates = false
        }, close: { native?.popover.close() }, isOpen: { p.menus.isOpen(popover) && native?.popover.isShown == true })
        gone(try XCTUnwrap(native))
    }

    /// The subtree in AppKit's popover, at the size layout returns, below
    /// its invoker; the page laid out as it was; and each way it closes.
    func testAPopoverThatIsNoMenuIsAppKitsPopoverAtItsContentsSize() throws {
        let f = try make(), p = f.presenter
        let pop = try f.node("tags-pop"), source = try f.node("tags"), home = pop.superview
        let behind = try ["page", "page-field", "tags", "status"].map(f.node)
        let pageFrames = behind.map(\.frame)
        XCTAssertFalse(p.menus.isMenuShaped(pop), "a field is no menu row")

        try f.press("tags")
        let native = try XCTUnwrap(p.menus.windowed.first)
        XCTAssertTrue(p.menus.isOpen(pop) && native.popover.isShown)
        XCTAssertEqual(native.popover.behavior, .transient, "popover=auto")
        XCTAssertEqual(p.menus.observation?["presentation"] as? String, "NSPopover")
        XCTAssertTrue(pop.superview === native.content && !pop.isHidden)
        // 260 as written and its padding beside it; its height its content's.
        let size = try XCTUnwrap(p.blocks.used[pop.id])
        XCTAssertEqual(size.width, 292)
        XCTAssertEqual(native.popover.contentSize, size, "the popover's content is the size layout returned")
        XCTAssertEqual(pop.frame, NSRect(origin: .zero, size: size), "its frame is in the popover's own space")
        let window = try XCTUnwrap(native.window)
        XCTAssertTrue(p.hosts(window) && window !== f.window)
        XCTAssertEqual(window.frame.size, CGSize(width: size.width + 26, height: size.height + 26), "AppKit's own 13 points a side")
        let anchor = onScreen(source)
        XCTAssertEqual(window.frame.maxY, anchor.minY, accuracy: 2, "below its invoker, where no position-area says otherwise")
        XCTAssertEqual(window.frame.midX, anchor.midX, accuracy: 2)
        XCTAssertEqual(behind.map(\.frame), pageFrames, "the page is laid out as it was")
        // Its field is the authored input.
        let field = try XCTUnwrap(try f.node("tag").field)
        XCTAssertTrue(field.window === window)
        XCTAssertFalse(try f.node("tag").inert)

        // Escape, as the session routes a key from the popover's own window.
        XCTAssertTrue(p.routeKey(escape(in: window), focused: true))
        _ = p.menus.key(release(in: window))
        XCTAssertFalse(p.menus.isOpen(pop))
        XCTAssertTrue(pop.isHidden)
        gone(native)
        XCTAssertTrue(pop.superview === home, "back under its authored parent")
        XCTAssertNil(p.blocks.used[pop.id])
        XCTAssertFalse(p.hosts(window))

        // Its invoker toggles it; a click elsewhere on the page closes it.
        try f.press("tags")
        let second = try XCTUnwrap(p.menus.windowed.first)
        try f.press("tags")
        XCTAssertFalse(p.menus.isOpen(pop), "the invoker's second press closes it")
        gone(second)
        try f.press("tags")
        let third = try XCTUnwrap(p.menus.windowed.first)
        click(p, on: try f.node("tag"))
        XCTAssertTrue(p.menus.isOpen(pop), "a click inside it keeps it")
        click(p, on: try f.node("status"))
        XCTAssertFalse(p.menus.isOpen(pop), "a click on the page closes it")
        gone(third)
        // Its own hide button.
        try f.press("tags")
        let fourth = try XCTUnwrap(p.menus.windowed.first)
        try f.press("done")
        XCTAssertFalse(p.menus.isOpen(pop))
        gone(fourth)
        // AppKit closes it itself (a click in another app, the app left): the page's popover closes with it.
        try f.press("tags")
        let fifth = try XCTUnwrap(p.menus.windowed.first)
        fifth.popover.close()
        gone(fifth)
        f.settle()
        XCTAssertFalse(p.menus.isOpen(pop), "AppKit's close is the page's")
        XCTAssertTrue(pop.superview === home && pop.isHidden)
        XCTAssertTrue(p.menus.windowed.isEmpty && p.menus.leaving.isEmpty)
    }

    /// `popover="manual"` is application-defined: Escape and a click
    /// elsewhere leave it, and its own button closes it. `position-area="top
    /// …"` puts it above its invoker, its margin between them.
    func testAManualPopoverStaysAndItsEdgeIsItsPositionArea() throws {
        let f = try make(), p = f.presenter
        let pop = try f.node("pinned-pop"), source = try f.node("pinned")
        try f.press("pinned")
        let native = try XCTUnwrap(p.menus.windowed.first)
        XCTAssertEqual(native.popover.behavior, .applicationDefined, "popover=manual")
        let window = try XCTUnwrap(native.window), anchor = onScreen(source)
        XCTAssertEqual(window.frame.minY, anchor.maxY + 12, accuracy: 2, "above its invoker, its margin-bottom between them")
        XCTAssertEqual(window.frame.midX, anchor.midX, accuracy: 2)
        XCTAssertEqual(native.popover.contentSize, pop.frame.size, "the popover is its border box: the margin is outside it")
        XCTAssertEqual(pop.frame.origin, .zero)
        XCTAssertFalse(p.menus.key(escape(in: window)), "Escape is not a manual popover's")
        click(p, on: try f.node("status"))
        XCTAssertTrue(p.menus.isOpen(pop), "nor is a click elsewhere")
        // An auto popover opens beside it and closes without it.
        try f.press("tags")
        XCTAssertEqual(p.menus.windowed.count, 2)
        click(p, on: try f.node("status"))
        let tags = try f.node("tags-pop")
        XCTAssertTrue(p.menus.isOpen(pop) && !p.menus.isOpen(tags))
        try f.press("unpin")
        XCTAssertFalse(p.menus.isOpen(pop))
        gone(native)
        // The edges a position-area names, in a node's flipped space.
        XCTAssertEqual(MenuHost.edge("none"), .maxY)
        XCTAssertEqual(MenuHost.edge("bottom span-right"), .maxY)
        XCTAssertEqual(MenuHost.edge("top span-all"), .minY)
        XCTAssertEqual(MenuHost.edge("right span-bottom"), .maxX)
    }

    /// Each popover in a window of its own is a Tab loop of its own, as an
    /// `NSPopover`'s is, and no stop of the page's; the driver's own chrome
    /// paints the same popover in the page's top layer.
    func testThePopoverIsATabLoopOfItsOwnAndTheDriversChromePaintsIt() throws {
        KeyboardNavigation.agent = false
        addTeardownBlock { KeyboardNavigation.agent = nil }
        let f = try make(), p = f.presenter
        let pop = try f.node("tags-pop")
        try f.press("tags")
        let native = try XCTUnwrap(p.menus.windowed.first)
        p.flushKeyViewLoop()
        let field = try XCTUnwrap(try f.node("tag").field), pageField = try XCTUnwrap(try f.node("page-field").field)
        XCTAssertTrue(native.content.nextKeyView === field, "its loop starts at its first stop")
        XCTAssertTrue(field.nextKeyView === field, "and goes round inside it")
        XCTAssertTrue(pageField.nextKeyView === pageField, "the page's loop does not go through it")
        XCTAssertTrue(p.menus.following(try f.node("tags")).isEmpty)
        try f.press("tags")
        gone(native)
        // Painted, as the driver shows it by default: in the viewport, no window of its own.
        p.menus.painted = true
        try f.press("tags")
        XCTAssertTrue(p.menus.isOpen(pop))
        XCTAssertTrue(p.menus.windowed.isEmpty)
        XCTAssertTrue(pop.window === f.window && pop.isDescendant(of: p.viewport))
        XCTAssertNil(p.menus.observation?["presentation"])
        XCTAssertEqual(p.menus.following(try f.node("tags")).map(\.id), [pop.id])
        try f.press("tags")
        XCTAssertFalse(p.menus.isOpen(pop))
        // AppKit shows no popover against a window that is not on screen: painted there too.
        p.menus.painted = false
        f.window.orderOut(nil)
        try f.press("tags")
        XCTAssertTrue(p.menus.isOpen(pop) && p.menus.windowed.isEmpty)
        XCTAssertTrue(pop.isDescendant(of: p.viewport))
        try f.press("tags")
    }

    /// AppKit's popover is its content's size less its margins as they are
    /// now, and points at its invoker across its margin as it is now: a
    /// margin changed while it is open resizes it and moves it, even where
    /// the margin is traded for content of the same total size.
    func testAMarginChangedWhileOpenResizesAndMovesThePopover() throws {
        let f = try SheetFixture(page: """
        component Proof
          state far = true
          action near
            far = false
          view
            column testId="page" width="100%" height="100%" padding=40
              button testId="open" popovertarget="pop"
                text "Open"
              button testId="near" press=near
                text "Near"
              column id="pop" testId="pop" popover="manual" width=200 margin=0 margin-top=(far ? 12 : 0)
                input testId="field" value="draft" width=180 height=(far ? 100 : 112)
        """)
        fixture = f
        f.window.setFrameOrigin(NSPoint(x: 200, y: 120))
        f.window.orderFrontRegardless()
        f.settle()
        let p = f.presenter
        try f.press("open")
        let native = try XCTUnwrap(p.menus.windowed.first), window = try XCTUnwrap(native.window)
        let (opened, top) = (native.popover.contentSize.height, window.frame.maxY)
        try f.press("near")
        f.settle()
        XCTAssertTrue(p.menus.isOpen(try f.node("pop")))
        XCTAssertEqual(native.popover.contentSize.height, opened + 12, "the margin's 12 points are content now")
        XCTAssertEqual(window.frame.maxY, top + 12, accuracy: 1, "and it points at its invoker with no gap")
    }

    /// Changing `position-area` while an `NSPopover` is open — directly or via a
    /// resolved logical area update — re-anchors the visible popover to the new
    /// edge without toggling it closed or losing focus.
    func testPositionAreaChangedWhileOpenReanchorsNativePopoverWithoutClosingOrLosingFocus() throws {
        let f = try SheetFixture(page: """
        component Proof
          state area = "bottom"
          action toTop
            area = "top"
          action toLeft
            area = "left"
          action toRight
            area = "right"
          action toBottom
            area = "bottom"
          view
            column testId="page" width="100%" height="100%" justify-content="center" align-items="center"
              button testId="open" popovertarget="pop" width=80 height=32 appearance="none"
                text "Open"
              row gap=4 margin-top=12
                button testId="top" press=toTop
                  text "Top"
                button testId="left" press=toLeft
                  text "Left"
                button testId="right" press=toRight
                  text "Right"
                button testId="bottom" press=toBottom
                  text "Bottom"
              column id="pop" testId="pop" popover="manual" position-area=area width=120 height=60 margin=0 padding=4
                input testId="field" value="draft text" width=100 height=24
        """, size: CGSize(width: 520, height: 520))
        fixture = f
        f.window.setFrameOrigin(NSPoint(x: 240, y: 160))
        f.window.makeKeyAndOrderFront(nil)
        f.settle()
        let p = f.presenter, pop = try f.node("pop"), invoker = try f.node("open")
        try f.press("open")
        let entry = try XCTUnwrap(p.menus.entries.first { $0.popover === pop })
        let native = try XCTUnwrap(entry.native)
        let field = try XCTUnwrap(try f.node("field").field)
        XCTAssertTrue(try XCTUnwrap(native.window).makeFirstResponder(field))
        let selection = NSRange(location: 2, length: 4)
        try XCTUnwrap(field.currentEditor() as? NSTextView).setSelectedRange(selection)
        var toggles: [String] = []
        pop.handlers.insert("toggle")
        p.onClipboard = { _, kind, payload in if kind == 50 { toggles.append(payload) } }

        let anchorBox = onScreen(invoker)
        XCTAssertLessThanOrEqual(onScreen(native.content).maxY, anchorBox.minY + 1, "starts below invoker for bottom")

        try f.press("top")
        f.settle()
        XCTAssertTrue(p.menus.isOpen(pop) && entry.native === native && native.popover.isShown)
        XCTAssertGreaterThanOrEqual(onScreen(native.content).minY, anchorBox.maxY - 1, "moves above invoker for top")
        XCTAssertEqual(try XCTUnwrap(field.currentEditor() as? NSTextView).selectedRange(), selection)

        try f.press("left")
        f.settle()
        XCTAssertTrue(native.popover.isShown)
        XCTAssertLessThanOrEqual(onScreen(native.content).maxX, anchorBox.minX + 1, "moves left of invoker for left")

        try f.press("right")
        f.settle()
        XCTAssertTrue(native.popover.isShown)
        XCTAssertGreaterThanOrEqual(onScreen(native.content).minX, anchorBox.maxX - 1, "moves right of invoker for right")

        // Logical area direction flip: kernel emits newly resolved physical position_area ("left" -> "right" -> "left").
        p.apply(wireBatch([
            ["op": "style", "id": Int(pop.id), "style": ["position_area": "left", "position_area_authored": "inline-start"]],
            ["op": "language", "lang": "en", "dir": "ltr"],
        ]))
        f.settle()
        XCTAssertLessThanOrEqual(onScreen(native.content).maxX, anchorBox.minX + 1, "inline-start in LTR sits left")

        p.apply(wireBatch([
            ["op": "style", "id": Int(pop.id), "style": ["position_area": "right", "position_area_authored": "inline-start"]],
            ["op": "language", "lang": "ar", "dir": "rtl"],
        ]))
        f.settle()
        XCTAssertGreaterThanOrEqual(onScreen(native.content).minX, anchorBox.maxX - 1, "inline-start in RTL flips right")
        XCTAssertTrue(toggles.isEmpty, "re-anchoring emits no close/open toggle")
        XCTAssertEqual(try XCTUnwrap(field.currentEditor() as? NSTextView).selectedRange(), selection)

        // Adding a margin gap after opening with zero margin switches anchor view to contentView so AppKit applies the gap.
        let beforeGap = onScreen(native.content).minX
        p.apply(wireBatch([["op": "style", "id": Int(pop.id), "style": ["position_area": "right", "margin_left": 14.0]]]))
        f.settle()
        XCTAssertEqual(onScreen(native.content).minX, beforeGap + 14, accuracy: 2, "adding a facing margin while open moves the popover outward")
        XCTAssertTrue(native.positioning?.view === f.window.contentView)
        native.popover.animates = false
    }

    /// A toolbar-anchored popover switches between `show(relativeTo: item)` and
    /// view/edge anchoring when `position-area` is added or cleared while open.
    func testToolbarPopoverReanchorsWhenPositionAreaIsAddedAndClearedWhileOpen() throws {
        _ = NSApplication.shared
        let p = Presenter()
        let window = NSWindow(contentRect: NSRect(x: 240, y: 200, width: 480, height: 320), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        p.viewport.frame = NSRect(x: 0, y: 0, width: 480, height: 320)
        window.contentView = p.viewport
        window.orderFrontRegardless()
        defer { p.reset(); window.close() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "a"]],
            ["op": "create", "id": 20, "kind": "view", "props": ["navigationKey": "a"]],
            ["op": "create", "id": 10, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 11, "kind": "text", "props": ["text": "Library", "accessibilityRole": "heading", "accessibilityHeadingLevel": "1"]],
            ["op": "create", "id": 2, "kind": "button", "handlers": ["press"], "props": ["popovertarget": "bar-pop", "accessibilityLabel": "Filter"]],
            ["op": "create", "id": 3, "kind": "image", "props": ["symbolName": "line.3.horizontal.decrease"]],
            ["op": "create", "id": 15, "kind": "view", "props": [:]],
            ["op": "create", "id": 4, "kind": "view", "props": ["id": "bar-pop", "popover": "manual"]],
            ["op": "create", "id": 5, "kind": "text", "props": ["text": "Options"]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 10, "ids": [11, 2]],
            ["op": "children", "id": 4, "ids": [5]],
            ["op": "children", "id": 20, "ids": [10, 15, 4]],
            ["op": "children", "id": 1, "ids": [20]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 480.0, "h": 320.0],
            ["op": "frame", "id": 20, "x": 0.0, "y": 0.0, "w": 480.0, "h": 320.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 480.0, "h": 44.0],
            ["op": "frame", "id": 11, "x": 16.0, "y": 10.0, "w": 80.0, "h": 24.0],
            ["op": "frame", "id": 2, "x": 200.0, "y": 6.0, "w": 80.0, "h": 32.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 20.0, "h": 20.0],
            ["op": "frame", "id": 15, "x": 0.0, "y": 44.0, "w": 480.0, "h": 276.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 160.0, "h": 60.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 140.0, "h": 24.0],
        ]))
        XCTAssertTrue(p.toolbar.attach(to: window))
        window.layoutIfNeeded()
        let source = try XCTUnwrap(p.views[2]), pop = try XCTUnwrap(p.views[4])
        XCTAssertNotNil(p.toolbar.items[source.id])
        p.menus.show(pop, from: source)
        let native = try XCTUnwrap(p.menus.windowed.first)
        XCTAssertTrue(native.popover.isShown)
        XCTAssertNil(native.positioning, "unplaced toolbar popover anchors to its NSToolbarItem")

        p.apply(wireBatch([["op": "style", "id": 4, "style": ["position_area": "left"]]]))
        XCTAssertTrue(native.popover.isShown)
        XCTAssertNotNil(native.positioning, "adding position-area switches off the toolbar-item anchor")
        XCTAssertEqual(native.edge, .minX)

        p.apply(wireBatch([["op": "style", "id": 4, "style": [:]]]))
        XCTAssertTrue(native.popover.isShown)
        XCTAssertNil(native.positioning, "clearing position-area returns to the toolbar-item anchor")
        native.popover.animates = false
    }

    /// Clicking the window toolbar item whose transient `NSPopover` is already open
    /// must leave it closed rather than reopening it on mouse-up, while a click on a
    /// sibling toolbar item closes the first popover and opens the second.
    func testToolbarPopoverClickOnSameInvokerDismissesWithoutReopening() throws {
        _ = NSApplication.shared
        let p = Presenter()
        let window = NSWindow(contentRect: NSRect(x: 240, y: 200, width: 520, height: 320), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        p.viewport.frame = NSRect(x: 0, y: 0, width: 520, height: 320)
        window.contentView = p.viewport
        window.orderFrontRegardless()
        defer { p.reset(); window.close() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "a"]],
            ["op": "create", "id": 20, "kind": "view", "props": ["navigationKey": "a"]],
            ["op": "create", "id": 10, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 11, "kind": "text", "props": ["text": "Reader", "accessibilityRole": "heading", "accessibilityHeadingLevel": "1"]],
            ["op": "create", "id": 2, "kind": "button", "handlers": ["press"], "props": ["popovertarget": "pop-a", "accessibilityLabel": "Contents"]],
            ["op": "create", "id": 3, "kind": "image", "props": ["symbolName": "list.bullet"]],
            ["op": "create", "id": 6, "kind": "button", "handlers": ["press"], "props": ["popovertarget": "pop-b", "accessibilityLabel": "Search"]],
            ["op": "create", "id": 7, "kind": "image", "props": ["symbolName": "magnifyingglass"]],
            ["op": "create", "id": 12, "kind": "button", "handlers": ["press"],
             "props": ["popovertarget": "pop-c", "accessibilityLabel": "Style"],
             "style": ["text_color": [0.0, 122.0, 255.0, 255.0], "written": ["text_color"]]],
            ["op": "create", "id": 13, "kind": "text", "props": ["text": "Style"]],
            ["op": "create", "id": 15, "kind": "view", "props": [:]],
            ["op": "create", "id": 4, "kind": "view", "props": ["id": "pop-a", "popover": "auto"]],
            ["op": "create", "id": 5, "kind": "text", "props": ["text": "Chapters"]],
            ["op": "create", "id": 8, "kind": "view", "props": ["id": "pop-b", "popover": "auto"]],
            ["op": "create", "id": 9, "kind": "text", "props": ["text": "Find"]],
            ["op": "create", "id": 14, "kind": "view", "props": ["id": "pop-c", "popover": "auto"]],
            ["op": "create", "id": 16, "kind": "text", "props": ["text": "Theme"]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 6, "ids": [7]],
            ["op": "children", "id": 12, "ids": [13]],
            ["op": "children", "id": 10, "ids": [11, 2, 6, 12]],
            ["op": "children", "id": 4, "ids": [5]],
            ["op": "children", "id": 8, "ids": [9]],
            ["op": "children", "id": 14, "ids": [16]],
            ["op": "children", "id": 20, "ids": [10, 15, 4, 8, 14]],
            ["op": "children", "id": 1, "ids": [20]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 520.0, "h": 320.0],
            ["op": "frame", "id": 20, "x": 0.0, "y": 0.0, "w": 520.0, "h": 320.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 520.0, "h": 44.0],
            ["op": "frame", "id": 11, "x": 16.0, "y": 10.0, "w": 80.0, "h": 24.0],
            ["op": "frame", "id": 2, "x": 200.0, "y": 6.0, "w": 36.0, "h": 32.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 20.0, "h": 20.0],
            ["op": "frame", "id": 6, "x": 244.0, "y": 6.0, "w": 36.0, "h": 32.0],
            ["op": "frame", "id": 7, "x": 0.0, "y": 0.0, "w": 20.0, "h": 20.0],
            ["op": "frame", "id": 12, "x": 288.0, "y": 6.0, "w": 64.0, "h": 32.0],
            ["op": "frame", "id": 13, "x": 0.0, "y": 0.0, "w": 48.0, "h": 20.0],
            ["op": "frame", "id": 15, "x": 0.0, "y": 44.0, "w": 520.0, "h": 276.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 160.0, "h": 60.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 140.0, "h": 24.0],
            ["op": "frame", "id": 8, "x": 0.0, "y": 0.0, "w": 160.0, "h": 60.0],
            ["op": "frame", "id": 9, "x": 0.0, "y": 0.0, "w": 140.0, "h": 24.0],
            ["op": "frame", "id": 14, "x": 0.0, "y": 0.0, "w": 160.0, "h": 60.0],
            ["op": "frame", "id": 16, "x": 0.0, "y": 0.0, "w": 140.0, "h": 24.0],
        ]))
        XCTAssertTrue(p.toolbar.attach(to: window))
        window.layoutIfNeeded()
        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))

        let btnA = try XCTUnwrap(p.views[2]), popA = try XCTUnwrap(p.views[4])
        let btnB = try XCTUnwrap(p.views[6]), popB = try XCTUnwrap(p.views[8])
        let btnC = try XCTUnwrap(p.views[12]), popC = try XCTUnwrap(p.views[14])
        let itemA = try XCTUnwrap(p.toolbar.items[btnA.id])
        let itemB = try XCTUnwrap(p.toolbar.items[btnB.id])
        let itemC = try XCTUnwrap(p.toolbar.items[btnC.id])
        let frameRoot = try XCTUnwrap(window.contentView?.superview)

        func toolbarControl(for item: NSToolbarItem, in root: NSView) -> NSView? {
            if let view = item.view { return view }
            var stack: [NSView] = [root]
            while let cur = stack.popLast() {
                if let control = cur as? NSControl, control.tag == item.tag,
                   control.action == item.action, control.target === item.target {
                    return control
                }
                stack.append(contentsOf: cur.subviews)
            }
            return nil
        }

        let viewA = try XCTUnwrap(toolbarControl(for: itemA, in: frameRoot))
        let viewB = try XCTUnwrap(toolbarControl(for: itemB, in: frameRoot))
        let inkButtonC = try XCTUnwrap(itemC.view as? NSButton, "authored-ink toolbar button uses a custom NSButton item.view")

        func fireToolbarAction(for node: NodeView) throws {
            let item = try XCTUnwrap(p.toolbar.items[node.id])
            if let button = item.view as? NSButton {
                XCTAssertTrue(button.sendAction(button.action, to: button.target), "custom item.view button invokes performInkButton")
            } else {
                let action = try XCTUnwrap(item.action)
                XCTAssertTrue(NSApp.sendAction(action, to: item.target, from: item), "standard NSToolbarItem invokes performItem")
            }
        }

        /// Simulates the AppKit click sequence on `point`: on mouse-down AppKit starts closing
        /// the transient `NSPopover` (`popoverWillClose` fires synchronously while
        /// `NSApp.currentEvent == down`), optionally animates to `popoverDidClose` after an
        /// intervening non-click event, and on mouse-up (same `eventNumber`) the clicked toolbar
        /// item fires its target-action (`performItem` or `performInkButton`).
        func clickToolbar(
            at point: NSPoint,
            eventNumber: Int,
            dismissing native: NativePopover,
            animated: Bool = false,
            invoking target: NodeView?
        ) throws {
            native.popover.animates = animated
            let down = NSEvent.mouseEvent(with: .leftMouseDown, location: point, modifierFlags: [],
                                          timestamp: ProcessInfo.processInfo.systemUptime,
                                          windowNumber: window.windowNumber, context: nil,
                                          eventNumber: eventNumber, clickCount: 1, pressure: 1)!
            let up = NSEvent.mouseEvent(with: .leftMouseUp, location: point, modifierFlags: [],
                                        timestamp: ProcessInfo.processInfo.systemUptime + 0.01,
                                        windowNumber: window.windowNumber, context: nil,
                                        eventNumber: eventNumber, clickCount: 1, pressure: 0)!
            NSApp.postEvent(down, atStart: true)
            _ = NSApp.nextEvent(matching: .leftMouseDown, until: Date().addingTimeInterval(0.1), inMode: .default, dequeue: true)
            XCTAssertEqual(NSApp.currentEvent?.eventNumber, eventNumber)
            if native.popover.isShown { native.popover.close() }
            if animated {
                // Advance NSApp.currentEvent to a non-click event before the close animation
                // finishes so popoverDidClose cannot rely on currentEvent still being leftMouseDown.
                let moved = NSEvent.mouseEvent(with: .mouseMoved, location: point, modifierFlags: [],
                                               timestamp: ProcessInfo.processInfo.systemUptime + 0.005,
                                               windowNumber: window.windowNumber, context: nil,
                                               eventNumber: 0, clickCount: 0, pressure: 0)!
                NSApp.postEvent(moved, atStart: true)
                _ = NSApp.nextEvent(matching: .mouseMoved, until: Date().addingTimeInterval(0.1), inMode: .default, dequeue: true)
                XCTAssertEqual(NSApp.currentEvent?.type, .mouseMoved)
                gone(native)
            }
            NSApp.postEvent(up, atStart: true)
            _ = NSApp.nextEvent(matching: .leftMouseUp, until: Date().addingTimeInterval(0.1), inMode: .default, dequeue: true)
            XCTAssertEqual(NSApp.currentEvent?.eventNumber, eventNumber)
            if let target { try fireToolbarAction(for: target) }
        }

        // 1. Standard NSToolbarItem with animated close: popoverWillClose captures the click on
        // mouse-down so even after mouseMoved + animated popoverDidClose, mouse-up leaves popA closed.
        try fireToolbarAction(for: btnA)
        let nativeA = try XCTUnwrap(p.menus.windowed.first)
        XCTAssertTrue(p.menus.isOpen(popA) && nativeA.popover.isShown)
        let ptA = viewA.convert(NSPoint(x: viewA.bounds.midX, y: viewA.bounds.midY), to: nil)
        try clickToolbar(at: ptA, eventNumber: 71, dismissing: nativeA, animated: true, invoking: btnA)
        XCTAssertFalse(p.menus.isOpen(popA), "clicking the open popover's own toolbar item must not reopen it")

        // 2. A fresh click (new eventNumber) on the same toolbar item opens it again.
        let reopenUp = NSEvent.mouseEvent(with: .leftMouseUp, location: ptA, modifierFlags: [],
                                          timestamp: ProcessInfo.processInfo.systemUptime + 0.05,
                                          windowNumber: window.windowNumber, context: nil,
                                          eventNumber: 72, clickCount: 1, pressure: 0)!
        NSApp.postEvent(reopenUp, atStart: true)
        _ = NSApp.nextEvent(matching: .leftMouseUp, until: Date().addingTimeInterval(0.1), inMode: .default, dequeue: true)
        try fireToolbarAction(for: btnA)
        let nativeA2 = try XCTUnwrap(p.menus.windowed.first)
        XCTAssertTrue(p.menus.isOpen(popA) && nativeA2.popover.isShown)

        // 3. Clicking a sibling toolbar item closes popA and opens popB.
        let ptB = viewB.convert(NSPoint(x: viewB.bounds.midX, y: viewB.bounds.midY), to: nil)
        try clickToolbar(at: ptB, eventNumber: 73, dismissing: nativeA2, invoking: btnB)
        XCTAssertFalse(p.menus.isOpen(popA))
        let nativeB = try XCTUnwrap(p.menus.windowed.first)
        XCTAssertTrue(p.menus.isOpen(popB) && nativeB.popover.isShown)

        // 4. Clicking empty titlebar space hits the titlebar container outside every item control
        // and closes popB without marking event 74 as dismissing btnB.
        let emptyTitlebarPt = NSPoint(x: 120, y: window.frame.height - 14)
        let emptyHit = try XCTUnwrap(frameRoot.hitTest(emptyTitlebarPt), "empty titlebar coordinate must hit a titlebar view")
        XCTAssertFalse(emptyHit === viewB || emptyHit.isDescendant(of: viewB))
        XCTAssertFalse(p.toolbar.hits(btnB, view: emptyHit, at: emptyTitlebarPt))
        XCTAssertFalse(p.toolbar.hits(btnB, view: frameRoot, at: emptyTitlebarPt), "an ancestor container hit outside control bounds must not match")
        try clickToolbar(at: emptyTitlebarPt, eventNumber: 74, dismissing: nativeB, invoking: nil)
        XCTAssertFalse(p.menus.isOpen(popB))
        XCTAssertNotEqual(p.menus.dismissedByClick?.click, 74)

        // 5. Custom-view toolbar item (`item.view != nil`, `performInkButton`): clicking it while
        // open leaves popC closed through both animated dismissal and `performInkButton`.
        try fireToolbarAction(for: btnC)
        let nativeC = try XCTUnwrap(p.menus.windowed.first)
        XCTAssertTrue(p.menus.isOpen(popC) && nativeC.popover.isShown)
        let ptC = inkButtonC.convert(NSPoint(x: inkButtonC.bounds.midX, y: inkButtonC.bounds.midY), to: nil)
        try clickToolbar(at: ptC, eventNumber: 75, dismissing: nativeC, animated: true, invoking: btnC)
        XCTAssertFalse(p.menus.isOpen(popC), "clicking a custom-view toolbar item whose popover is open must not reopen it")

        // 6. A fresh click arriving while an animated close is still finishing must not be
        // overwritten into `dismissedByClick` when `popoverDidClose` lands.
        try fireToolbarAction(for: btnA)
        let nativeA3 = try XCTUnwrap(p.menus.windowed.first)
        XCTAssertTrue(p.menus.isOpen(popA) && nativeA3.popover.isShown)
        nativeA3.popover.animates = true
        let closeDown = NSEvent.mouseEvent(with: .leftMouseDown, location: ptA, modifierFlags: [],
                                           timestamp: ProcessInfo.processInfo.systemUptime + 0.10,
                                           windowNumber: window.windowNumber, context: nil,
                                           eventNumber: 76, clickCount: 1, pressure: 1)!
        NSApp.postEvent(closeDown, atStart: true)
        _ = NSApp.nextEvent(matching: .leftMouseDown, until: Date().addingTimeInterval(0.1), inMode: .default, dequeue: true)
        nativeA3.popover.close()
        XCTAssertEqual(p.menus.dismissedByClick?.click, 76, "popoverWillClose records the dismissing click")
        // Fresh click begins on the same toolbar item before the animated close reaches popoverDidClose.
        let freshDown = NSEvent.mouseEvent(with: .leftMouseDown, location: ptA, modifierFlags: [],
                                           timestamp: ProcessInfo.processInfo.systemUptime + 0.11,
                                           windowNumber: window.windowNumber, context: nil,
                                           eventNumber: 77, clickCount: 1, pressure: 1)!
        NSApp.postEvent(freshDown, atStart: true)
        _ = NSApp.nextEvent(matching: .leftMouseDown, until: Date().addingTimeInterval(0.1), inMode: .default, dequeue: true)
        gone(nativeA3)
        XCTAssertEqual(p.menus.dismissedByClick?.click, 76, "popoverDidClose must not overwrite dismissedByClick with the fresh click")
        let freshUp = NSEvent.mouseEvent(with: .leftMouseUp, location: ptA, modifierFlags: [],
                                         timestamp: ProcessInfo.processInfo.systemUptime + 0.12,
                                         windowNumber: window.windowNumber, context: nil,
                                         eventNumber: 77, clickCount: 1, pressure: 0)!
        NSApp.postEvent(freshUp, atStart: true)
        _ = NSApp.nextEvent(matching: .leftMouseUp, until: Date().addingTimeInterval(0.1), inMode: .default, dequeue: true)
        try fireToolbarAction(for: btnA)
        XCTAssertTrue(p.menus.isOpen(popA), "the fresh click must reopen popA")
    }
}
#endif
