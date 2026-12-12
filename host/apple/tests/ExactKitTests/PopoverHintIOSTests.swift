#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit

/// HTML's two-stack `popover="hint"` semantics and invalid-value-default `"manual"`
/// on iOS (`PopoverKind`, `PopoverStacks`, `PopoverStacksIOS`, #3617).
final class PopoverHintIOSTests: XCTestCase {
    private var window: UIWindow?
    private var kept: Presenter?

    override func tearDown() {
        kept?.reset()
        kept = nil
        window?.isHidden = true
        window = nil
        super.tearDown()
    }

    private func makeHost() -> (Presenter, UIWindow) {
        let p = Presenter()
        kept = p
        let window: UIWindow
        if let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first {
            window = UIWindow(windowScene: scene)
            window.frame = CGRect(x: 0, y: 0, width: 400, height: 800)
        } else {
            window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
        }
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        self.window = window
        return (p, window)
    }

    private func buildTwoStackPage(_ p: Presenter) {
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["id": "root"]],
            ["op": "create", "id": 2, "kind": "button", "props": ["id": "esc-btn", "accessibilityKeyShortcuts": "Escape", "appearance": "none"], "handlers": ["press"]],
            ["op": "create", "id": 3, "kind": "button", "props": ["id": "auto1-btn", "popovertarget": "auto1", "appearance": "none"]],
            ["op": "create", "id": 4, "kind": "button", "props": ["id": "hint1-btn", "popovertarget": "hint1", "appearance": "none"]],
            ["op": "create", "id": 10, "kind": "view", "props": ["id": "auto1", "popover": "auto"]],
            ["op": "create", "id": 11, "kind": "text", "props": ["text": "Auto 1"]],
            ["op": "create", "id": 12, "kind": "button", "props": ["id": "in-auto1-hint-btn", "popovertarget": "hint-in-auto", "appearance": "none"]],
            ["op": "create", "id": 20, "kind": "view", "props": ["id": "auto2", "popover": "auto"]],
            ["op": "create", "id": 21, "kind": "text", "props": ["text": "Auto 2"]],
            ["op": "create", "id": 30, "kind": "view", "props": ["id": "hint1", "popover": "hint"]],
            ["op": "create", "id": 31, "kind": "text", "props": ["text": "Hint 1"]],
            ["op": "create", "id": 32, "kind": "button", "props": ["id": "in-hint1-auto-btn", "popovertarget": "auto-in-hint", "appearance": "none"]],
            ["op": "create", "id": 40, "kind": "view", "props": ["id": "hint2", "popover": "hint"]],
            ["op": "create", "id": 41, "kind": "text", "props": ["text": "Hint 2"]],
            ["op": "create", "id": 50, "kind": "view", "props": ["id": "auto-in-hint", "popover": "auto"]],
            ["op": "create", "id": 51, "kind": "text", "props": ["text": "Auto inside hint"]],
            ["op": "create", "id": 60, "kind": "view", "props": ["id": "hint-in-auto", "popover": "hint"]],
            ["op": "create", "id": 61, "kind": "text", "props": ["text": "Hint inside auto"]],
            ["op": "create", "id": 70, "kind": "view", "props": ["id": "manual1", "popover": "manual"]],
            ["op": "create", "id": 71, "kind": "text", "props": ["text": "Manual 1"]],
            ["op": "children", "id": 10, "ids": [11, 12]],
            ["op": "children", "id": 20, "ids": [21]],
            ["op": "children", "id": 30, "ids": [31, 32]],
            ["op": "children", "id": 40, "ids": [41]],
            ["op": "children", "id": 50, "ids": [51]],
            ["op": "children", "id": 60, "ids": [61]],
            ["op": "children", "id": 70, "ids": [71]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 10, 20, 30, 40, 50, 60, 70]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 800],
            ["op": "frame", "id": 2, "x": 10, "y": 20, "w": 80, "h": 40],
            ["op": "frame", "id": 3, "x": 100, "y": 20, "w": 80, "h": 40],
            ["op": "frame", "id": 4, "x": 200, "y": 20, "w": 80, "h": 40],
            ["op": "frame", "id": 10, "x": 20, "y": 100, "w": 200, "h": 120],
            ["op": "frame", "id": 11, "x": 10, "y": 10, "w": 180, "h": 30],
            ["op": "frame", "id": 12, "x": 10, "y": 50, "w": 120, "h": 40],
            ["op": "frame", "id": 20, "x": 20, "y": 240, "w": 200, "h": 80],
            ["op": "frame", "id": 21, "x": 10, "y": 10, "w": 180, "h": 30],
            ["op": "frame", "id": 30, "x": 100, "y": 120, "w": 200, "h": 100],
            ["op": "frame", "id": 31, "x": 10, "y": 10, "w": 180, "h": 30],
            ["op": "frame", "id": 32, "x": 10, "y": 50, "w": 120, "h": 40],
            ["op": "frame", "id": 40, "x": 100, "y": 260, "w": 200, "h": 80],
            ["op": "frame", "id": 41, "x": 10, "y": 10, "w": 180, "h": 30],
            ["op": "frame", "id": 50, "x": 120, "y": 360, "w": 200, "h": 80],
            ["op": "frame", "id": 51, "x": 10, "y": 10, "w": 180, "h": 30],
            ["op": "frame", "id": 60, "x": 120, "y": 460, "w": 200, "h": 80],
            ["op": "frame", "id": 61, "x": 10, "y": 10, "w": 180, "h": 30],
            ["op": "frame", "id": 70, "x": 20, "y": 560, "w": 200, "h": 80],
            ["op": "frame", "id": 71, "x": 10, "y": 10, "w": 180, "h": 30],
        ]))
    }

    func testHintOpensBesideIndependentAutoAndReplacesSiblingHint() throws {
        let (p, _) = makeHost()
        buildTwoStackPage(p)
        let auto1 = try XCTUnwrap(p.views[10]), auto2 = try XCTUnwrap(p.views[20])
        let hint1 = try XCTUnwrap(p.views[30]), hint2 = try XCTUnwrap(p.views[40])

        p.menus.action("showPopover", ["auto1"])
        XCTAssertTrue(p.menus.isOpen(auto1))
        XCTAssertEqual(p.menus.agentOpen[auto1.id]?.stack, .auto)

        // Showing a hint leaves an independent open `auto` popover open.
        p.menus.action("showPopover", ["hint1"])
        XCTAssertTrue(p.menus.isOpen(auto1), "hint must leave independent auto popover open")
        XCTAssertTrue(p.menus.isOpen(hint1))
        XCTAssertEqual(p.menus.agentOpen[hint1.id]?.stack, .hint)
        XCTAssertEqual(p.openTopLayer.frames.map(\.0), [auto1.id, hint1.id])

        // Showing a sibling hint closes `hint1` while leaving `auto1` open.
        p.menus.action("showPopover", ["hint2"])
        XCTAssertFalse(p.menus.isOpen(hint1), "sibling hint closes previous hint")
        XCTAssertTrue(p.menus.isOpen(auto1), "sibling hint leaves independent auto open")
        XCTAssertTrue(p.menus.isOpen(hint2))

        // Showing an independent `auto` popover closes both open hints and open autos.
        p.menus.action("showPopover", ["auto2"])
        XCTAssertFalse(p.menus.isOpen(hint2), "auto popover closes non-ancestor hint")
        XCTAssertFalse(p.menus.isOpen(auto1), "auto popover closes sibling auto")
        XCTAssertTrue(p.menus.isOpen(auto2))
    }

    func testAutoOpenedFromInsideHintJoinsHintStackAndClosesWithDismissedHint() throws {
        let (p, _) = makeHost()
        buildTwoStackPage(p)
        let auto1 = try XCTUnwrap(p.views[10]), hint1 = try XCTUnwrap(p.views[30])
        let hint2 = try XCTUnwrap(p.views[40]), autoInHint = try XCTUnwrap(p.views[50])

        // 1) Hint nested inside `auto1` (`auto1` -> `hint1` -> `auto-in-hint`):
        // opening `auto-in-hint` keeps both its ancestor `hint1` and `hint1`'s ancestor `auto1`.
        p.menus.action("showPopover", ["auto1"])
        p.menus.action("showPopover", ["hint1", "in-auto1-hint-btn"])
        p.menus.action("showPopover", ["auto-in-hint", "in-hint1-auto-btn"])
        XCTAssertTrue(p.menus.isOpen(auto1), "auto ancestor of hint stays open")
        XCTAssertTrue(p.menus.isOpen(hint1))
        XCTAssertTrue(p.menus.isOpen(autoInHint))
        XCTAssertEqual(p.menus.agentOpen[autoInHint.id]?.stack, .hint, "auto opened from inside hint joins hint stack")

        // Opening a sibling hint dismisses both `auto-in-hint` and `hint1`, leaving `auto1` open.
        p.menus.action("showPopover", ["hint2"])
        XCTAssertFalse(p.menus.isOpen(autoInHint), "auto nested in dismissed hint closes with it")
        XCTAssertFalse(p.menus.isOpen(hint1))
        XCTAssertTrue(p.menus.isOpen(auto1), "independent auto stays open")
        XCTAssertTrue(p.menus.isOpen(hint2))

        // Direct `hidePopover` on `hint1` also closes `auto-in-hint` while leaving `auto1` open.
        p.menus.action("showPopover", ["hint1", "in-auto1-hint-btn"])
        p.menus.action("showPopover", ["auto-in-hint", "in-hint1-auto-btn"])
        p.menus.action("hidePopover", ["hint1"])
        XCTAssertFalse(p.menus.isOpen(autoInHint))
        XCTAssertFalse(p.menus.isOpen(hint1))
        XCTAssertTrue(p.menus.isOpen(auto1))

        // 2) Independent `hint1` (not nested in `auto1`): opening `auto-in-hint` from inside `hint1`
        // runs HTML's `hide all popovers until hint1`, closing non-ancestor `auto1` while keeping `hint1`.
        p.menus.action("showPopover", ["hint1"])
        XCTAssertTrue(p.menus.isOpen(auto1))
        p.menus.action("showPopover", ["auto-in-hint", "in-hint1-auto-btn"])
        XCTAssertFalse(p.menus.isOpen(auto1), "hide all popovers until independent hint closes non-ancestor auto")
        XCTAssertTrue(p.menus.isOpen(hint1))
        XCTAssertTrue(p.menus.isOpen(autoInHint))
        p.menus.action("showPopover", ["hint2"])
        XCTAssertFalse(p.menus.isOpen(autoInHint))
        XCTAssertFalse(p.menus.isOpen(hint1))
        XCTAssertTrue(p.menus.isOpen(hint2))
    }

    func testHintNestedInsideAutoClosesWithParentAutoWhileIndependentHintStays() throws {
        let (p, _) = makeHost()
        buildTwoStackPage(p)
        let auto1 = try XCTUnwrap(p.views[10]), hint1 = try XCTUnwrap(p.views[30])
        let hintInAuto = try XCTUnwrap(p.views[60])

        p.menus.action("showPopover", ["auto1"])
        p.menus.action("showPopover", ["hint-in-auto", "in-auto1-hint-btn"])
        XCTAssertTrue(p.menus.isOpen(auto1))
        XCTAssertTrue(p.menus.isOpen(hintInAuto))

        p.menus.action("hidePopover", ["auto1"])
        XCTAssertFalse(p.menus.isOpen(auto1))
        XCTAssertFalse(p.menus.isOpen(hintInAuto), "hint nested in auto closes when parent auto hides")

        // An independent hint stays open when `auto1` hides.
        p.menus.action("showPopover", ["auto1"])
        p.menus.action("showPopover", ["hint1"])
        p.menus.action("hidePopover", ["auto1"])
        XCTAssertFalse(p.menus.isOpen(auto1))
        XCTAssertTrue(p.menus.isOpen(hint1), "independent hint stays open when auto hides")
    }

    func testLightDismissFollowsTwoStacksAndKeepsInvokerTogglesClean() throws {
        let (p, _) = makeHost()
        buildTwoStackPage(p)
        let root = try XCTUnwrap(p.views[1]), auto1 = try XCTUnwrap(p.views[10]), auto1Text = try XCTUnwrap(p.views[11])
        let inAutoHintBtn = try XCTUnwrap(p.views[12]), hint1 = try XCTUnwrap(p.views[30]), hint1Text = try XCTUnwrap(p.views[31])
        let hintInAuto = try XCTUnwrap(p.views[60]), hintInAutoText = try XCTUnwrap(p.views[61]), manual1 = try XCTUnwrap(p.views[70])

        // Tap inside `auto1` closes independent `hint1` and keeps `auto1`.
        p.menus.action("showPopover", ["auto1"])
        p.menus.action("showPopover", ["hint1"])
        p.menus.lightDismiss(auto1Text)
        XCTAssertFalse(p.menus.isOpen(hint1))
        XCTAssertTrue(p.menus.isOpen(auto1))

        // Tap inside independent `hint1` closes `auto1` (outside `auto1`) and keeps `hint1`.
        p.menus.action("showPopover", ["hint1"])
        p.menus.lightDismiss(hint1Text)
        XCTAssertFalse(p.menus.isOpen(auto1))
        XCTAssertTrue(p.menus.isOpen(hint1))

        // Tap inside `hint-in-auto` keeps both `auto1` and `hint-in-auto`.
        p.menus.action("showPopover", ["auto1"])
        p.menus.action("showPopover", ["hint-in-auto", "in-auto1-hint-btn"])
        p.menus.lightDismiss(hintInAutoText)
        XCTAssertTrue(p.menus.isOpen(auto1))
        XCTAssertTrue(p.menus.isOpen(hintInAuto))

        // Tapping `in-auto1-hint-btn` (which toggles `hint-in-auto`) keeps both open during lightDismiss
        // so `invoke` cleanly toggles `hint-in-auto` closed without closing `auto1`.
        p.menus.lightDismiss(inAutoHintBtn)
        XCTAssertTrue(p.menus.isOpen(hintInAuto))
        p.menus.invoke(inAutoHintBtn)
        XCTAssertFalse(p.menus.isOpen(hintInAuto))
        XCTAssertTrue(p.menus.isOpen(auto1))

        // Tap on page outside all closes both stacks and leaves `manual1` open.
        p.menus.action("showPopover", ["hint1"])
        p.menus.action("showPopover", ["manual1"])
        p.menus.lightDismiss(root)
        XCTAssertFalse(p.menus.isOpen(hint1))
        XCTAssertFalse(p.menus.isOpen(auto1))
        XCTAssertTrue(p.menus.isOpen(manual1))
    }

    func testEscapeClosesTopmostStackFirstAndGatesLowerEscapeShortcuts() throws {
        let (p, _) = makeHost()
        buildTwoStackPage(p)
        let root = try XCTUnwrap(p.views[1]), escBtn = try XCTUnwrap(p.views[2])
        let auto1 = try XCTUnwrap(p.views[10]), hint1 = try XCTUnwrap(p.views[30]), autoInHint = try XCTUnwrap(p.views[50])

        p.menus.action("showPopover", ["auto1"])
        p.menus.action("showPopover", ["hint1"])
        XCTAssertGreaterThan(p.shortcutAutoEscapeFloor(), 0)
        XCTAssertNil(p.shortcut(key: "Escape", held: "", focus: nil), "open hint blocks lower-ranked Escape shortcut")

        // First Escape closes newer `hint1`, leaving `auto1` open.
        XCTAssertTrue(p.keyDown(at: root, "Escape"))
        XCTAssertFalse(p.menus.isOpen(hint1))
        XCTAssertTrue(p.menus.isOpen(auto1))
        XCTAssertNil(p.shortcut(key: "Escape", held: "", focus: nil), "remaining auto still blocks page Escape shortcut")

        // Second Escape closes `auto1`, restoring the page Escape shortcut.
        XCTAssertTrue(p.keyDown(at: root, "Escape"))
        XCTAssertFalse(p.menus.isOpen(auto1))
        XCTAssertEqual(p.shortcutAutoEscapeFloor(), 0)
        XCTAssertTrue(p.shortcut(key: "Escape", held: "", focus: nil) === escBtn)

        // Nested `auto` inside `hint`: Escape closes `auto-in-hint` first, then `hint1`.
        p.menus.action("showPopover", ["hint1"])
        p.menus.action("showPopover", ["auto-in-hint", "in-hint1-auto-btn"])
        XCTAssertTrue(p.keyDown(at: root, "Escape"))
        XCTAssertFalse(p.menus.isOpen(autoInHint))
        XCTAssertTrue(p.menus.isOpen(hint1))
        XCTAssertTrue(p.keyDown(at: root, "Escape"))
        XCTAssertFalse(p.menus.isOpen(hint1))
    }

    func testUnknownRuntimePopoverWordActsAsManualAndCaseInsensitiveKeywordsMatch() throws {
        let (p, _) = makeHost()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["id": "root"]],
            ["op": "create", "id": 2, "kind": "button", "props": ["id": "esc-btn", "accessibilityKeyShortcuts": "Escape", "appearance": "none"], "handlers": ["press"]],
            ["op": "create", "id": 3, "kind": "button", "props": ["popovertarget": "bogus-menu", "appearance": "none"]],
            ["op": "create", "id": 10, "kind": "view", "props": ["id": "bogus", "popover": "bogus"]],
            ["op": "create", "id": 11, "kind": "text", "props": ["text": "Unknown word"]],
            ["op": "create", "id": 12, "kind": "view", "props": ["id": "bogus-menu", "popover": "bogus", "accessibilityRole": "menu"]],
            ["op": "create", "id": 13, "kind": "button", "props": [String: String](), "handlers": ["press"]],
            ["op": "create", "id": 14, "kind": "text", "props": ["text": "Item"]],
            ["op": "create", "id": 15, "kind": "view", "props": ["id": "bogus-alert", "popover": "bogus", "accessibilityRole": "alertdialog"]],
            ["op": "create", "id": 20, "kind": "view", "props": ["id": "upper-auto", "popover": "AUTO"]],
            ["op": "create", "id": 21, "kind": "view", "props": ["id": "empty-auto", "popover": ""]],
            ["op": "create", "id": 22, "kind": "view", "props": ["id": "upper-hint", "popover": "HINT"]],
            ["op": "create", "id": 23, "kind": "view", "props": ["id": "mixed-manual", "popover": "Manual"]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 13, "ids": [14]],
            ["op": "children", "id": 12, "ids": [13]],
            ["op": "children", "id": 1, "ids": [2, 3, 10, 12, 15, 20, 21, 22, 23]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 800],
            ["op": "frame", "id": 2, "x": 10, "y": 10, "w": 80, "h": 40],
            ["op": "frame", "id": 3, "x": 100, "y": 10, "w": 80, "h": 40],
            ["op": "frame", "id": 10, "x": 20, "y": 80, "w": 160, "h": 60],
            ["op": "frame", "id": 12, "x": 20, "y": 160, "w": 160, "h": 60],
            ["op": "frame", "id": 15, "x": 20, "y": 240, "w": 160, "h": 60],
            ["op": "frame", "id": 20, "x": 20, "y": 320, "w": 160, "h": 60],
            ["op": "frame", "id": 21, "x": 20, "y": 400, "w": 160, "h": 60],
            ["op": "frame", "id": 22, "x": 20, "y": 480, "w": 160, "h": 60],
            ["op": "frame", "id": 23, "x": 20, "y": 560, "w": 160, "h": 60],
        ]))
        let root = try XCTUnwrap(p.views[1]), escBtn = try XCTUnwrap(p.views[2]), menuTrigger = try XCTUnwrap(p.views[3])
        let bogus = try XCTUnwrap(p.views[10]), bogusMenu = try XCTUnwrap(p.views[12]), bogusAlert = try XCTUnwrap(p.views[15])
        let upperAuto = try XCTUnwrap(p.views[20]), emptyAuto = try XCTUnwrap(p.views[21])
        let upperHint = try XCTUnwrap(p.views[22]), mixedManual = try XCTUnwrap(p.views[23])

        // Unknown runtime word is manual and never presented as UIKit menu or alert.
        XCTAssertEqual(bogus.popoverKind, .manual)
        XCTAssertFalse(p.menus.pullsDown(bogusMenu))
        XCTAssertFalse(p.menus.isConfirmation(bogusAlert))
        XCTAssertFalse(menuTrigger.subviews.contains { ($0 as? UIButton)?.showsMenuAsPrimaryAction == true })

        p.menus.action("showPopover", ["bogus"])
        XCTAssertTrue(p.menus.isOpen(bogus))
        XCTAssertNil(p.menus.agentOpen[bogus.id]?.stack)
        XCTAssertEqual(p.shortcutAutoEscapeFloor(), 0)
        XCTAssertTrue(p.shortcut(key: "Escape", held: "", focus: nil) === escBtn)
        p.menus.lightDismiss(root)
        XCTAssertTrue(p.menus.isOpen(bogus), "unknown word does not light-dismiss")
        XCTAssertFalse(p.keyDown(at: root, "Escape"), "Escape does not close unknown word")
        XCTAssertTrue(p.menus.isOpen(bogus))

        // ASCII case-insensitive matching: "AUTO" / "" are auto, "HINT" is hint, "Manual" is manual.
        p.menus.action("showPopover", ["upper-auto"])
        p.menus.action("showPopover", ["upper-hint"])
        p.menus.action("showPopover", ["mixed-manual"])
        XCTAssertTrue(p.menus.isOpen(bogus))
        XCTAssertTrue(p.menus.isOpen(upperAuto))
        XCTAssertTrue(p.menus.isOpen(upperHint))
        XCTAssertTrue(p.menus.isOpen(mixedManual))
        XCTAssertEqual(p.menus.agentOpen[upperAuto.id]?.stack, .auto)
        XCTAssertEqual(p.menus.agentOpen[upperHint.id]?.stack, .hint)
        XCTAssertNil(p.menus.agentOpen[mixedManual.id]?.stack)

        // Showing `""` (empty -> auto) closes `"HINT"` and `"AUTO"` while leaving `"bogus"` and `"Manual"`.
        p.menus.action("showPopover", ["empty-auto"])
        XCTAssertFalse(p.menus.isOpen(upperHint))
        XCTAssertFalse(p.menus.isOpen(upperAuto))
        XCTAssertTrue(p.menus.isOpen(emptyAuto))
        XCTAssertTrue(p.menus.isOpen(bogus))
        XCTAssertTrue(p.menus.isOpen(mixedManual))

        // Dynamically changing an open popover's `popover` state closes it on sync.
        p.apply(wireBatch([["op": "props", "id": 21, "set": ["popover": "manual"]]]))
        XCTAssertFalse(p.menus.isOpen(emptyAuto), "changing popover kind closes open popover")
    }

    func testHintIsPaintedWithoutNativeMenuOrAlertAndKeepsFocusWithoutAutofocus() throws {
        let (p, _) = makeHost()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["id": "root"]],
            ["op": "create", "id": 2, "kind": "input", "props": ["id": "page-input", "value": "hello"]],
            ["op": "create", "id": 3, "kind": "button", "props": ["popovertarget": "hint-menu", "appearance": "none"]],
            ["op": "create", "id": 10, "kind": "view", "props": ["id": "hint-menu", "popover": "hint", "accessibilityRole": "menu"]],
            ["op": "create", "id": 11, "kind": "button", "props": [String: String](), "handlers": ["press"]],
            ["op": "create", "id": 12, "kind": "text", "props": ["text": "Row"]],
            ["op": "create", "id": 20, "kind": "view", "props": ["id": "hint-alert", "popover": "hint", "accessibilityRole": "alertdialog"]],
            ["op": "create", "id": 21, "kind": "text", "props": ["text": "Heads up"]],
            ["op": "create", "id": 30, "kind": "view", "props": ["id": "hint-focus", "popover": "hint"]],
            ["op": "create", "id": 31, "kind": "input", "props": ["id": "hint-input", "autofocus": "true", "value": ""]],
            ["op": "children", "id": 11, "ids": [12]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 20, "ids": [21]],
            ["op": "children", "id": 30, "ids": [31]],
            ["op": "children", "id": 1, "ids": [2, 3, 10, 20, 30]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 800],
            ["op": "frame", "id": 2, "x": 20, "y": 20, "w": 200, "h": 40],
            ["op": "frame", "id": 3, "x": 240, "y": 20, "w": 80, "h": 40],
            ["op": "frame", "id": 10, "x": 20, "y": 100, "w": 180, "h": 60],
            ["op": "frame", "id": 11, "x": 0, "y": 0, "w": 180, "h": 44],
            ["op": "frame", "id": 20, "x": 20, "y": 180, "w": 180, "h": 60],
            ["op": "frame", "id": 30, "x": 20, "y": 260, "w": 200, "h": 60],
            ["op": "frame", "id": 31, "x": 10, "y": 10, "w": 180, "h": 40],
        ]))
        let pageField = try XCTUnwrap(p.views[2]?.field)
        let trigger = try XCTUnwrap(p.views[3])
        let hintMenu = try XCTUnwrap(p.views[10]), hintAlert = try XCTUnwrap(p.views[20])
        let hintFocus = try XCTUnwrap(p.views[30]), hintField = try XCTUnwrap(p.views[31]?.field)

        // Hint never becomes a UIKit pull-down or alert confirmation.
        XCTAssertFalse(p.menus.pullsDown(hintMenu))
        XCTAssertFalse(p.menus.opensMenu(hintMenu))
        XCTAssertFalse(p.menus.isConfirmation(hintAlert))
        XCTAssertFalse(trigger.subviews.contains { ($0 as? UIButton)?.showsMenuAsPrimaryAction == true })

        XCTAssertTrue(pageField.becomeFirstResponder())
        p.menus.action("showPopover", ["hint-menu"])
        XCTAssertTrue(p.menus.isOpen(hintMenu))
        XCTAssertFalse(hintMenu.isHidden)
        XCTAssertTrue(pageField.isFirstResponder, "hint without autofocus preserves current focus")

        p.menus.action("showPopover", ["hint-alert"])
        XCTAssertTrue(p.menus.isOpen(hintAlert))
        XCTAssertNil(p.menus.confirmation, "hint alertdialog paints instead of UIAlertController")
        XCTAssertTrue(pageField.isFirstResponder)

        p.menus.action("showPopover", ["hint-focus"])
        XCTAssertTrue(p.menus.isOpen(hintFocus))
        XCTAssertTrue(hintField.isFirstResponder, "hint with autofocus focuses its autofocus field")
        p.menus.action("hidePopover", ["hint-focus"])
        XCTAssertFalse(hintField.isFirstResponder)
    }

    func testSimultaneousAutoAndHintStackAndHitTestInOpeningOrder() throws {
        let (p, window) = makeHost()
        buildTwoStackPage(p)
        let auto1 = try XCTUnwrap(p.views[10]), hint1 = try XCTUnwrap(p.views[30])

        // Place `auto1` at (20, 100, 200, 120) and `hint1` overlapping at (100, 120, 200, 100).
        p.menus.action("showPopover", ["auto1"])
        p.menus.action("showPopover", ["hint1"])
        auto1.frame = CGRect(x: 20, y: 100, width: 200, height: 120)
        hint1.frame = CGRect(x: 100, y: 120, width: 200, height: 100)

        let autoLayer = try XCTUnwrap(p.menus.agentOpen[auto1.id]?.layer)
        let hintLayer = try XCTUnwrap(p.menus.agentOpen[hint1.id]?.layer)
        let subviews = try XCTUnwrap(autoLayer.superview?.subviews)
        let autoIndex = try XCTUnwrap(subviews.firstIndex(of: autoLayer))
        let hintIndex = try XCTUnwrap(subviews.firstIndex(of: hintLayer))
        XCTAssertGreaterThan(hintIndex, autoIndex, "later-opened hint layer sits above earlier auto layer")

        // Overlap hits `hint1`; non-overlapping area of `auto1` passes through `hint1`'s layer and hits `auto1`.
        let overlapPoint = hint1.convert(CGPoint(x: 20, y: 20), to: window)
        let overlapHit = try XCTUnwrap(window.hitTest(overlapPoint, with: nil))
        XCTAssertTrue(overlapHit === hint1 || overlapHit.isDescendant(of: hint1), "overlap hits topmost hint")

        let autoOnlyPoint = auto1.convert(CGPoint(x: 20, y: 10), to: window)
        let autoOnlyHit = try XCTUnwrap(window.hitTest(autoOnlyPoint, with: nil))
        XCTAssertTrue(autoOnlyHit === auto1 || autoOnlyHit.isDescendant(of: auto1), "non-overlapping point hits auto beneath hint")
    }
}
#endif
