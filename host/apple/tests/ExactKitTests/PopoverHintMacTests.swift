#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit

/// LLP 1021 D2 (#3617): `popover="hint"` stacking, painted presentation,
/// focus preservation, menu coexistence and computed-value fallback on macOS.
final class PopoverHintMacTests: XCTestCase, PopoverHintFixture {
    var windows: [NSWindow] = []
    override func tearDown() {
        for window in windows { window.close() }
        windows.removeAll()
        super.tearDown()
    }

    func testPopoverKindParsingIsAsciiCaseInsensitiveWithManualFallback() {
        let cases: [(String, PopoverKind)] = [
            ("", .auto), ("auto", .auto), ("AUTO", .auto), ("Auto", .auto),
            ("hint", .hint), ("HINT", .hint), ("Hint", .hint),
            ("manual", .manual), ("MANUAL", .manual),
            ("bogus", .manual), (" hint", .manual), ("hint ", .manual),
        ]
        for (raw, expected) in cases {
            XCTAssertEqual(PopoverKind.of(raw), expected, raw)
        }
    }

    func testHintTwoStackRulesLightDismissEscapeAndComputedValues() throws {
        let (p, w) = fixture(painted: true)
        defer { p.menus.reset() }
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }
        let panel = try XCTUnwrap(p.views[3])
        let inside = try XCTUnwrap(p.views[4])
        let save = try XCTUnwrap(p.views[5])
        let tip = try XCTUnwrap(p.views[6])
        let tip2 = try XCTUnwrap(p.views[8])
        let panel2 = try XCTUnwrap(p.views[10])
        let bogus = try XCTUnwrap(p.views[12])
        let outside = try XCTUnwrap(p.views[27])

        // Showing hint leaves open auto content popover open, keeping key window and first responder untouched.
        XCTAssertTrue(w.makeFirstResponder(save))
        let keyBefore = NSApp.keyWindow
        let responderBefore = w.firstResponder
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.menus.action("showPopover", ["tip", "save"])
        XCTAssertTrue(p.menus.isOpen(panel) && p.menus.isOpen(tip))
        XCTAssertTrue(NSApp.keyWindow === keyBefore)
        XCTAssertTrue(w.firstResponder === responderBefore)

        // Second hint ("HINT") closes first; auto stays. Another auto closes both.
        p.menus.action("showPopover", ["tip2", "save"])
        XCTAssertTrue(p.menus.isOpen(panel) && !p.menus.isOpen(tip) && p.menus.isOpen(tip2))
        p.menus.action("showPopover", ["panel2", "save"])
        XCTAssertTrue(!p.menus.isOpen(panel) && !p.menus.isOpen(tip2) && p.menus.isOpen(panel2))
        p.menus.action("hidePopover", ["panel2"])

        // Hint nested in auto closes with auto; auto inside hint closes when unrelated hint opens.
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.menus.action("showPopover", ["tip", "inside-btn"])
        XCTAssertTrue(p.menus.isOpen(panel) && p.menus.isOpen(tip))
        p.menus.action("hidePopover", ["panel"])
        XCTAssertTrue(!p.menus.isOpen(panel) && !p.menus.isOpen(tip))
        p.menus.action("showPopover", ["tip", "save"])
        p.menus.action("showPopover", ["panel2", "in-tip-btn"])
        p.menus.action("showPopover", ["tip2", "save"])
        XCTAssertTrue(!p.menus.isOpen(tip) && !p.menus.isOpen(panel2) && p.menus.isOpen(tip2))
        p.menus.action("hidePopover", ["tip2"])

        // Light dismiss: nested hint keeps both, auto closes hint only, outside closes both.
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.menus.action("showPopover", ["tip", "inside-btn"])
        click(tip, in: w, via: p)
        XCTAssertTrue(p.menus.isOpen(panel) && p.menus.isOpen(tip))
        click(inside, in: w, via: p)
        XCTAssertTrue(p.menus.isOpen(panel) && !p.menus.isOpen(tip))
        p.menus.action("showPopover", ["tip", "save"])
        click(outside, in: w, via: p)
        XCTAssertTrue(!p.menus.isOpen(panel) && !p.menus.isOpen(tip))

        // Escape closes hint first, then auto, protecting both from page Escape shortcut.
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.menus.action("showPopover", ["tip", "save"])
        pressEscape(in: w, via: p)
        XCTAssertTrue(!p.menus.isOpen(tip) && p.menus.isOpen(panel) && pressed.isEmpty)
        pressEscape(in: w, via: p)
        XCTAssertTrue(!p.menus.isOpen(panel) && pressed.isEmpty)

        // Computed "bogus" acts as "manual": ignores outside press and Escape, and does not block Escape shortcut.
        p.menus.action("showPopover", ["bogus", "save"])
        click(outside, in: w, via: p)
        pressEscape(in: w, via: p)
        XCTAssertTrue(p.menus.isOpen(bogus))
        XCTAssertEqual(pressed, [14])
    }

    /// A `manual` popover is in no stack, so its invoker makes nothing it holds a stacked popover's
    /// descendant (HTML's nearest inclusive open popover; Chromium leaves the same popovers open).
    func testAManualPopoverLinksNoStackThroughItsInvoker() throws {
        let (p, w) = fixture(painted: true)
        defer { p.menus.reset() }
        let panel = try XCTUnwrap(p.views[3])
        let tip = try XCTUnwrap(p.views[6])
        let tip2 = try XCTUnwrap(p.views[8])
        let manual = try XCTUnwrap(p.views[29])
        let open = { "open: \(p.menus.entries.map { $0.popover.props["id"] ?? "?" })" }

        // A hint shown from inside a manual popover the first hint opened replaces the first hint.
        p.menus.action("showPopover", ["tip", "save"])
        p.menus.action("showPopover", ["m", "in-tip-btn"])
        XCTAssertTrue(p.menus.isOpen(tip) && p.menus.isOpen(manual), open())
        p.menus.action("showPopover", ["tip2", "in-m-btn"])
        XCTAssertTrue(!p.menus.isOpen(tip) && p.menus.isOpen(manual) && p.menus.isOpen(tip2), open())
        p.menus.action("hidePopover", ["tip2"])
        p.menus.action("hidePopover", ["m"])

        // A press inside that manual popover is outside the hint.
        p.menus.action("showPopover", ["tip", "save"])
        p.menus.action("showPopover", ["m", "in-tip-btn"])
        click(manual, in: w, via: p)
        XCTAssertTrue(!p.menus.isOpen(tip) && p.menus.isOpen(manual), open())
        p.menus.action("hidePopover", ["m"])

        // Hiding an auto popover leaves a hint shown from a manual popover it opened.
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.menus.action("showPopover", ["m", "inside-btn"])
        p.menus.action("showPopover", ["tip", "in-m-btn"])
        p.menus.action("hidePopover", ["panel"])
        XCTAssertTrue(!p.menus.isOpen(panel) && p.menus.isOpen(manual) && p.menus.isOpen(tip), open())
    }

    /// Light dismiss resolves one topmost clicked popover (hint before auto) and derives both
    /// stacks from it; joining the hint stack on show derives surviving auto entries from that
    /// hint's ancestry rather than the shown popover's authored parent (HTML / Chromium 159).
    func testSingleEndpointForLightDismissAndHintStackShowMatchesChromium() throws {
        let (p, w) = fixture(painted: true)
        defer { p.menus.reset() }
        let panel = try XCTUnwrap(p.views[3])
        let tip = try XCTUnwrap(p.views[6])
        let tip2 = try XCTUnwrap(p.views[8])
        let panelToTip = try XCTUnwrap(p.views[38])
        let childAuto = try XCTUnwrap(p.views[39])
        let open = { "open: \(p.menus.entries.map { $0.popover.props["id"] ?? "?" })" }

        // Auto panel + unrelated hint: clicking a button in panel targeting hint keeps only hint.
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.menus.action("showPopover", ["tip", "save"])
        click(panelToTip, in: w, via: p)
        XCTAssertTrue(!p.menus.isOpen(panel) && p.menus.isOpen(tip), open())
        p.menus.action("hidePopover", ["tip"])

        // When the hint is nested in panel, clicking that button keeps both.
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.menus.action("showPopover", ["tip", "inside-btn"])
        click(panelToTip, in: w, via: p)
        XCTAssertTrue(p.menus.isOpen(panel) && p.menus.isOpen(tip), open())
        p.menus.action("hidePopover", ["panel"])

        // Auto panel + independent hint: showing an auto popover authored in panel with source
        // inside hint closes panel and keeps hint + the new popover.
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.menus.action("showPopover", ["tip", "save"])
        p.menus.action("showPopover", ["child-auto", "in-tip-btn"])
        XCTAssertTrue(!p.menus.isOpen(panel) && p.menus.isOpen(tip) && p.menus.isOpen(childAuto), open())
        // Its authored parent closed, the child stays open and drawn nowhere, so Escape closes it before the hint.
        p.apply(wireBatch([]))
        XCTAssertTrue(p.menus.isOpen(tip) && p.menus.isOpen(childAuto), "after batch: \(open())")
        XCTAssertTrue(childAuto.isHiddenOrHasHiddenAncestor && !tip.isHiddenOrHasHiddenAncestor)
        pressEscape(in: w, via: p)
        XCTAssertTrue(p.menus.isOpen(tip) && !p.menus.isOpen(childAuto), "Escape closes the unrendered child first: \(open())")
        p.menus.action("hidePopover", ["tip"])

        // Showing a second hint from inside an independent hint also closes the unrelated auto panel.
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.menus.action("showPopover", ["tip", "save"])
        p.menus.action("showPopover", ["tip2", "in-tip-btn"])
        XCTAssertTrue(!p.menus.isOpen(panel) && p.menus.isOpen(tip) && p.menus.isOpen(tip2), open())
        p.menus.action("hidePopover", ["tip"])

        // When the hint is nested in panel, showing child-auto from inside hint keeps all three.
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.menus.action("showPopover", ["tip", "inside-btn"])
        p.menus.action("showPopover", ["child-auto", "in-tip-btn"])
        XCTAssertTrue(p.menus.isOpen(panel) && p.menus.isOpen(tip) && p.menus.isOpen(childAuto), open())
        p.menus.reset()

        // Child hint authored in an independent hint with source in an auto panel closes the panel
        // and stays open across subsequent presenter batches (Chromium 159).
        let tipChild = try XCTUnwrap(p.views[49])
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.menus.action("showPopover", ["tip", "save"])
        p.menus.action("showPopover", ["tip-child", "inside-btn"])
        XCTAssertTrue(!p.menus.isOpen(panel) && p.menus.isOpen(tip) && p.menus.isOpen(tipChild), open())
        p.apply(wireBatch([]))
        XCTAssertTrue(p.menus.isOpen(tip) && p.menus.isOpen(tipChild), "after batch: \(open())")
        p.menus.reset()

        // Auto panel authored inside hint, opened before the hint: nearest open popover stops at
        // the auto panel on both source and target paths, and on light dismiss (Chromium 159).
        let tipAuto = try XCTUnwrap(p.views[41])
        let inTipAuto = try XCTUnwrap(p.views[51])
        let inTipAutoHint = try XCTUnwrap(p.views[52])
        let tipAutoToTip = try XCTUnwrap(p.views[54])
        p.menus.action("showPopover", ["tip-auto", "save"])
        p.menus.action("showPopover", ["tip", "save"])
        p.menus.action("showPopover", ["tip2", "in-tip-auto"])
        XCTAssertTrue(p.menus.isOpen(tipAuto) && p.menus.isOpen(tip2) && !p.menus.isOpen(tip), "source path: \(open())")
        p.menus.reset()

        p.menus.action("showPopover", ["tip-auto", "save"])
        p.menus.action("showPopover", ["tip", "save"])
        p.menus.action("showPopover", ["in-tip-auto-hint"])
        XCTAssertTrue(p.menus.isOpen(tipAuto) && p.menus.isOpen(inTipAutoHint) && !p.menus.isOpen(tip), "target path: \(open())")
        p.menus.reset()

        p.menus.action("showPopover", ["tip-auto"])
        p.menus.action("showPopover", ["tip", "save"])
        click(inTipAuto, in: w, via: p)
        XCTAssertTrue(p.menus.isOpen(tipAuto) && !p.menus.isOpen(tip), "light dismiss inside auto in hint: \(open())")
        p.menus.reset()

        p.menus.action("showPopover", ["tip-auto"])
        p.menus.action("showPopover", ["tip", "save"])
        click(tipAutoToTip, in: w, via: p)
        XCTAssertTrue(!p.menus.isOpen(tipAuto) && p.menus.isOpen(tip), "invoker targeting hint ranks above auto: \(open())")
        p.menus.reset()

        // Painted hint carrying role="menu" is no platform menu: showing a panel from a row
        // inside it keeps the row as source and joins the hint stack instead of closing the hint.
        let hintMenu = try XCTUnwrap(p.views[16])
        let hintMenuRow = try XCTUnwrap(p.views[17])
        p.menus.action("showPopover", ["hint-menu", "save"])
        p.menus.action("showPopover", ["panel", "hint-menu-row"])
        XCTAssertTrue(p.menus.isOpen(hintMenu) && p.menus.isOpen(panel), "hint role=menu stays open: \(open())")
        XCTAssertTrue(p.menus.entries.first { $0.popover === panel }?.source === hintMenuRow, "panel anchors to hint-menu-row")
        p.menus.action("hidePopover", ["hint-menu"])
        XCTAssertTrue(!p.menus.isOpen(hintMenu) && !p.menus.isOpen(panel), "closing hint-menu closes panel on its stack: \(open())")
    }

    /// `context(_:at:)` enforces HTML's two-stack rules once through `prepareShow`, so manual/bogus,
    /// inert, and hint-nested context popovers never pre-close open stacks, and re-presents an
    /// already-open context popover when a different row requests it.
    func testContextPopoverUsesSingleStackPlanForBogusHintNestedAndInertTargets() throws {
        let (p, w) = fixture(painted: true)
        defer { p.menus.reset() }
        let panel = try XCTUnwrap(p.views[3])
        let save = try XCTUnwrap(p.views[5])
        let tip = try XCTUnwrap(p.views[6])
        let bogus = try XCTUnwrap(p.views[12])
        let tipAuto = try XCTUnwrap(p.views[41])
        let inertMenu = try XCTUnwrap(p.views[43])
        let open = { "open: \(p.menus.entries.map { $0.popover.props["id"] ?? "?" })" }

        // Two rows sharing a painted auto contextPopover re-present it on the second row.
        let panelBtn = try XCTUnwrap(p.views[2])
        panelBtn.props["contextPopover"] = "panel"
        panelBtn.props["tabindex"] = "0"
        save.props["contextPopover"] = "panel"
        save.props["tabindex"] = "0"
        let ctxKey = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
                                                    windowNumber: w.windowNumber, context: nil, characters: "\u{F735}",
                                                    charactersIgnoringModifiers: "\u{F735}", isARepeat: false, keyCode: 0x6E))
        XCTAssertTrue(w.makeFirstResponder(panelBtn))
        XCTAssertTrue(p.routeKey(ctxKey, focused: true, in: w))
        flushCommonRunLoop()
        XCTAssertTrue(p.menus.isOpen(panel))
        XCTAssertTrue(p.menus.entries.first { $0.popover === panel }?.source === panelBtn)
        XCTAssertTrue(w.makeFirstResponder(save))
        XCTAssertTrue(p.routeKey(ctxKey, focused: true, in: w))
        flushCommonRunLoop()
        XCTAssertTrue(p.menus.isOpen(panel))
        XCTAssertTrue(p.menus.entries.first { $0.popover === panel }?.source === save, "second row re-anchors shared contextPopover")
        panelBtn.props.removeValue(forKey: "contextPopover")
        p.menus.reset()

        // A contextPopover naming computed "bogus" (.manual) closes neither auto nor hint.
        save.props["contextPopover"] = "bogus"
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.menus.action("showPopover", ["tip", "save"])
        p.menus.context(save, at: .zero)
        flushCommonRunLoop()
        XCTAssertTrue(p.menus.isOpen(panel) && p.menus.isOpen(tip) && p.menus.isOpen(bogus), open())
        p.menus.reset()

        // A contextPopover from outside a hint naming an auto popover authored inside it keeps the hint.
        save.props["contextPopover"] = "tip-auto"
        p.menus.action("showPopover", ["tip", "save"])
        p.menus.context(save, at: .zero)
        flushCommonRunLoop()
        XCTAssertTrue(p.menus.isOpen(tip) && p.menus.isOpen(tipAuto), open())
        p.menus.reset()

        // An inert menu-shaped auto contextPopover refuses to open and closes nothing.
        var inertTracked = false
        let center = NotificationCenter.default
        let guardMenu = center.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil) { note in
            guard let menu = note.object as? NSMenu else { return }
            inertTracked = true
            RunLoop.current.perform(inModes: [.eventTracking, .default]) { menu.cancelTrackingWithoutAnimation() }
        }
        defer { center.removeObserver(guardMenu) }
        save.props["contextPopover"] = "inert-menu"
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.menus.action("showPopover", ["tip", "save"])
        p.menus.context(save, at: .zero)
        flushCommonRunLoop()
        XCTAssertFalse(inertTracked, "inert contextPopover must never track an NSMenu")
        XCTAssertTrue(p.menus.isOpen(panel) && p.menus.isOpen(tip) && !p.menus.isOpen(inertMenu), open())
    }

    /// A native menu's row is hidden once the menu has closed, when its pick presses: the hint it shows
    /// opens from the menu's invoker, whether or not the menu carries `role="menu"`.
    func testANativeMenuRowShowsItsHintFromTheMenusInvoker() throws {
        try XCTSkipIf(ExactEnv.agentMode, "the agent paints every menu (LLP 1021 D4)")
        for withRole in [true, false] {
            let (p, _) = fixture(painted: false)
            defer { p.menus.reset() }
            let menuButton = try XCTUnwrap(p.views[23])
            let menuPop = try XCTUnwrap(p.views[24])
            let tip = try XCTUnwrap(p.views[6])
            if !withRole { menuPop.props.removeValue(forKey: "accessibilityRole") }
            var picked = false
            let center = NotificationCenter.default
            let began = center.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil) { note in
                guard let menu = note.object as? NSMenu, let row = menu.items.firstIndex(where: { $0.title == "Explain" }) else { return }
                RunLoop.current.perform(inModes: [.eventTracking, .default]) {
                    menu.performActionForItem(at: row)
                    picked = true
                    menu.cancelTracking()
                }
            }
            defer { center.removeObserver(began) }
            p.menus.action("showPopover", ["menu", "menu-btn"])
            waitFor("the picked row's hint (withRole=\(withRole))", cap: 5,
                    facts: { "picked=\(picked) menuOpen=\(p.menus.isOpen(menuPop))" }) { p.menus.isOpen(tip) }
            XCTAssertTrue(picked && !p.menus.isOpen(menuPop), "withRole=\(withRole)")
            XCTAssertTrue(p.menus.entries.first { $0.popover === tip }?.source === menuButton, "withRole=\(withRole)")
        }

        // The same when the native menu is authored inside an open content popover: closing the
        // menu still recovers its invoker for both a hint and a non-menu auto popover.
        for (withRole, targetId, rowTitle) in [(true, "tip", "Explain"), (false, "tip", "Explain"), (true, "panel2", "Details")] {
            let (p, _) = fixture(painted: false)
            defer {
                for native in p.menus.windowed { native.popover.animates = false }
                p.menus.reset()
            }
            p.apply(wireBatch([
                ["op": "create", "id": 60, "kind": "button", "props": ["popovertarget": "panel2"]],
                ["op": "create", "id": 61, "kind": "text", "props": ["text": "Details"]],
                ["op": "frame", "id": 60, "x": 0, "y": 60, "w": 120, "h": 30],
                ["op": "frame", "id": 61, "x": 8, "y": 4, "w": 80, "h": 20],
                ["op": "children", "id": 60, "ids": [61]],
                ["op": "children", "id": 24, "ids": [25, 31, 60]],
                ["op": "children", "id": 3, "ids": [28, 4, 38, 39, 46, 23, 24]],
                ["op": "children", "id": 1, "ids": [2, 5, 14, 27, 37, 3, 6, 8, 10, 12, 16, 19, 29, 34, 43, 47]],
            ]))
            let panel = try XCTUnwrap(p.views[3])
            let menuButton = try XCTUnwrap(p.views[23])
            let menuPop = try XCTUnwrap(p.views[24])
            let target = try XCTUnwrap(targetId == "tip" ? p.views[6] : p.views[10])
            if !withRole { menuPop.props.removeValue(forKey: "accessibilityRole") }
            var picked = false
            let center = NotificationCenter.default
            let began = center.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil) { note in
                guard let menu = note.object as? NSMenu, let row = menu.items.firstIndex(where: { $0.title == rowTitle }) else { return }
                RunLoop.current.perform(inModes: [.eventTracking, .default]) {
                    menu.performActionForItem(at: row)
                    picked = true
                    menu.cancelTracking()
                }
            }
            defer { center.removeObserver(began) }
            p.menus.action("showPopover", ["panel", "panel-btn"])
            p.menus.windowed.first { $0.node === panel }?.popover.animates = false
            p.menus.action("showPopover", ["menu", "menu-btn"])
            waitFor("the picked row's \(targetId) inside open panel (withRole=\(withRole))", cap: 5,
                    facts: { "picked=\(picked) panelOpen=\(p.menus.isOpen(panel)) menuOpen=\(p.menus.isOpen(menuPop))" }) { p.menus.isOpen(target) }
            XCTAssertTrue(picked && p.menus.isOpen(panel) && !p.menus.isOpen(menuPop), "\(targetId) withRole=\(withRole)")
            XCTAssertTrue(p.menus.entries.first { $0.popover === target }?.source === menuButton, "\(targetId) withRole=\(withRole)")
        }
    }

    func testStatusButtonOpensButtonRowHintManualAndBogusPopoversAndManualOneButtonAlertStaysNSAlert() throws {
        // Status-bar button targeting button-row hint or bogus popovers skips NSMenu and opens
        // them even though StatusItemHost hides the authored button; explicit popover="manual"
        // keeps its existing native NSMenu (and accessory Quit item via InvokerMenu).
        for (mode, painted) in [("hint", false), ("bogus", false), ("hint", true), ("bogus", true), ("manual", false)] {
            let (p, _) = fixture(painted: painted)
            defer {
                for native in p.menus.windowed { native.popover.animates = false }
                p.menus.reset()
                p.statusItems.reset()
            }
            p.apply(wireBatch([
                ["op": "create", "id": 70, "kind": "button", "props": ["id": "status-btn", "menuPlacement": "status", "popovertarget": "status-pop"]],
                ["op": "create", "id": 71, "kind": "text", "props": ["text": "Status"]],
                ["op": "create", "id": 72, "kind": "view", "props": ["id": "status-pop", "popover": mode]],
                ["op": "create", "id": 73, "kind": "button", "props": ["popovertarget": "status-pop", "popovertargetaction": "hide"], "handlers": ["press"]],
                ["op": "create", "id": 74, "kind": "text", "props": ["text": "Item"]],
                ["op": "frame", "id": 70, "x": 10, "y": 10, "w": 60, "h": 24],
                ["op": "frame", "id": 71, "x": 0, "y": 0, "w": 50, "h": 18],
                ["op": "frame", "id": 72, "x": 0, "y": 0, "w": 120, "h": 40],
                ["op": "frame", "id": 73, "x": 0, "y": 0, "w": 120, "h": 30],
                ["op": "frame", "id": 74, "x": 8, "y": 4, "w": 80, "h": 20],
                ["op": "children", "id": 70, "ids": [71]],
                ["op": "children", "id": 73, "ids": [74]],
                ["op": "children", "id": 72, "ids": [73]],
                ["op": "children", "id": 1, "ids": [2, 5, 14, 23, 27, 37, 3, 6, 8, 10, 12, 16, 19, 24, 29, 34, 43, 47, 70, 72]],
            ]))
            let statusBtn = try XCTUnwrap(p.views[70])
            let statusPop = try XCTUnwrap(p.views[72])
            let barButton = try XCTUnwrap(p.statusItems.button(for: statusBtn))
            XCTAssertTrue(p.statusItems.places(statusBtn) && statusBtn.isHidden, "mode=\(mode) painted=\(painted)")
            if mode == "manual" {
                let menu = try XCTUnwrap(p.statusItems.items[70]?.menu as? InvokerMenu, "explicit manual keeps its status NSMenu")
                let reply = try XCTUnwrap(p.statusItems.agentClick(statusBtn))
                XCTAssertEqual(reply["menu"] as? [String], ["Item"])
                XCTAssertEqual(menu.items.map(\.title), ["Item"])
                continue
            }
            XCTAssertNil(p.statusItems.items[70]?.menu, "\(mode) popover is no NSMenu")
            _ = p.statusItems.agentClick(statusBtn)
            XCTAssertTrue(p.menus.isOpen(statusPop), "status button opens \(mode) (painted=\(painted))")
            let entry = try XCTUnwrap(p.menus.entries.first { $0.popover === statusPop })
            XCTAssertNil(entry.menu, "not an NSMenu")
            if mode == "hint" {
                XCTAssertNil(entry.native, "hint stays painted")
                XCTAssertTrue(statusPop.superview is PopoverLayer)
            } else if !painted {
                let native = try XCTUnwrap(entry.native, "windowed \(mode) presents an NSPopover")
                native.popover.animates = false
                XCTAssertEqual(native.popover.behavior, .applicationDefined)
                if barButton.window?.isVisible == true, barButton.window!.frame.height > 0 {
                    XCTAssertTrue(native.positioning?.view === barButton || native.positioning?.view === barButton.window?.contentView)
                }
            }
            p.apply(wireBatch([]))
            XCTAssertTrue(p.menus.isOpen(statusPop), "stays open across batch for \(mode) (painted=\(painted))")
            if mode == "hint" {
                p.apply(wireBatch([["op": "style", "id": 70, "style": ["display": "none"]]]))
                XCTAssertFalse(p.menus.isOpen(statusPop), "hiding the status button closes its hint")
            }
        }

        // Literal popover="manual" role="alertdialog" with text and one closing button keeps
        // its one-button NSAlert sheet and Return default while ignoring Escape and outside clicks;
        // a literal manual alert's cancel answers Escape as before, a bogus one's does not; a bogus
        // chooser never becomes NSMenu.
        let (p, w) = fixture(painted: false)
        defer {
            p.alerts.reset()
            for native in p.menus.windowed { native.popover.animates = false }
            p.menus.reset()
        }
        p.apply(wireBatch([
            ["op": "create", "id": 80, "kind": "view", "props": ["id": "one-btn-alert", "popover": "manual", "accessibilityRole": "alertdialog", "accessibilityLabel": "Saved"]],
            ["op": "create", "id": 81, "kind": "text", "props": ["text": "Your draft was saved."]],
            ["op": "create", "id": 82, "kind": "button", "props": ["popovertarget": "one-btn-alert", "popovertargetaction": "hide"]],
            ["op": "create", "id": 83, "kind": "text", "props": ["text": "OK"]],
            ["op": "create", "id": 84, "kind": "view", "props": ["id": "bogus-alert", "popover": "bogus", "accessibilityRole": "alertdialog", "accessibilityLabel": "Delete?"]],
            ["op": "create", "id": 85, "kind": "text", "props": ["text": "Cannot undo."]],
            ["op": "create", "id": 86, "kind": "button", "props": ["popovertarget": "bogus-alert", "popovertargetaction": "hide"], "handlers": ["press"]],
            ["op": "create", "id": 87, "kind": "text", "props": ["text": "Delete"]],
            ["op": "create", "id": 88, "kind": "button", "props": ["popovertarget": "bogus-alert", "popovertargetaction": "hide"]],
            ["op": "create", "id": 89, "kind": "text", "props": ["text": "Cancel"]],
            ["op": "create", "id": 93, "kind": "view", "props": ["id": "manual-alert", "popover": "manual", "accessibilityRole": "alertdialog", "accessibilityLabel": "Delete?"]],
            ["op": "create", "id": 94, "kind": "text", "props": ["text": "Cannot undo."]],
            ["op": "create", "id": 95, "kind": "button", "props": ["popovertarget": "manual-alert", "popovertargetaction": "hide"], "handlers": ["press"]],
            ["op": "create", "id": 96, "kind": "text", "props": ["text": "Delete"]],
            ["op": "create", "id": 97, "kind": "button", "props": ["popovertarget": "manual-alert", "popovertargetaction": "hide"]],
            ["op": "create", "id": 98, "kind": "text", "props": ["text": "Cancel"]],
            ["op": "create", "id": 90, "kind": "view", "props": ["id": "bogus-chooser", "popover": "bogus", "accessibilityRole": "alertdialog"]],
            ["op": "create", "id": 91, "kind": "button", "props": ["popovertarget": "bogus-chooser", "popovertargetaction": "hide"], "handlers": ["press"]],
            ["op": "create", "id": 92, "kind": "text", "props": ["text": "First"]],
            ["op": "frame", "id": 80, "x": 0, "y": 0, "w": 200, "h": 100],
            ["op": "frame", "id": 81, "x": 8, "y": 8, "w": 160, "h": 20],
            ["op": "frame", "id": 82, "x": 8, "y": 40, "w": 80, "h": 28],
            ["op": "frame", "id": 83, "x": 0, "y": 0, "w": 40, "h": 18],
            ["op": "frame", "id": 84, "x": 0, "y": 0, "w": 200, "h": 100],
            ["op": "frame", "id": 85, "x": 8, "y": 8, "w": 160, "h": 20],
            ["op": "frame", "id": 86, "x": 8, "y": 40, "w": 80, "h": 28],
            ["op": "frame", "id": 87, "x": 0, "y": 0, "w": 60, "h": 18],
            ["op": "frame", "id": 88, "x": 96, "y": 40, "w": 80, "h": 28],
            ["op": "frame", "id": 89, "x": 0, "y": 0, "w": 60, "h": 18],
            ["op": "frame", "id": 93, "x": 0, "y": 0, "w": 200, "h": 100],
            ["op": "frame", "id": 94, "x": 8, "y": 8, "w": 160, "h": 20],
            ["op": "frame", "id": 95, "x": 8, "y": 40, "w": 80, "h": 28],
            ["op": "frame", "id": 96, "x": 0, "y": 0, "w": 60, "h": 18],
            ["op": "frame", "id": 97, "x": 96, "y": 40, "w": 80, "h": 28],
            ["op": "frame", "id": 98, "x": 0, "y": 0, "w": 60, "h": 18],
            ["op": "frame", "id": 90, "x": 0, "y": 0, "w": 160, "h": 60],
            ["op": "frame", "id": 91, "x": 8, "y": 8, "w": 100, "h": 28],
            ["op": "frame", "id": 92, "x": 0, "y": 0, "w": 60, "h": 18],
            ["op": "children", "id": 82, "ids": [83]],
            ["op": "children", "id": 80, "ids": [81, 82]],
            ["op": "children", "id": 86, "ids": [87]],
            ["op": "children", "id": 88, "ids": [89]],
            ["op": "children", "id": 84, "ids": [85, 86, 88]],
            ["op": "children", "id": 95, "ids": [96]],
            ["op": "children", "id": 97, "ids": [98]],
            ["op": "children", "id": 93, "ids": [94, 95, 97]],
            ["op": "children", "id": 91, "ids": [92]],
            ["op": "children", "id": 90, "ids": [91]],
            ["op": "children", "id": 1, "ids": [2, 5, 14, 23, 27, 37, 3, 6, 8, 10, 12, 16, 19, 24, 29, 34, 43, 47, 80, 84, 90, 93]],
        ]))
        let oneBtn = try XCTUnwrap(p.views[80])
        let bogusAlert = try XCTUnwrap(p.views[84])
        let bogusChooser = try XCTUnwrap(p.views[90])
        XCTAssertTrue(p.menus.isConfirmation(oneBtn))
        let plan = try XCTUnwrap(p.alerts.plan(of: oneBtn, popover: true))
        XCTAssertEqual(plan.defaultRow, 0)
        p.menus.action("showPopover", ["one-btn-alert", "save"])
        let owner = try XCTUnwrap(p.alerts.presented)
        XCTAssertEqual(owner.defaultRow, 0)
        XCTAssertTrue(w.attachedSheet === owner.alert.window)
        XCTAssertFalse(p.alerts.key("Escape"), "one-button manual alert ignores Escape")
        XCTAssertTrue(p.alerts.presented === owner)
        XCTAssertTrue(p.alerts.key("Enter"), "Return activates the default OK button")
        XCTAssertNil(p.alerts.presented)

        p.menus.action("showPopover", ["manual-alert", "save"])
        let manualOwner = try XCTUnwrap(p.alerts.presented)
        XCTAssertEqual(manualOwner.alert.buttons.map(\.keyEquivalent), ["", "\u{1b}"], "a literal manual alert's cancel keeps Escape")
        // A computed value moved outside the four while the alert shows takes its cancel's Escape away, and back.
        p.apply(wireBatch([["op": "props", "id": 93, "set": ["popover": "bogus"]]]))
        XCTAssertTrue(try p.alerts.presented === manualOwner && p.alerts.shows(XCTUnwrap(p.views[93])))
        XCTAssertEqual(manualOwner.alert.buttons.map(\.keyEquivalent), ["", ""], "manual turned bogus binds no Escape")
        XCTAssertFalse(p.alerts.key("Escape"))
        p.apply(wireBatch([["op": "props", "id": 93, "set": ["popover": "manual"]]]))
        XCTAssertEqual(manualOwner.alert.buttons.map(\.keyEquivalent), ["", "\u{1b}"], "bogus turned manual binds Escape again")
        XCTAssertTrue(p.alerts.key("Escape"))
        XCTAssertNil(p.alerts.presented)

        XCTAssertTrue(p.menus.isConfirmation(bogusAlert))
        // Without a source, showPopover on a bogus alert preserves open auto and hint popovers.
        let panel = try XCTUnwrap(p.views[3])
        let tip = try XCTUnwrap(p.views[6])
        p.menus.painted = true
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.menus.action("showPopover", ["tip", "save"])
        p.menus.action("showPopover", ["bogus-alert"])
        let bogusOwner = try XCTUnwrap(p.alerts.presented)
        XCTAssertTrue(p.alerts.isOpenAsPopover(bogusAlert))
        XCTAssertTrue(p.menus.isOpen(panel) && p.menus.isOpen(tip), "sourceless bogus alert keeps auto panel and hint open")
        XCTAssertEqual(bogusOwner.alert.buttons.map(\.keyEquivalent), ["", ""], "a bogus alert binds no Escape")
        XCTAssertFalse(p.alerts.key("Escape"))
        XCTAssertTrue(p.alerts.presented === bogusOwner)
        p.alerts.reset()
        p.menus.reset()
        p.menus.painted = false

        p.menus.action("showPopover", ["bogus-chooser", "save"])
        XCTAssertTrue(p.menus.isOpen(bogusChooser))
        XCTAssertNil(p.menus.entries.first { $0.popover === bogusChooser }?.menu, "a bogus chooser never becomes NSMenu")
    }

    func testHintStaysPaintedBesideNSPopoverAndTrackingNSMenuAndSkipsNativePresentations() throws {
        try XCTSkipIf(ExactEnv.agentMode, "the agent paints every popover (LLP 1021 D4)")
        let (p, w) = fixture(painted: false)
        defer {
            for native in p.menus.windowed { native.popover.animates = false }
            p.menus.reset()
        }
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }
        let panel = try XCTUnwrap(p.views[3])
        let panelField = try XCTUnwrap(p.views[46])
        let tip = try XCTUnwrap(p.views[6])
        let tipFocus = try XCTUnwrap(p.views[47])
        let tipField = try XCTUnwrap(p.views[48])
        let bogus = try XCTUnwrap(p.views[12])
        let bogusMenu = try XCTUnwrap(p.views[34])
        let bogusMenuBtn = try XCTUnwrap(p.views[37])
        let hintMenu = try XCTUnwrap(p.views[16])
        let hintAlert = try XCTUnwrap(p.views[19])
        let menuPop = try XCTUnwrap(p.views[24])

        // An NSPopover (auto) that a hint shown in the page leaves open is painted in its place, beneath the hint,
        // for good; the hint is never an NSPopover.
        p.menus.action("showPopover", ["panel", "panel-btn"])
        XCTAssertNotNil(p.menus.windowed.first { $0.node === panel })
        p.menus.action("showPopover", ["tip", "save"])
        XCTAssertTrue(p.menus.isOpen(panel) && p.menus.isOpen(tip) && p.menus.windowed.isEmpty)
        let panelLayer = try XCTUnwrap(panel.superview as? PopoverLayer), tipLayer = try XCTUnwrap(tip.superview as? PopoverLayer)
        XCTAssertTrue(panelLayer.superview === p.viewport && tipLayer.superview === p.viewport)
        XCTAssertLessThan(try XCTUnwrap(p.viewport.subviews.firstIndex(of: panelLayer)), try XCTUnwrap(p.viewport.subviews.firstIndex(of: tipLayer)))
        p.menus.action("hidePopover", ["tip"])
        p.apply(wireBatch([["op": "style", "id": 3, "style": ["position_try_fallbacks": "flip-block"]]]))
        p.apply(wireBatch([["op": "style", "id": 3, "style": [:]]]))
        XCTAssertTrue(p.menus.windowed.isEmpty && panel.superview is PopoverLayer, "painted for good")
        p.menus.action("hidePopover", ["panel"])

        // One in the window the hint is painted in stays AppKit's, and keeps the keyboard.
        p.menus.action("showPopover", ["panel", "panel-btn"])
        let native = try XCTUnwrap(p.menus.windowed.first { $0.node === panel })
        native.popover.animates = false
        let panelWindow = try XCTUnwrap(native.window)
        let keyBefore = NSApp.keyWindow

        // A hint shown from inside the NSPopover is drawn in its window, and Escape on an
        // autofocused hint restores that window's previous editor and selection.
        let field = try XCTUnwrap(panelField.field)
        XCTAssertTrue(panelWindow.makeFirstResponder(field))
        let expectedRange = NSRange(location: 1, length: 3)
        try XCTUnwrap(panelWindow.firstResponder as? NSTextView).setSelectedRange(expectedRange)
        p.menus.action("showPopover", ["tip-focus", "inside-btn"])
        XCTAssertTrue(p.menus.isOpen(panel) && p.menus.isOpen(tipFocus) && tipFocus.window === panelWindow)
        XCTAssertTrue(p.menus.focusOwner(panelWindow) === tipField.field)
        pressEscape(in: panelWindow, via: p)
        XCTAssertTrue(p.menus.isOpen(panel) && !p.menus.isOpen(tipFocus))
        XCTAssertTrue(p.menus.focusOwner(panelWindow) === field, "previous editor in NSPopover restored")
        XCTAssertEqual((panelWindow.firstResponder as? NSTextView)?.selectedRange(), expectedRange)

        p.menus.action("showPopover", ["tip", "inside-btn"])
        p.menus.layout()
        XCTAssertTrue(p.menus.isOpen(panel) && native.popover.isShown && p.menus.isOpen(tip))
        XCTAssertTrue(tip.window === panelWindow && !tip.isHiddenOrHasHiddenAncestor)
        XCTAssertTrue(NSApp.keyWindow === keyBefore)
        p.menus.action("hidePopover", ["panel"])
        XCTAssertFalse(p.menus.isOpen(tip))

        // An auto popover authored in the NSPopover, shown from an independent hint, closes that NSPopover
        // and is open and drawn nowhere: painted with its layer hidden, never an NSPopover of its own.
        let childAuto = try XCTUnwrap(p.views[39])
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.menus.windowed.first { $0.node === panel }?.popover.animates = false
        p.menus.action("showPopover", ["tip", "save"])
        p.menus.action("showPopover", ["child-auto", "in-tip-btn"])
        p.apply(wireBatch([]))
        let childEntry = try XCTUnwrap(p.menus.entries.first { $0.popover === childAuto })
        XCTAssertTrue(!p.menus.isOpen(panel) && p.menus.isOpen(tip) && childEntry.native == nil && childEntry.menu == nil)
        XCTAssertTrue(childAuto.isHiddenOrHasHiddenAncestor && !tip.isHiddenOrHasHiddenAncestor)
        p.menus.action("hidePopover", ["tip"])
        XCTAssertFalse(p.menus.isOpen(childAuto))

        // Computed "bogus" (plain or button-row) is an .applicationDefined NSPopover, never NSMenu
        // or toolbar menu, and ignores Escape; hint menu and alert stay painted.
        p.menus.action("showPopover", ["bogus", "save"])
        let bogusNative = try XCTUnwrap(p.menus.windowed.first { $0.node === bogus })
        bogusNative.popover.animates = false
        XCTAssertEqual(bogusNative.popover.behavior, .applicationDefined)
        p.menus.action("hidePopover", ["bogus"])
        XCTAssertFalse(p.menus.isMenuShaped(bogusMenu))
        XCTAssertNil(p.menus.toolbarPopover(of: bogusMenuBtn))
        p.menus.action("showPopover", ["bogus-menu", "bogus-menu-btn"])
        XCTAssertNil(p.menus.entries.first { $0.popover === bogusMenu }?.menu)
        let bogusMenuNative = try XCTUnwrap(p.menus.windowed.first { $0.node === bogusMenu })
        bogusMenuNative.popover.animates = false
        XCTAssertEqual(bogusMenuNative.popover.behavior, .applicationDefined)
        pressEscape(in: try XCTUnwrap(bogusMenuNative.window), via: p)
        pressEscape(in: w, via: p)
        XCTAssertTrue(p.menus.isOpen(bogusMenu))
        XCTAssertEqual(pressed, [14, 14])
        p.menus.action("hidePopover", ["bogus-menu"])

        XCTAssertFalse(p.menus.isMenuShaped(hintMenu))
        XCTAssertFalse(p.menus.isConfirmation(hintAlert))
        XCTAssertNil(p.alerts.plan(of: hintAlert, popover: true))
        p.menus.action("showPopover", ["hint-menu", "save"])
        XCTAssertTrue(p.menus.isOpen(hintMenu) && hintMenu.superview is PopoverLayer)
        p.menus.action("showPopover", ["hint-alert", "save"])
        XCTAssertTrue(p.menus.isOpen(hintAlert) && hintAlert.superview is PopoverLayer && p.alerts.presented == nil)
        p.menus.action("hidePopover", ["hint-alert"])

        // A tracking NSMenu transitions to painted when a newer hint opens so Escape closes the hint first, then the menu.
        let tip2 = try XCTUnwrap(p.views[8])
        var menuToggles: [String] = []
        menuPop.handlers.insert("toggle")
        p.onClipboard = { id, kind, payload in if id == menuPop.id, kind == 50 { menuToggles.append(payload) } }
        p.menus.action("showPopover", ["menu", "menu-btn"])
        let nsMenu = try XCTUnwrap(p.menus.entries.first { $0.popover === menuPop }?.menu)
        var tracked = false, ended = false, timedOut = false
        let center = NotificationCenter.default
        let began = center.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nsMenu, queue: nil) { _ in
            RunLoop.current.perform(inModes: [.eventTracking, .default]) {
                p.menus.action("showPopover", ["tip", "save"])
                tracked = true
                RunLoop.main.add(Timer(timeInterval: 0.5, repeats: false) { _ in
                    guard !ended else { return }
                    timedOut = true
                    nsMenu.cancelTrackingWithoutAnimation()
                }, forMode: .common)
            }
        }
        let finished = center.addObserver(forName: NSMenu.didEndTrackingNotification, object: nsMenu, queue: nil) { _ in ended = true }
        defer { center.removeObserver(began); center.removeObserver(finished) }
        waitFor("the coexisting menu to hand off from NSMenu tracking", facts: { "tracked=\(tracked) ended=\(ended)" }) { tracked && ended }
        XCTAssertFalse(timedOut, "handoff must end NSMenu tracking itself")
        waitForMainQueue()
        XCTAssertTrue(p.menus.isOpen(menuPop) && p.menus.isOpen(tip), "handoff keeps menu and tip open")
        XCTAssertNil(p.menus.entries.first { $0.popover === menuPop }?.menu, "menu transitioned to painted")
        XCTAssertTrue(menuPop.superview is PopoverLayer && tip.superview is PopoverLayer)
        XCTAssertEqual(menuToggles, ["closed,open"], "handoff fires no closed toggle")
        pressed.removeAll()
        pressEscape(in: w, via: p)
        XCTAssertTrue(p.menus.isOpen(menuPop) && !p.menus.isOpen(tip) && pressed.isEmpty, "first Escape closes topmost hint")
        pressEscape(in: w, via: p)
        XCTAssertTrue(!p.menus.isOpen(menuPop) && pressed.isEmpty, "second Escape closes menu")
        pressEscape(in: w, via: p)
        XCTAssertEqual(pressed, [14], "third Escape reaches page shortcut")
        p.onClipboard = nil
        p.menus.reset()

        // A native NSMenu opened from inside a hint closes with that hint when an unrelated hint opens.
        p.menus.action("showPopover", ["tip", "save"])
        p.menus.action("showPopover", ["menu", "in-tip-btn"])
        let hintChildMenu = try XCTUnwrap(p.menus.entries.first { $0.popover === menuPop }?.menu)
        var tracked2 = false, ended2 = false, timedOut2 = false
        let began2 = center.addObserver(forName: NSMenu.didBeginTrackingNotification, object: hintChildMenu, queue: nil) { _ in
            RunLoop.current.perform(inModes: [.eventTracking, .default]) {
                p.menus.action("showPopover", ["tip2", "save"])
                tracked2 = true
                RunLoop.main.add(Timer(timeInterval: 0.5, repeats: false) { _ in
                    guard !ended2 else { return }
                    timedOut2 = true
                    hintChildMenu.cancelTrackingWithoutAnimation()
                }, forMode: .common)
            }
        }
        let finished2 = center.addObserver(forName: NSMenu.didEndTrackingNotification, object: hintChildMenu, queue: nil) { _ in ended2 = true }
        defer { center.removeObserver(began2); center.removeObserver(finished2) }
        waitFor("the hint-child menu to close when replaced by an unrelated hint", facts: { "tracked2=\(tracked2) ended2=\(ended2)" }) { tracked2 && ended2 }
        XCTAssertFalse(timedOut2, "replacing the hint must cancel its nested tracking menu")
        XCTAssertTrue(!p.menus.isOpen(tip) && !p.menus.isOpen(menuPop) && p.menus.isOpen(tip2),
                      "replacing the hint closes its nested tracking menu: \(p.menus.entries.map { $0.popover.props["id"] ?? "?" })")
        pressEscape(in: w, via: p)
        XCTAssertFalse(p.menus.isOpen(tip2))
    }

    /// A tracking chooser opened from inside a hint closes when an unrelated hint replaces that hint.
    func testATrackingChooserInsideAHintClosesWhenReplacedByAnUnrelatedHint() throws {
        try XCTSkipIf(ExactEnv.agentMode, "the agent paints every menu (LLP 1021 D4)")
        let (p, w) = fixture(painted: false)
        defer { p.menus.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 60, "kind": "view", "props": ["id": "chooser", "popover": "auto", "accessibilityRole": "alertdialog"]],
            ["op": "create", "id": 61, "kind": "button", "props": ["popovertarget": "chooser", "popovertargetaction": "hide"], "handlers": ["press"]],
            ["op": "create", "id": 62, "kind": "text", "props": ["text": "Keep"]],
            ["op": "create", "id": 63, "kind": "button", "props": ["popovertarget": "chooser", "popovertargetaction": "hide"], "handlers": ["press"]],
            ["op": "create", "id": 64, "kind": "text", "props": ["text": "Discard"]],
            ["op": "frame", "id": 60, "x": 0, "y": 0, "w": 120, "h": 64],
            ["op": "frame", "id": 61, "x": 0, "y": 0, "w": 120, "h": 30],
            ["op": "frame", "id": 62, "x": 8, "y": 4, "w": 80, "h": 20],
            ["op": "frame", "id": 63, "x": 0, "y": 32, "w": 120, "h": 30],
            ["op": "frame", "id": 64, "x": 8, "y": 4, "w": 80, "h": 20],
            ["op": "children", "id": 61, "ids": [62]],
            ["op": "children", "id": 63, "ids": [64]],
            ["op": "children", "id": 60, "ids": [61, 63]],
            ["op": "children", "id": 1, "ids": [2, 5, 14, 23, 27, 37, 3, 6, 8, 10, 12, 16, 19, 24, 29, 34, 43, 47, 60]],
        ]))
        let tip = try XCTUnwrap(p.views[6])
        let tip2 = try XCTUnwrap(p.views[8])
        let chooser = try XCTUnwrap(p.views[60])
        p.menus.action("showPopover", ["tip", "save"])
        p.menus.action("showPopover", ["chooser", "in-tip-btn"])
        let entry = try XCTUnwrap(p.menus.entries.first { $0.popover === chooser })
        let menu = try XCTUnwrap(entry.menu)
        XCTAssertNotNil(entry.confirmation)
        var tracked = false, ended = false, timedOut = false
        let center = NotificationCenter.default
        let began = center.addObserver(forName: NSMenu.didBeginTrackingNotification, object: menu, queue: nil) { _ in
            RunLoop.current.perform(inModes: [.eventTracking, .default]) {
                p.menus.action("showPopover", ["tip2", "save"])
                tracked = true
                RunLoop.main.add(Timer(timeInterval: 0.5, repeats: false) { _ in
                    guard !ended else { return }
                    timedOut = true
                    menu.cancelTrackingWithoutAnimation()
                }, forMode: .common)
            }
        }
        let finished = center.addObserver(forName: NSMenu.didEndTrackingNotification, object: menu, queue: nil) { _ in ended = true }
        defer { center.removeObserver(began); center.removeObserver(finished) }
        waitFor("the chooser's tracking to end when replaced", facts: { "tracked=\(tracked) ended=\(ended)" }) { tracked && ended }
        XCTAssertFalse(timedOut, "replacing the hint must cancel its nested tracking chooser")
        XCTAssertTrue(!p.menus.isOpen(tip) && !p.menus.isOpen(chooser) && p.menus.isOpen(tip2))
        pressEscape(in: w, via: p)
        XCTAssertFalse(p.menus.isOpen(tip2))
    }

    /// A context popover beneath a modal dialog it holds stays, with its dialog, when a node in that
    /// dialog asks for it.
    func testAContextPopoverBeneathTheModalItHoldsKeepsItsDialog() throws {
        let (p, _) = fixture(painted: true)
        defer { p.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 60, "kind": "view", "props": ["semanticTag": "dialog", "id": "panel-dialog"]],
            ["op": "create", "id": 61, "kind": "button", "props": ["id": "in-dialog", "contextPopover": "panel"]],
            ["op": "frame", "id": 60, "x": 0, "y": 0, "w": 160, "h": 60],
            ["op": "frame", "id": 61, "x": 8, "y": 8, "w": 100, "h": 24],
            ["op": "children", "id": 60, "ids": [61]],
            ["op": "children", "id": 3, "ids": [28, 4, 38, 39, 46, 60]],
        ]))
        let panel = try XCTUnwrap(p.views[3])
        let dialog = try XCTUnwrap(p.views[60])
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.dialogCommand("showModal", "panel-dialog")
        XCTAssertTrue(p.dialogs.active === dialog && p.menus.isOpen(panel))
        p.menus.context(try XCTUnwrap(p.views[61]), at: .zero)
        flushCommonRunLoop()
        XCTAssertTrue(p.dialogs.active === dialog && p.menus.isOpen(panel), "the modal and the popover holding it stay")
    }

    /// An alert-shaped `auto` popover presented as NSAlert keeps its place in its stack: what the stack's
    /// rules close withdraws it, as Chromium 159 hides the popover, and a press on the window under its
    /// sheet dismisses nothing.
    func testAnAlertKeepsItsPlaceInItsStack() throws {
        let (p, w) = fixture(painted: true)
        defer { p.alerts.reset(); p.menus.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 60, "kind": "view", "props": ["id": "tip-alert", "popover": "auto", "accessibilityRole": "alertdialog", "accessibilityLabel": "Discard?"]],
            ["op": "create", "id": 61, "kind": "text", "props": ["text": "Cannot undo."]],
            ["op": "create", "id": 62, "kind": "button", "props": ["popovertarget": "tip-alert", "popovertargetaction": "hide"], "handlers": ["press"]],
            ["op": "create", "id": 63, "kind": "text", "props": ["text": "Discard"]],
            ["op": "create", "id": 64, "kind": "button", "props": ["popovertarget": "tip-alert", "popovertargetaction": "hide"]],
            ["op": "create", "id": 65, "kind": "text", "props": ["text": "Cancel"]],
            ["op": "frame", "id": 60, "x": 0, "y": 0, "w": 200, "h": 100],
            ["op": "frame", "id": 61, "x": 8, "y": 8, "w": 160, "h": 20],
            ["op": "frame", "id": 62, "x": 8, "y": 40, "w": 80, "h": 28],
            ["op": "frame", "id": 63, "x": 0, "y": 0, "w": 60, "h": 18],
            ["op": "frame", "id": 64, "x": 96, "y": 40, "w": 80, "h": 28],
            ["op": "frame", "id": 65, "x": 0, "y": 0, "w": 60, "h": 18],
            ["op": "children", "id": 62, "ids": [63]],
            ["op": "children", "id": 64, "ids": [65]],
            ["op": "children", "id": 60, "ids": [61, 62, 64]],
            ["op": "children", "id": 1, "ids": [2, 5, 14, 23, 27, 37, 3, 6, 8, 10, 12, 16, 19, 24, 29, 34, 43, 47, 60]],
        ]))
        let tip = try XCTUnwrap(p.views[6])
        let tipChild = try XCTUnwrap(p.views[49])
        let panel2 = try XCTUnwrap(p.views[10])
        let alert = try XCTUnwrap(p.views[60])
        // Shown from a button in the hint, it is in the hint stack above the hint.
        p.menus.action("showPopover", ["tip", "save"])
        p.menus.action("showPopover", ["tip-alert", "in-tip-btn"])
        XCTAssertTrue(p.alerts.presented?.node === alert && p.alerts.shows(alert))
        click(try XCTUnwrap(p.views[27]), in: w, via: p)
        XCTAssertTrue(p.menus.isOpen(tip) && p.alerts.shows(alert), "a press under the sheet dismisses nothing")
        p.menus.action("showPopover", ["tip-child", "in-tip-btn"])
        XCTAssertTrue(p.menus.isOpen(tip) && p.menus.isOpen(tipChild) && !p.alerts.shows(alert), "a hint above the hint replaces the alert")
        p.menus.action("hidePopover", ["tip-child"])
        p.menus.action("showPopover", ["tip-alert", "in-tip-btn"])
        XCTAssertTrue(p.alerts.shows(alert))
        p.menus.action("hidePopover", ["tip"])
        XCTAssertTrue(!p.menus.isOpen(tip) && !p.alerts.shows(alert), "hiding the hint withdraws the alert above it")
        // Shown from the page, it is in the auto stack, and the next auto popover shown replaces it.
        p.menus.action("showPopover", ["tip-alert", "save"])
        XCTAssertTrue(p.alerts.shows(alert))
        p.menus.action("showPopover", ["panel2", "save"])
        XCTAssertTrue(p.menus.isOpen(panel2) && !p.alerts.shows(alert), "an auto popover replaces the alert")
    }

    /// A blur handler that shows a hint while another hint's show closes the hint it was in: the show
    /// plans again, so one hint is open, not two.
    func testABlurHandlerShowingAHintDuringAnotherHintsShowLeavesOneHint() throws {
        let (p, w) = fixture(painted: true)
        defer { p.menus.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 60, "kind": "button", "props": ["id": "tip-blur-btn", "tabindex": "0"], "handlers": ["blur"]],
            ["op": "create", "id": 61, "kind": "view", "props": ["id": "tip3", "popover": "hint"]],
            ["op": "create", "id": 62, "kind": "text", "props": ["text": "Third tip"]],
            ["op": "frame", "id": 60, "x": 96, "y": 24, "w": 40, "h": 20],
            ["op": "frame", "id": 61, "x": 0, "y": 0, "w": 120, "h": 30],
            ["op": "frame", "id": 62, "x": 8, "y": 4, "w": 100, "h": 18],
            ["op": "children", "id": 61, "ids": [62]],
            ["op": "children", "id": 6, "ids": [7, 15, 41, 49, 60]],
            ["op": "children", "id": 1, "ids": [2, 5, 14, 23, 27, 37, 3, 6, 8, 10, 12, 16, 19, 24, 29, 34, 43, 47, 61]],
        ]))
        var blurred = false
        p.onBlur = { [weak p] id in
            guard id == 60 else { return }
            blurred = true
            p?.menus.action("showPopover", ["tip3", "save"])
        }
        p.menus.action("showPopover", ["tip", "save"])
        XCTAssertTrue(w.makeFirstResponder(try XCTUnwrap(p.views[60])))
        p.menus.action("showPopover", ["tip2", "save"])
        p.apply(wireBatch([]))
        XCTAssertTrue(blurred, "closing the hint blurred its button")
        XCTAssertEqual(p.menus.entries.compactMap { $0.popover.props["id"] }, ["tip2"])
    }

    /// A button in a hint authored in a painted `role="menu"` popover (its field keeps it from being an
    /// NSMenu) is no row of that menu: what it opens opens from it and joins the hint's stack, and the
    /// menu and the hint stay.
    func testAButtonInAHintInsideAMenuStaysTheSource() throws {
        let (p, _) = fixture(painted: true)
        defer { p.menus.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 60, "kind": "view", "props": ["id": "menu-hint", "popover": "hint"]],
            ["op": "create", "id": 61, "kind": "button", "props": ["id": "menu-hint-btn"]],
            ["op": "create", "id": 62, "kind": "input", "props": ["value": "filter"]],
            ["op": "frame", "id": 60, "x": 0, "y": 0, "w": 120, "h": 30],
            ["op": "frame", "id": 61, "x": 8, "y": 4, "w": 100, "h": 22],
            ["op": "frame", "id": 62, "x": 0, "y": 60, "w": 120, "h": 24],
            ["op": "children", "id": 60, "ids": [61]],
            ["op": "children", "id": 24, "ids": [25, 31, 60, 62]],
        ]))
        let menuPop = try XCTUnwrap(p.views[24])
        let hint = try XCTUnwrap(p.views[60])
        let panel2 = try XCTUnwrap(p.views[10])
        XCTAssertFalse(p.menus.isMenuShaped(menuPop))
        p.menus.action("showPopover", ["menu", "menu-btn"])
        p.menus.action("showPopover", ["menu-hint"])
        p.menus.action("showPopover", ["panel2", "menu-hint-btn"])
        XCTAssertTrue(p.menus.isOpen(menuPop) && p.menus.isOpen(hint) && p.menus.isOpen(panel2),
                      "open: \(p.menus.entries.map { $0.popover.props["id"] ?? "?" })")
        XCTAssertTrue(p.menus.entries.first { $0.popover === panel2 }?.source === p.views[61])
    }

    /// A pressed row of a `role="menu"` hint follows the menu rule, as on the web host: what it opens
    /// opens from the menu's invoker, and the menu closes. A `source=` there stays the source.
    func testAPressedRowOfAHintMenuOpensFromTheMenusInvoker() throws {
        let (p, _) = fixture(painted: true)
        defer { p.menus.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 60, "kind": "button", "props": ["id": "hint-menu-panel", "popovertarget": "panel"]],
            ["op": "create", "id": 61, "kind": "text", "props": ["text": "Open panel"]],
            ["op": "frame", "id": 60, "x": 0, "y": 30, "w": 120, "h": 30],
            ["op": "frame", "id": 61, "x": 8, "y": 4, "w": 100, "h": 20],
            ["op": "children", "id": 60, "ids": [61]],
            ["op": "children", "id": 16, "ids": [17, 60]],
        ]))
        let panel = try XCTUnwrap(p.views[3])
        let hintMenu = try XCTUnwrap(p.views[16])
        let row = try XCTUnwrap(p.views[60])
        let open = { "open: \(p.menus.entries.map { $0.popover.props["id"] ?? "?" })" }
        p.menus.action("showPopover", ["hint-menu", "save"])
        try XCTUnwrap(p.menus.command(row), "the row opens the panel")()
        XCTAssertTrue(p.menus.isOpen(panel) && !p.menus.isOpen(hintMenu), open())
        XCTAssertTrue(p.menus.entries.first { $0.popover === panel }?.source === p.views[5], "the panel anchors to the menu's invoker")
        p.menus.reset()

        p.menus.action("showPopover", ["hint-menu", "save"])
        p.menus.action("showPopover", ["panel", "hint-menu-panel"])
        XCTAssertTrue(p.menus.isOpen(panel) && p.menus.isOpen(hintMenu), open())
        XCTAssertTrue(p.menus.entries.first { $0.popover === panel }?.source === row)
    }

    /// A source its popover's own show hid stays that popover's invoker in HTML's ancestry, and a
    /// popover drawn nowhere is neither hit nor seen (Chromium 159).
    func testAHiddenSourceStaysItsPopoversInvoker() throws {
        let (p, _) = fixture(painted: true)
        defer { p.menus.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 60, "kind": "button", "props": ["id": "in-tip2"]],
            ["op": "create", "id": 61, "kind": "view", "props": ["id": "tip3", "popover": "hint"]],
            ["op": "create", "id": 62, "kind": "text", "props": ["text": "Third tip"]],
            ["op": "frame", "id": 60, "x": 8, "y": 24, "w": 80, "h": 14],
            ["op": "frame", "id": 61, "x": 0, "y": 0, "w": 120, "h": 30],
            ["op": "frame", "id": 62, "x": 8, "y": 4, "w": 100, "h": 18],
            ["op": "children", "id": 8, "ids": [9, 60]],
            ["op": "children", "id": 61, "ids": [62]],
            ["op": "children", "id": 1, "ids": [2, 5, 14, 23, 27, 37, 3, 6, 8, 10, 12, 16, 19, 24, 29, 34, 43, 47, 61]],
        ]))
        let tip = try XCTUnwrap(p.views[6])
        let tip2 = try XCTUnwrap(p.views[8])
        let tipAuto = try XCTUnwrap(p.views[41])
        let tip3 = try XCTUnwrap(p.views[61])
        let open = { "open: \(p.menus.entries.map { $0.popover.props["id"] ?? "?" })" }
        p.menus.action("showPopover", ["tip-auto"])
        p.menus.action("showPopover", ["tip", "save"])
        p.menus.action("showPopover", ["tip2", "in-tip-auto"])
        XCTAssertTrue(p.menus.isOpen(tipAuto) && !p.menus.isOpen(tip) && p.menus.isOpen(tip2), open())
        let frames = p.openTopLayer.frames
        let drawnNowhere = try XCTUnwrap(frames.first { $0.0 == tipAuto.id })
        XCTAssertTrue(drawnNowhere.1 == .zero && drawnNowhere.2 == .zero, "tip-auto: \(drawnNowhere)")
        let shown = try XCTUnwrap(frames.first { $0.0 == tip2.id })
        XCTAssertTrue(shown.1.width > 0 && shown.2 == nil, "tip2: \(shown)")
        p.menus.action("showPopover", ["tip3", "in-tip2"])
        XCTAssertTrue(p.menus.isOpen(tipAuto) && p.menus.isOpen(tip2) && p.menus.isOpen(tip3), open())
        p.apply(wireBatch([]))
        XCTAssertTrue(p.menus.isOpen(tipAuto) && p.menus.isOpen(tip2) && p.menus.isOpen(tip3), "after a batch: \(open())")
    }

    /// A context menu whose parent its own show closed renders nothing: it is painted, hidden, and never
    /// tracks as an NSMenu.
    func testAContextMenuItsShowHidRendersNothing() throws {
        try XCTSkipIf(ExactEnv.agentMode, "the agent paints every menu (LLP 1021 D4)")
        let (p, _) = fixture(painted: true)
        defer { p.menus.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 60, "kind": "view", "props": ["id": "panel-menu", "popover": "auto", "accessibilityRole": "menu"]],
            ["op": "create", "id": 61, "kind": "button", "props": ["popovertarget": "panel-menu", "popovertargetaction": "hide"], "handlers": ["press"]],
            ["op": "create", "id": 62, "kind": "text", "props": ["text": "Copy"]],
            ["op": "frame", "id": 60, "x": 0, "y": 0, "w": 120, "h": 30],
            ["op": "frame", "id": 61, "x": 0, "y": 0, "w": 120, "h": 30],
            ["op": "frame", "id": 62, "x": 8, "y": 4, "w": 80, "h": 20],
            ["op": "children", "id": 61, "ids": [62]],
            ["op": "children", "id": 60, "ids": [61]],
            ["op": "children", "id": 3, "ids": [28, 4, 38, 39, 46, 60]],
            ["op": "props", "id": 15, "set": ["contextPopover": "panel-menu"]],
        ]))
        let panel = try XCTUnwrap(p.views[3])
        let tip = try XCTUnwrap(p.views[6])
        let menuPop = try XCTUnwrap(p.views[60])
        var tracked = false
        let center = NotificationCenter.default
        let observer = center.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil) { note in
            guard let menu = note.object as? NSMenu else { return }
            tracked = true
            RunLoop.current.perform(inModes: [.eventTracking, .default]) { menu.cancelTrackingWithoutAnimation() }
        }
        defer { center.removeObserver(observer) }
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.menus.action("showPopover", ["tip", "save"])
        p.menus.context(try XCTUnwrap(p.views[15]), at: .zero)
        flushCommonRunLoop()
        XCTAssertFalse(tracked, "no NSMenu tracks for a popover drawn nowhere")
        XCTAssertTrue(!p.menus.isOpen(panel) && p.menus.isOpen(tip) && p.menus.isOpen(menuPop),
                      "open: \(p.menus.entries.map { $0.popover.props["id"] ?? "?" })")
        let entry = try XCTUnwrap(p.menus.entries.first { $0.popover === menuPop })
        XCTAssertTrue(entry.menu == nil && entry.native == nil && entry.layer.isHidden)
    }

    /// Pressing a status button targeting an open `NSAlert` popover with `show` leaves the alert in place,
    /// `toggle` closes it, `showModal` preserves a manual/bogus alert while closing an auto one, and
    /// an alert's stack/invoker is set before sheet arrival without falling through on early dismissal.
    func testAlertShowToggleShowModalAndSheetArrivalLifecycle() throws {
        let (p, w) = fixture(painted: true)
        defer { p.alerts.reset(); p.dialogs.reset(); p.menus.reset(); p.statusItems.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 60, "kind": "button", "props": ["id": "st-alert-btn", "menuPlacement": "status", "popovertarget": "st-alert", "popovertargetaction": "show"]],
            ["op": "create", "id": 61, "kind": "text", "props": ["text": "Status"]],
            ["op": "create", "id": 62, "kind": "view", "props": ["id": "st-alert", "popover": "auto", "accessibilityRole": "alertdialog", "accessibilityLabel": "Discard?"]],
            ["op": "create", "id": 63, "kind": "text", "props": ["text": "Cannot undo."]],
            ["op": "create", "id": 64, "kind": "button", "props": ["popovertarget": "st-alert", "popovertargetaction": "hide"], "handlers": ["press"]],
            ["op": "create", "id": 65, "kind": "text", "props": ["text": "Discard"]],
            ["op": "create", "id": 66, "kind": "button", "props": ["popovertarget": "st-alert", "popovertargetaction": "hide"]],
            ["op": "create", "id": 67, "kind": "text", "props": ["text": "Cancel"]],
            ["op": "create", "id": 68, "kind": "view", "props": ["id": "unrelated-dlg", "semanticTag": "dialog"]],
            ["op": "create", "id": 69, "kind": "text", "props": ["text": "Modal"]],
            ["op": "frame", "id": 60, "x": 10, "y": 10, "w": 60, "h": 24], ["op": "frame", "id": 61, "x": 0, "y": 0, "w": 50, "h": 18],
            ["op": "frame", "id": 62, "x": 0, "y": 0, "w": 200, "h": 100], ["op": "frame", "id": 63, "x": 8, "y": 8, "w": 160, "h": 20],
            ["op": "frame", "id": 64, "x": 8, "y": 40, "w": 80, "h": 28], ["op": "frame", "id": 65, "x": 0, "y": 0, "w": 60, "h": 18],
            ["op": "frame", "id": 66, "x": 96, "y": 40, "w": 80, "h": 28], ["op": "frame", "id": 67, "x": 0, "y": 0, "w": 60, "h": 18],
            ["op": "frame", "id": 68, "x": 0, "y": 0, "w": 200, "h": 100], ["op": "frame", "id": 69, "x": 8, "y": 8, "w": 100, "h": 20],
            ["op": "children", "id": 60, "ids": [61]], ["op": "children", "id": 64, "ids": [65]], ["op": "children", "id": 66, "ids": [67]],
            ["op": "children", "id": 62, "ids": [63, 64, 66]], ["op": "children", "id": 68, "ids": [69]],
            ["op": "children", "id": 1, "ids": [2, 5, 14, 23, 27, 37, 3, 6, 8, 10, 12, 16, 19, 24, 29, 34, 43, 47, 60, 62, 68]],
        ]))
        let statusBtn = try XCTUnwrap(p.views[60])
        let alert = try XCTUnwrap(p.views[62])
        let dlg = try XCTUnwrap(p.views[68])
        let tip = try XCTUnwrap(p.views[6])
        let inTip = try XCTUnwrap(p.views[15])

        // 1. Pressing a status button with `show` twice keeps the same NSAlert; `toggle` closes it.
        _ = p.statusItems.agentClick(statusBtn)
        let first = try XCTUnwrap(p.alerts.presented)
        XCTAssertTrue(first.node === alert && p.alerts.shows(alert))
        _ = p.statusItems.agentClick(statusBtn)
        XCTAssertTrue(p.alerts.presented === first && p.alerts.shows(alert), "second show leaves open alert in place")
        statusBtn.props["popovertargetaction"] = "toggle"
        _ = p.statusItems.agentClick(statusBtn)
        XCTAssertTrue(p.alerts.presented == nil && !p.alerts.shows(alert), "toggle closes open alert")

        // 2. showModal keeps a bogus/manual alert popover open, painted beneath it (and across a batch), but closes an auto alert.
        alert.props["popover"] = "bogus"
        p.menus.action("showPopover", ["st-alert", "save"])
        XCTAssertNotNil(p.alerts.presented)
        p.dialogCommand("showModal", "unrelated-dlg")
        XCTAssertTrue(p.dialogs.active === dlg && p.alerts.presented == nil && p.menus.owns(alert), "showModal keeps bogus alert")
        p.apply(wireBatch([]))
        XCTAssertTrue(p.dialogs.active === dlg && p.menus.owns(alert), "bogus alert survives batch under modal")
        p.dialogCommand("close", "unrelated-dlg")
        XCTAssertTrue(p.menus.owns(alert))
        p.menus.action("hidePopover", ["st-alert"])
        XCTAssertFalse(p.menus.isOpen(alert))
        alert.props["popover"] = "auto"
        p.menus.action("showPopover", ["st-alert", "save"])
        XCTAssertTrue(p.alerts.shows(alert))
        p.dialogCommand("showModal", "unrelated-dlg")
        XCTAssertTrue(p.dialogs.active === dlg && !p.alerts.shows(alert), "showModal closes auto alert")
        p.dialogCommand("close", "unrelated-dlg")

        // 3. Closing parent hint during sheet arrival finds `owner.stack`, and early dismissal never falls through.
        let center = NotificationCenter.default
        var arrivalStack: PopoverStack?, arrivalInvoker: NodeView?
        let duringArrival = center.addObserver(forName: NSWindow.willBeginSheetNotification, object: w, queue: nil) { _ in
            arrivalStack = p.alerts.presented?.stack
            arrivalInvoker = p.alerts.presented?.invoker
            p.menus.close(tip)
        }
        p.menus.action("showPopover", ["tip", "save"])
        p.menus.action("showPopover", ["st-alert", "in-tip-btn"])
        center.removeObserver(duringArrival)
        XCTAssertEqual(arrivalStack, .hint)
        XCTAssertTrue(arrivalInvoker === inTip)
        XCTAssertTrue(!p.menus.isOpen(tip) && !p.alerts.shows(alert) && !p.menus.isOpen(alert), "closing hint during arrival withdraws alert")

        var cancelled = false
        let earlyCancel = center.addObserver(forName: NSWindow.willBeginSheetNotification, object: w, queue: nil) { _ in
            guard !cancelled, let owner = p.alerts.presented else { return }
            cancelled = true
            owner.alert.buttons[1].performClick(nil)
        }
        p.menus.action("showPopover", ["st-alert", "save"])
        center.removeObserver(earlyCancel)
        XCTAssertTrue(cancelled)
        XCTAssertTrue(p.alerts.presented == nil && !p.menus.isOpen(alert) && p.menus.entries.isEmpty, "alert dismissed during arrival never reopens")
    }

    /// A retry in `prepareShow` revalidates `pop`'s kind and open state before closing anything,
    /// and a cancelled native button-row menu without `role="menu"` never redirects a later `showPopover`.
    func testShowRetryRevalidationAndCancelledNativeMenuOpener() throws {
        let (p, w) = fixture(painted: true)
        defer { p.menus.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 60, "kind": "button", "props": ["id": "tip-blur-btn", "tabindex": "0"], "handlers": ["blur"]],
            ["op": "create", "id": 61, "kind": "view", "props": ["id": "tip3", "popover": "hint"]],
            ["op": "create", "id": 62, "kind": "text", "props": ["text": "Third tip"]],
            ["op": "frame", "id": 60, "x": 96, "y": 24, "w": 40, "h": 20],
            ["op": "frame", "id": 61, "x": 0, "y": 0, "w": 120, "h": 30], ["op": "frame", "id": 62, "x": 8, "y": 4, "w": 100, "h": 18],
            ["op": "children", "id": 61, "ids": [62]],
            ["op": "children", "id": 6, "ids": [7, 15, 41, 49, 60]],
            ["op": "children", "id": 1, "ids": [2, 5, 14, 23, 27, 37, 3, 6, 8, 10, 12, 16, 19, 24, 29, 34, 43, 47, 61]],
        ]))
        p.onBlur = { [weak p] id in
            guard id == 60, let p else { return }
            p.views[8]?.props["popover"] = "manual"
            p.menus.action("showPopover", ["tip3", "save"])
        }
        p.menus.action("showPopover", ["tip", "save"])
        XCTAssertTrue(w.makeFirstResponder(try XCTUnwrap(p.views[60])))
        p.menus.action("showPopover", ["tip2", "save"])
        XCTAssertEqual(p.menus.entries.compactMap { $0.popover.props["id"] }, ["tip3"], "mutated tip2 retry must not close tip3")
        p.menus.reset()

        // If the blur handler opens tip2 itself and nests tip3 inside tip2, retry sees tip2 is open and closes neither.
        p.views[8]?.props["popover"] = "hint"
        p.apply(wireBatch([
            ["op": "create", "id": 63, "kind": "button", "props": ["id": "in-tip2-btn"]],
            ["op": "frame", "id": 63, "x": 8, "y": 24, "w": 80, "h": 14],
            ["op": "children", "id": 8, "ids": [9, 63]],
        ]))
        p.onBlur = { [weak p] id in
            guard id == 60, let p else { return }
            p.menus.action("showPopover", ["tip2", "save"])
            p.menus.action("showPopover", ["tip3", "in-tip2-btn"])
        }
        p.menus.action("showPopover", ["tip", "save"])
        XCTAssertTrue(w.makeFirstResponder(try XCTUnwrap(p.views[60])))
        p.menus.action("showPopover", ["tip2", "save"])
        XCTAssertEqual(p.menus.entries.compactMap { $0.popover.props["id"] }, ["tip2", "tip3"], "already-open tip2 retry must not close tip3")
        p.onBlur = nil
        p.menus.reset()

        guard !ExactEnv.agentMode else { return }
        let (p2, _) = fixture(painted: false)
        defer { p2.menus.reset() }
        let menuPop = try XCTUnwrap(p2.views[24])
        let menuRow = try XCTUnwrap(p2.views[31])
        let tip = try XCTUnwrap(p2.views[6])
        menuPop.props.removeValue(forKey: "accessibilityRole")
        menuRow.props["id"] = "menu-row"
        var tracked = false, ended = false
        let center = NotificationCenter.default
        let began = center.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil) { note in
            guard let menu = note.object as? NSMenu else { return }
            tracked = true
            RunLoop.current.perform(inModes: [.eventTracking, .default]) { menu.cancelTrackingWithoutAnimation() }
        }
        let finished = center.addObserver(forName: NSMenu.didEndTrackingNotification, object: nil, queue: nil) { _ in ended = true }
        defer { center.removeObserver(began); center.removeObserver(finished) }
        p2.menus.action("showPopover", ["menu", "menu-btn"])
        waitFor("the cancelled native menu to end tracking", facts: { "tracked=\(tracked) ended=\(ended)" }) { tracked && ended }
        p2.menus.action("showPopover", ["tip", "menu-row"])
        XCTAssertFalse(p2.menus.isOpen(tip), "cancelled button-row menu must not redirect a later showPopover")
    }

    /// Context menu whose `prepareShow` hides `source` (and optionally also hides its authored parent)
    /// opens painted in its settled stack with `invoker = source` and `source = nil`, never tracking an `NSMenu`.
    func testContextMenuWhoseShowHidesItsSourceOpensPainted() throws {
        try XCTSkipIf(ExactEnv.agentMode, "the agent paints every menu (LLP 1021 D4)")
        let (p, _) = fixture(painted: false)
        defer {
            for native in p.menus.windowed { native.popover.animates = false }
            p.menus.reset()
        }
        p.apply(wireBatch([
            ["op": "create", "id": 60, "kind": "view", "props": ["id": "tip-menu", "popover": "auto", "accessibilityRole": "menu"]],
            ["op": "create", "id": 61, "kind": "button", "props": ["popovertarget": "tip-menu", "popovertargetaction": "hide"], "handlers": ["press"]],
            ["op": "create", "id": 62, "kind": "text", "props": ["text": "Run"]],
            ["op": "create", "id": 63, "kind": "view", "props": ["id": "hidden-wrap"], "style": ["display": "none"]],
            ["op": "create", "id": 64, "kind": "view", "props": ["id": "tip-hidden-menu", "popover": "auto", "accessibilityRole": "menu"]],
            ["op": "create", "id": 65, "kind": "button", "props": ["popovertarget": "tip-hidden-menu", "popovertargetaction": "hide"], "handlers": ["press"]],
            ["op": "create", "id": 66, "kind": "text", "props": ["text": "Hidden"]],
            ["op": "frame", "id": 60, "x": 0, "y": 0, "w": 120, "h": 30], ["op": "frame", "id": 61, "x": 0, "y": 0, "w": 120, "h": 30],
            ["op": "frame", "id": 62, "x": 8, "y": 4, "w": 80, "h": 20], ["op": "frame", "id": 63, "x": 0, "y": 0, "w": 120, "h": 30],
            ["op": "frame", "id": 64, "x": 0, "y": 0, "w": 120, "h": 30], ["op": "frame", "id": 65, "x": 0, "y": 0, "w": 120, "h": 30],
            ["op": "frame", "id": 66, "x": 8, "y": 4, "w": 80, "h": 20],
            ["op": "children", "id": 61, "ids": [62]], ["op": "children", "id": 60, "ids": [61]],
            ["op": "children", "id": 65, "ids": [66]], ["op": "children", "id": 64, "ids": [65]], ["op": "children", "id": 63, "ids": [64]],
            ["op": "children", "id": 6, "ids": [7, 15, 41, 49, 60, 63]],
        ]))
        let panel = try XCTUnwrap(p.views[3]), inside = try XCTUnwrap(p.views[4]), tip = try XCTUnwrap(p.views[6])
        let tipMenu = try XCTUnwrap(p.views[60]), tipHiddenMenu = try XCTUnwrap(p.views[64])
        var tracked = false
        let center = NotificationCenter.default
        let obs = center.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil) { note in
            tracked = true
            if let menu = note.object as? NSMenu { RunLoop.current.perform(inModes: [.eventTracking, .default]) { menu.cancelTrackingWithoutAnimation() } }
        }
        defer { center.removeObserver(obs) }
        for (target, id, expectHidden) in [(tipMenu, "tip-menu", false), (tipHiddenMenu, "tip-hidden-menu", true)] {
            inside.props["contextPopover"] = id
            p.menus.action("showPopover", ["panel", "panel-btn"])
            p.menus.windowed.first { $0.node === panel }?.popover.animates = false
            p.menus.action("showPopover", ["tip", "save"])
            p.menus.context(inside, at: .zero)
            flushCommonRunLoop()
            XCTAssertFalse(tracked, id)
            XCTAssertTrue(!p.menus.isOpen(panel) && p.menus.isOpen(tip) && p.menus.isOpen(target), id)
            let entry = try XCTUnwrap(p.menus.entries.first { $0.popover === target }, id)
            XCTAssertTrue(entry.menu == nil && entry.native == nil && entry.source == nil && entry.invoker === inside && entry.layer.isHidden == expectHidden, id)
            p.apply(wireBatch([]))
            XCTAssertTrue(p.menus.isOpen(tip) && p.menus.isOpen(target), "survives batch: \(id)")
            p.menus.action("hidePopover", ["tip"])
            XCTAssertFalse(p.menus.isOpen(target), "closes with tip: \(id)")
        }
    }

    /// Unrendered painted popovers are excluded from Cmd+A text selection and from modal/page Tab traversal.
    func testUnrenderedPopoversAreExcludedFromSelectAllAndTabOrder() throws {
        let (p, w) = fixture(painted: true)
        defer { p.dialogs.reset(); p.menus.reset() }
        p.apply(wireBatch([
            ["op": "style", "id": 7, "style": ["user_select": "text"]],
            ["op": "style", "id": 40, "style": ["user_select": "text"]],
        ]))
        let childAuto = try XCTUnwrap(p.views[39])
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.menus.action("showPopover", ["tip", "save"])
        p.menus.action("showPopover", ["child-auto", "in-tip-btn"])
        XCTAssertTrue(p.menus.isOpen(childAuto) && childAuto.isHiddenOrHasHiddenAncestor)
        p.selection.selectAll(in: w)
        let copied = p.selection.selectedText()
        XCTAssertTrue(copied.contains("Save the draft") && !copied.contains("Child auto"), "selectAll copied: \(copied)")
        XCTAssertFalse(p.selection.shownParagraphs.contains { $0.id == 40 })
        p.menus.reset()

        // Inside an open modal dialog, Tab from the hint's button skips an unrendered child popover's input.
        p.apply(wireBatch([
            ["op": "create", "id": 60, "kind": "view", "props": ["id": "tab-dlg", "semanticTag": "dialog"]],
            ["op": "create", "id": 61, "kind": "view", "props": ["id": "dlg-panel", "popover": "auto"]],
            ["op": "create", "id": 62, "kind": "view", "props": ["id": "dlg-child", "popover": "auto"]],
            ["op": "create", "id": 63, "kind": "input", "props": ["id": "dlg-hidden-input", "value": "secret"]],
            ["op": "create", "id": 64, "kind": "view", "props": ["id": "dlg-tip", "popover": "hint"]],
            ["op": "create", "id": 65, "kind": "button", "props": ["id": "dlg-tip-btn", "tabIndex": "0"]],
            ["op": "create", "id": 66, "kind": "button", "props": ["id": "dlg-after-btn", "tabIndex": "0"]],
            ["op": "create", "id": 67, "kind": "button", "props": ["id": "dlg-open-tip", "tabIndex": "0"]],
            ["op": "frame", "id": 60, "x": 0, "y": 0, "w": 300, "h": 200], ["op": "frame", "id": 61, "x": 0, "y": 0, "w": 120, "h": 80],
            ["op": "frame", "id": 62, "x": 0, "y": 0, "w": 120, "h": 40], ["op": "frame", "id": 63, "x": 8, "y": 8, "w": 100, "h": 24],
            ["op": "frame", "id": 64, "x": 0, "y": 0, "w": 120, "h": 40], ["op": "frame", "id": 65, "x": 8, "y": 8, "w": 80, "h": 24],
            ["op": "frame", "id": 66, "x": 10, "y": 140, "w": 80, "h": 24], ["op": "frame", "id": 67, "x": 10, "y": 10, "w": 80, "h": 24],
            ["op": "children", "id": 62, "ids": [63]], ["op": "children", "id": 61, "ids": [62]], ["op": "children", "id": 64, "ids": [65]],
            ["op": "children", "id": 60, "ids": [67, 61, 64, 66]],
            ["op": "children", "id": 1, "ids": [2, 5, 14, 23, 27, 37, 3, 6, 8, 10, 12, 16, 19, 24, 29, 34, 43, 47, 60]],
        ]))
        let dlgTipBtn = try XCTUnwrap(p.views[65]), dlgAfterBtn = try XCTUnwrap(p.views[66])
        p.dialogCommand("showModal", "tab-dlg")
        p.menus.action("showPopover", ["dlg-panel"])
        p.menus.action("showPopover", ["dlg-tip", "dlg-open-tip"])
        p.menus.action("showPopover", ["dlg-child", "dlg-tip-btn"])
        XCTAssertTrue(p.menus.following(dlgTipBtn).isEmpty, "unrendered popover must not follow its source")
        XCTAssertTrue(w.makeFirstResponder(dlgTipBtn))
        let tab = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
                                                 windowNumber: w.windowNumber, context: nil, characters: "\t",
                                                 charactersIgnoringModifiers: "\t", isARepeat: false, keyCode: 48))
        XCTAssertTrue(p.dialogs.key(tab))
        XCTAssertTrue(p.dialogs.focusOwner(w) === dlgAfterBtn, "Tab skips unrendered popover input and reaches next visible stop")
    }

    /// A status item's menu that AppKit tracks when a hint shows stays AppKit's, at the menu bar where nothing
    /// painted can show, the page's window shown or not; its tracking's end closes it.
    func testATrackingStatusItemMenuStaysNativeWhenAHintShows() throws {
        let (p, w) = fixture(painted: false)
        defer { p.onClipboard = nil; p.menus.reset(); p.statusItems.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 70, "kind": "button", "props": ["id": "status-btn", "menuPlacement": "status", "popovertarget": "status-menu"]],
            ["op": "create", "id": 71, "kind": "text", "props": ["text": "Status"]],
            ["op": "create", "id": 72, "kind": "view", "props": ["id": "status-menu", "popover": "auto", "accessibilityRole": "menu"]],
            ["op": "create", "id": 73, "kind": "button", "props": ["popovertarget": "status-menu", "popovertargetaction": "hide"], "handlers": ["press"]],
            ["op": "create", "id": 74, "kind": "text", "props": ["text": "Item"]],
            ["op": "frame", "id": 70, "x": 10, "y": 10, "w": 60, "h": 24], ["op": "frame", "id": 71, "x": 0, "y": 0, "w": 50, "h": 18],
            ["op": "frame", "id": 72, "x": 0, "y": 0, "w": 120, "h": 40], ["op": "frame", "id": 73, "x": 0, "y": 0, "w": 120, "h": 30],
            ["op": "frame", "id": 74, "x": 8, "y": 4, "w": 80, "h": 20],
            ["op": "children", "id": 70, "ids": [71]], ["op": "children", "id": 73, "ids": [74]], ["op": "children", "id": 72, "ids": [73]],
            ["op": "children", "id": 1, "ids": [2, 5, 14, 23, 27, 37, 3, 6, 8, 10, 12, 16, 19, 24, 29, 34, 43, 47, 70, 72]],
        ]))
        let statusMenu = try XCTUnwrap(p.views[72]), tip = try XCTUnwrap(p.views[6])
        let menu = try XCTUnwrap(p.statusItems.items[70]?.menu as? InvokerMenu)
        var toggles: [String] = []
        statusMenu.handlers.insert("toggle")
        p.onClipboard = { id, kind, payload in if id == statusMenu.id, kind == 50 { toggles.append(payload) } }
        // AppKit fills the menu as it opens and reports its tracking (`trackingBegan`).
        for hidden in [false, true] {
            if hidden { w.orderOut(nil) }
            p.menus.fill(menu)
            NotificationCenter.default.post(name: NSMenu.didBeginTrackingNotification, object: menu)
            XCTAssertTrue(p.menus.isOpen(statusMenu) && p.menus.entries.isEmpty)
            waitForMainQueue()
            p.menus.action("showPopover", ["tip", "save"])
            XCTAssertTrue(p.menus.isOpen(statusMenu) && p.menus.isOpen(tip) && !p.menus.entries.contains { $0.popover === statusMenu },
                          "hidden=\(hidden)")
            XCTAssertTrue(statusMenu.isHidden && menu.items.first?.title == "Item", "hidden=\(hidden)")
            NotificationCenter.default.post(name: NSMenu.didEndTrackingNotification, object: menu)
            XCTAssertTrue(!p.menus.isOpen(statusMenu) && p.menus.isOpen(tip), "hidden=\(hidden)")
            p.menus.action("hidePopover", ["tip"])
            waitForMainQueue()
        }
        XCTAssertEqual(toggles, ["closed,open", "open,closed", "closed,open", "open,closed"])
    }
}
#endif
