// @ref LLP 1021 D2 — macOS `showPopover(source=)` with inline-run IDs:
// painted popover anchoring, NSMenu popUpPoint anchoring, native NSPopover
// anchoring, eligibility checks (inert / disabled), and sync close on run removal.
#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit

final class PopoverInlineSourceMacTests: XCTestCase {
    private var windows: [NSWindow] = []
    private var sessions: [ExactSession] = []

    override func tearDown() {
        for session in sessions { session.presenter.menus.reset(); session.destroy() }
        sessions = []
        for win in windows { win.close() }
        windows = []
        super.tearDown()
    }

    private func makeInlineFixture(painted: Bool) -> (Presenter, NSWindow) {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: painted ? "mac-inline-painted" : "mac-inline-native")
        sessions.append(session)
        let p = session.presenter
        p.menus.painted = painted
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 420, height: 320),
                           styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        win.isReleasedWhenClosed = false
        win.contentView = p.viewport
        win.orderFrontRegardless()
        win.layoutIfNeeded()
        windows.append(win)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text"],
            // Painted popover (position_try_fallbacks keeps it painted on macOS).
            ["op": "create", "id": 3, "kind": "view", "props": ["id": "painted-tip", "popover": "auto"],
             "style": ["position_area": "bottom span-right", "position_try_fallbacks": "flip-block"]],
            ["op": "create", "id": 4, "kind": "text", "props": ["text": "Painted"]],
            // Native NSPopover candidate (no position_try_fallbacks, plain content).
            ["op": "create", "id": 5, "kind": "view", "props": ["id": "native-tip", "popover": "auto"],
             "style": ["position_area": "bottom span-right"]],
            ["op": "create", "id": 6, "kind": "text", "props": ["text": "Native"]],
            // Menu-shaped popover for NSMenu popUpPoint verification.
            ["op": "create", "id": 7, "kind": "view", "props": ["id": "menu-tip", "popover": "auto", "accessibilityRole": "menu"],
             "style": ["position_area": "bottom span-right"]],
            ["op": "create", "id": 8, "kind": "button", "handlers": ["press"], "props": ["accessibilityLabel": "Copy"]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 5, "ids": [6]],
            ["op": "children", "id": 7, "ids": [8]],
            ["op": "children", "id": 1, "ids": [2, 3, 5, 7]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 420.0, "h": 320.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 40.0, "w": 380.0, "h": 40.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 100.0, "h": 32.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 100.0, "h": 32.0],
            ["op": "frame", "id": 7, "x": 0.0, "y": 0.0, "w": 120.0, "h": 40.0],
            ["op": "paragraph", "id": 2, "runs": [
                ["id": 10, "parent": 2, "paint": true, "props": ["text": "Leading prefix words "], "style": ["font_size": 16.0]],
                ["id": 11, "parent": 2, "paint": true, "props": ["text": "targetWord", "id": "word-run"], "style": ["font_size": 16.0]],
                ["id": 12, "parent": 2, "paint": true, "props": ["text": " inertWord", "id": "inert-run", "inert": "true"], "style": ["font_size": 16.0]],
                ["id": 13, "parent": 2, "paint": true, "props": ["text": " disabledWord", "id": "disabled-run", "disabled": "true"], "style": ["font_size": 16.0]],
            ]],
        ]))
        win.layoutIfNeeded()
        return (p, win)
    }

    func testShowPopoverWithInlineRunSourceAnchorsPaintedPopoverNSMenuAndChecksEligibility() throws {
        let (p, _) = makeInlineFixture(painted: true)

        let paragraph = try XCTUnwrap(p.views[2])
        let paintedPop = try XCTUnwrap(p.views[3])
        let menuPop = try XCTUnwrap(p.views[7])
        let run11 = try XCTUnwrap(p.inlineText(11))
        let runRect = paragraph.inlineRects(run11).reduce(CGRect.null) { $0.union($1) }
        XCTAssertFalse(runRect.isNull)
        XCTAssertGreaterThan(runRect.minX, 60, "targetWord must sit past the paragraph's leading edge")

        // Ordinary (non-anchor()) painted popover resolves inline-run id and anchors to the run's rect.
        XCTAssertEqual(p.popoverSource(named: "word-run")?.run, 11)
        p.menus.action("showPopover", ["painted-tip", "word-run"])
        XCTAssertTrue(p.menus.isOpen(paintedPop), "showPopover opens with an inline-run source")
        let entry = try XCTUnwrap(p.menus.entries.first { $0.popover === paintedPop })
        XCTAssertEqual(entry.run, 11)
        let popInParagraph = paintedPop.convert(paintedPop.bounds, to: paragraph)
        XCTAssertEqual(popInParagraph.minX, runRect.minX, accuracy: 2.0,
                       "painted popover aligns with inline run x (\(runRect.minX)), not paragraph's 0")

        // togglePopover closes it cleanly.
        p.menus.action("togglePopover", ["painted-tip", "word-run"])
        XCTAssertFalse(p.menus.isOpen(paintedPop))

        // Inert or disabled inline runs are rejected as sources for non-anchor() popovers.
        p.menus.action("showPopover", ["painted-tip", "inert-run"])
        XCTAssertFalse(p.menus.isOpen(paintedPop), "inert inline run must not open popover")
        p.menus.action("showPopover", ["painted-tip", "disabled-run"])
        XCTAssertFalse(p.menus.isOpen(paintedPop), "disabled inline run must not open popover")

        // NSMenu popUpPoint anchors to the inline run rather than the whole paragraph.
        let nsMenu = NSMenu(title: "")
        nsMenu.addItem(withTitle: "Copy", action: nil, keyEquivalent: "")
        let paragraphPoint = p.menus.popUpPoint(nsMenu, menuPop, in: paragraph, run: nil)
        let runPoint = p.menus.popUpPoint(nsMenu, menuPop, in: paragraph, run: 11)
        XCTAssertEqual(runPoint.x, runRect.minX, accuracy: 2.0,
                       "NSMenu popUpPoint must use the inline run's x")
        XCTAssertGreaterThan(runPoint.x - paragraphPoint.x, 50,
                             "inline run menu origin must differ from paragraph origin")

        // Removing the inline run closes an open auto popover anchored to it on sync.
        p.menus.action("showPopover", ["painted-tip", "word-run"])
        XCTAssertTrue(p.menus.isOpen(paintedPop))
        p.apply(wireBatch([
            ["op": "paragraph", "id": 2, "runs": [
                ["id": 10, "parent": 2, "paint": true, "props": ["text": "Leading prefix words "], "style": ["font_size": 16.0]],
            ]],
        ]))
        XCTAssertFalse(p.menus.isOpen(paintedPop), "removing the inline-run source closes the open auto popover")
    }

    func testShowPopoverWithInlineRunSourceOpensNativeNSPopover() throws {
        try XCTSkipIf(ExactEnv.agentMode, "native NSPopover presentation requires non-agent mode")
        let (p, _) = makeInlineFixture(painted: false)
        let paragraph = try XCTUnwrap(p.views[2])
        let nativePop = try XCTUnwrap(p.views[5])
        let run11 = try XCTUnwrap(p.inlineText(11))
        let runRect = paragraph.inlineRects(run11).reduce(CGRect.null) { $0.union($1) }
        XCTAssertGreaterThan(runRect.minX, 60)

        p.menus.action("showPopover", ["native-tip", "word-run"])
        XCTAssertTrue(p.menus.isOpen(nativePop), "native NSPopover opens from inline-run source")
        let entry = try XCTUnwrap(p.menus.entries.first { $0.popover === nativePop })
        XCTAssertEqual(entry.run, 11)
        let anchorRect = p.menus.anchor(paragraph, in: paragraph, run: 11)
        XCTAssertEqual(anchorRect.minX, runRect.minX, accuracy: 1.0)
        XCTAssertEqual(anchorRect.width, runRect.width, accuracy: 1.0)
        p.menus.action("hidePopover", ["native-tip"])
        XCTAssertFalse(p.menus.isOpen(nativePop))
    }
}
#endif
