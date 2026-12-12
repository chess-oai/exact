#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit

/// LLP 1021 D2 (#3617) on macOS: a toolbar's or status item's menu in HTML's stacks, a native menu or alert painted
/// under a hint, a `manual` popover's alert beneath a modal, and popovers drawn nowhere or spared their source's
/// hiding.
final class PopoverHintHandoffMacTests: XCTestCase, PopoverHintFixture {
    var windows: [NSWindow] = []
    private var session: ExactSession?
    override func tearDown() {
        session?.destroy()
        session = nil
        for window in windows { window.close() }
        windows.removeAll()
        super.tearDown()
    }

    private let root = [2, 5, 14, 23, 27, 37, 3, 6, 8, 10, 12, 16, 19, 24, 29, 34, 43, 47]

    /// A status button (70) showing an `auto` menu (72) with one row, the menu authored in the root or in `tip` (6).
    private func addStatusMenu(to p: Presenter, inTip: Bool = false) {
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
            ["op": "children", "id": 1, "ids": root + (inTip ? [70] : [70, 72]) as [Int]],
            ["op": "children", "id": 6, "ids": [7, 15, 41, 49] + (inTip ? [72] : []) as [Int]],
        ]))
    }

    /// `toggle`s of `node` as the app hears them.
    private func toggles(of node: NodeView, in p: Presenter) -> () -> [String] {
        var heard: [String] = []
        node.handlers.insert("toggle")
        p.onClipboard = { id, kind, payload in if id == node.id, kind == 50 { heard.append(payload) } }
        return { heard }
    }

    /// `menu` tracked as AppKit tracks it, `during` run inside its tracking loop, which the handoff to a painted menu ends.
    private func track(_ menu: NSMenu, during: @escaping () -> Void) {
        var tracked = false, ended = false
        let center = NotificationCenter.default
        let began = center.addObserver(forName: NSMenu.didBeginTrackingNotification, object: menu, queue: nil) { _ in
            RunLoop.current.perform(inModes: [.eventTracking, .default]) {
                during()
                tracked = true
                RunLoop.main.add(Timer(timeInterval: 0.5, repeats: false) { _ in if !ended { menu.cancelTrackingWithoutAnimation() } }, forMode: .common)
            }
        }
        let finished = center.addObserver(forName: NSMenu.didEndTrackingNotification, object: menu, queue: nil) { _ in ended = true }
        defer { center.removeObserver(began); center.removeObserver(finished) }
        waitFor("the menu to track and end", facts: { "tracked=\(tracked) ended=\(ended)" }) { tracked && ended }
        waitForMainQueue()
    }

    /// AppKit begins a status item's tracking before it asks for the rows: the menu is filled then, and opens once.
    func testAStatusMenuWhoseTrackingBeginsFirstOpensFilled() throws {
        try XCTSkipIf(ExactEnv.agentMode, "the agent fills a status menu at its tap (StatusItemsMac.swift)")
        let (p, _) = fixture(painted: false)
        defer { p.onClipboard = nil; p.menus.reset(); p.statusItems.reset() }
        addStatusMenu(to: p)
        let statusMenu = try XCTUnwrap(p.views[72])
        let menu = try XCTUnwrap(p.statusItems.items[70]?.menu as? InvokerMenu)
        let heard = toggles(of: statusMenu, in: p)
        let center = NotificationCenter.default
        center.post(name: NSMenu.didBeginTrackingNotification, object: menu)
        XCTAssertFalse(p.menus.isOpen(statusMenu), "not open before it has rows")
        p.menus.menuNeedsUpdate(menu)
        XCTAssertEqual(menu.items.first?.title, "Item")
        XCTAssertTrue(p.menus.isOpen(statusMenu))
        waitForMainQueue()
        center.post(name: NSMenu.didEndTrackingNotification, object: menu)
        XCTAssertFalse(p.menus.isOpen(statusMenu))
        waitForMainQueue()
        XCTAssertEqual(heard(), ["closed,open", "open,closed"])

        // The same through AppKit: the status item's button opens its menu.
        var during: (titles: [String], open: Bool)?
        var ended = false
        let began = center.addObserver(forName: NSMenu.didBeginTrackingNotification, object: menu, queue: nil) { _ in
            RunLoop.current.perform(inModes: [.eventTracking, .default]) {
                during = (menu.items.map(\.title), p.menus.isOpen(statusMenu))
                menu.cancelTrackingWithoutAnimation()
            }
        }
        let finished = center.addObserver(forName: NSMenu.didEndTrackingNotification, object: menu, queue: nil) { _ in ended = true }
        defer { center.removeObserver(began); center.removeObserver(finished) }
        try XCTUnwrap(p.statusItems.items[70]?.button).performClick(nil)
        waitFor("the status item's menu to open and close", facts: { "during=\(String(describing: during)) ended=\(ended)" }) { ended }
        XCTAssertEqual(during?.titles.first, "Item")
        XCTAssertEqual(during?.open, true)
        XCTAssertFalse(p.menus.isOpen(statusMenu))
    }

    /// A status menu authored in a hint joins the hint's stack and closes with it. One whose popover changed while
    /// AppKit tracks it closes when a hint shows, and one whose button leaves the page or hides closes as that batch lands.
    func testAStatusMenuKeepsTheStackItsShowSettled() throws {
        let (p, _) = fixture(painted: false)
        defer { p.onClipboard = nil; p.menus.reset(); p.statusItems.reset() }
        addStatusMenu(to: p, inTip: true)
        let statusMenu = try XCTUnwrap(p.views[72]), tip = try XCTUnwrap(p.views[6]), tip2 = try XCTUnwrap(p.views[8])
        let menu = try XCTUnwrap(p.statusItems.items[70]?.menu as? InvokerMenu)
        let heard = toggles(of: statusMenu, in: p)
        let center = NotificationCenter.default
        p.menus.action("showPopover", ["tip", "save"])
        p.menus.fill(menu)
        center.post(name: NSMenu.didBeginTrackingNotification, object: menu)
        XCTAssertTrue(p.menus.isOpen(statusMenu) && menu.stack == .hint, "authored in the hint, it joins the hint's stack")
        waitForMainQueue()
        p.menus.action("showPopover", ["tip2", "save"])
        XCTAssertTrue(!p.menus.isOpen(tip) && !p.menus.isOpen(statusMenu) && p.menus.isOpen(tip2))
        XCTAssertFalse(p.menus.entries.contains { $0.popover === statusMenu }, "closed, not painted")
        center.post(name: NSMenu.didEndTrackingNotification, object: menu)
        waitForMainQueue()
        XCTAssertEqual(heard(), ["closed,open", "open,closed"])
        p.menus.reset()

        p.apply(wireBatch([["op": "children", "id": 6, "ids": [7, 15, 41, 49]], ["op": "children", "id": 1, "ids": root + [70, 72]]]))
        for value in ["hint", "manual", "bogus", nil] {
            statusMenu.props["popover"] = "auto"
            p.menus.fill(menu)
            center.post(name: NSMenu.didBeginTrackingNotification, object: menu)
            XCTAssertTrue(p.menus.isOpen(statusMenu) && menu.stack == .auto, String(describing: value))
            statusMenu.props["popover"] = value
            p.menus.action("showPopover", ["tip", "save"])
            XCTAssertTrue(!p.menus.isOpen(statusMenu) && !p.menus.entries.contains { $0.popover === statusMenu } && p.menus.isOpen(tip),
                          String(describing: value))
            center.post(name: NSMenu.didEndTrackingNotification, object: menu)
            p.menus.reset()
        }

        // A `manual` one whose value turns to a word outside the four is no menu now, and closes too.
        statusMenu.props["popover"] = "manual"
        p.menus.fill(menu)
        center.post(name: NSMenu.didBeginTrackingNotification, object: menu)
        XCTAssertTrue(p.menus.isOpen(statusMenu) && menu.stack == nil)
        statusMenu.props["popover"] = "bogus"
        p.menus.action("showPopover", ["tip", "save"])
        XCTAssertTrue(!p.menus.isOpen(statusMenu) && p.menus.isOpen(tip))
        center.post(name: NSMenu.didEndTrackingNotification, object: menu)
        p.menus.reset()

        // Its button leaving the page, or hidden, closes it as the batch lands.
        statusMenu.props["popover"] = "auto"
        for change: [String: Any] in [["op": "children", "id": 1, "ids": root + [72]], ["op": "style", "id": 70, "style": ["display": "none"]]] {
            p.apply(wireBatch([["op": "children", "id": 1, "ids": root + [70, 72]], ["op": "style", "id": 70, "style": [:]]]))
            let menu = try XCTUnwrap(p.statusItems.items[70]?.menu as? InvokerMenu)
            p.menus.fill(menu)
            center.post(name: NSMenu.didBeginTrackingNotification, object: menu)
            XCTAssertTrue(p.menus.isOpen(statusMenu), "\(change)")
            p.apply(wireBatch([change]))
            XCTAssertFalse(p.menus.isOpen(statusMenu), "\(change)")
            center.post(name: NSMenu.didEndTrackingNotification, object: menu)
        }
        p.apply(wireBatch([["op": "children", "id": 1, "ids": root + [70, 72]], ["op": "style", "id": 70, "style": [:]]]))

        // `hidePopover` closes it while AppKit tracks it, as it closes an entry.
        let shown = try XCTUnwrap(p.statusItems.items[70]?.menu as? InvokerMenu)
        p.menus.fill(shown)
        center.post(name: NSMenu.didBeginTrackingNotification, object: shown)
        XCTAssertTrue(p.menus.isOpen(statusMenu))
        p.menus.action("hidePopover", ["status-menu"])
        XCTAssertFalse(p.menus.isOpen(statusMenu), "hidePopover closes it")
        center.post(name: NSMenu.didEndTrackingNotification, object: shown)
    }

    /// A fill AppKit does not track (an accessibility client's read of the closed menu) holds for its turn alone: a
    /// later tracking opens the menu once, with its own fill.
    func testAStatusMenuFilledButNotTrackedOpensNothingLater() throws {
        try XCTSkipIf(ExactEnv.agentMode, "the agent fills a status menu at its tap (StatusItemsMac.swift)")
        let (p, _) = fixture(painted: false)
        defer { p.onClipboard = nil; p.menus.reset(); p.statusItems.reset() }
        addStatusMenu(to: p)
        let statusMenu = try XCTUnwrap(p.views[72])
        let menu = try XCTUnwrap(p.statusItems.items[70]?.menu as? InvokerMenu)
        let heard = toggles(of: statusMenu, in: p)
        let center = NotificationCenter.default
        p.menus.fill(menu)
        XCTAssertEqual(menu.items.first?.title, "Item")
        waitForMainQueue()
        center.post(name: NSMenu.didBeginTrackingNotification, object: menu)
        XCTAssertFalse(p.menus.isOpen(statusMenu), "not open before this tracking's fill")
        p.menus.menuNeedsUpdate(menu)
        XCTAssertTrue(p.menus.isOpen(statusMenu))
        waitForMainQueue()
        center.post(name: NSMenu.didEndTrackingNotification, object: menu)
        waitForMainQueue()
        XCTAssertEqual(heard(), ["closed,open", "open,closed"])
    }

    /// A click on a status button whose menu is open in the page opens no empty menu: AppKit's tracking ends as it
    /// begins, in either order of tracking and fill, and the click toggles the popover closed as a press would.
    func testClickingAStatusButtonWhoseMenuIsOpenInThePageClosesIt() throws {
        let (p, _) = fixture(painted: true)
        defer { p.menus.reset(); p.statusItems.reset() }
        addStatusMenu(to: p)
        let statusMenu = try XCTUnwrap(p.views[72])
        let menu = try XCTUnwrap(p.statusItems.items[70]?.menu as? InvokerMenu)
        let center = NotificationCenter.default
        for trackingFirst in [true, false] {
            p.menus.action("showPopover", ["status-menu"])
            XCTAssertTrue(p.menus.entries.contains { $0.popover === statusMenu }, "trackingFirst=\(trackingFirst)")
            if trackingFirst { center.post(name: NSMenu.didBeginTrackingNotification, object: menu) }
            p.menus.fill(menu)
            XCTAssertTrue(menu.items.isEmpty && menu.declined != trackingFirst, "trackingFirst=\(trackingFirst)")
            if !trackingFirst { center.post(name: NSMenu.didBeginTrackingNotification, object: menu) }
            XCTAssertFalse(menu.declined, "trackingFirst=\(trackingFirst)")
            center.post(name: NSMenu.didEndTrackingNotification, object: menu)
            waitForMainQueue()
            XCTAssertFalse(p.menus.isOpen(statusMenu), "trackingFirst=\(trackingFirst)")
        }
    }

    /// A popover authored in a menu AppKit tracks has that menu as its ancestor: showing it leaves the menu open.
    func testAPopoverAuthoredInATrackedStatusMenuLeavesTheMenuOpen() throws {
        let (p, _) = fixture(painted: false)
        defer { p.menus.reset(); p.statusItems.reset() }
        addStatusMenu(to: p)
        p.apply(wireBatch([
            ["op": "create", "id": 79, "kind": "view", "props": ["id": "status-child", "popover": "auto"]],
            ["op": "create", "id": 81, "kind": "text", "props": ["text": "Child"]],
            ["op": "frame", "id": 79, "x": 0, "y": 0, "w": 100, "h": 30], ["op": "frame", "id": 81, "x": 8, "y": 4, "w": 80, "h": 20],
            ["op": "children", "id": 79, "ids": [81]], ["op": "children", "id": 72, "ids": [73, 79]],
        ]))
        let statusMenu = try XCTUnwrap(p.views[72]), child = try XCTUnwrap(p.views[79])
        let menu = try XCTUnwrap(p.statusItems.items[70]?.menu as? InvokerMenu)
        p.menus.fill(menu)
        NotificationCenter.default.post(name: NSMenu.didBeginTrackingNotification, object: menu)
        XCTAssertTrue(p.menus.isOpen(statusMenu))
        p.menus.action("showPopover", ["status-child"])
        XCTAssertTrue(p.menus.isOpen(statusMenu) && p.menus.isOpen(child))
        NotificationCenter.default.post(name: NSMenu.didEndTrackingNotification, object: menu)
    }

    /// A hint authored in a menu AppKit tracks renders once that menu is painted under it, and takes its autofocus
    /// from the page's field.
    func testAHintAuthoredInATrackedMenuRendersAndTakesItsAutofocus() throws {
        try XCTSkipIf(ExactEnv.agentMode, "the agent paints every menu (LLP 1021 D4)")
        let (p, w) = fixture(painted: false)
        defer { p.menus.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 82, "kind": "view", "props": ["id": "menu-tip", "popover": "hint"]],
            ["op": "create", "id": 83, "kind": "input", "props": ["id": "menu-tip-field", "value": "find", "autofocus": "true"]],
            ["op": "frame", "id": 82, "x": 0, "y": 0, "w": 140, "h": 40], ["op": "frame", "id": 83, "x": 8, "y": 8, "w": 120, "h": 24],
            ["op": "create", "id": 84, "kind": "input", "props": ["id": "page-field", "value": "page"]],
            ["op": "frame", "id": 84, "x": 10, "y": 300, "w": 120, "h": 24],
            ["op": "children", "id": 82, "ids": [83]], ["op": "children", "id": 24, "ids": [25, 31, 82]], ["op": "children", "id": 1, "ids": root + [84]],
        ]))
        let menuPop = try XCTUnwrap(p.views[24]), menuTip = try XCTUnwrap(p.views[82]), field = try XCTUnwrap(p.views[83])
        let pageField = try XCTUnwrap(p.views[84])
        w.makeFirstResponder(p.keyView(of: pageField))
        XCTAssertTrue(p.menus.focusOwner(w) === pageField.field)
        p.menus.action("showPopover", ["menu", "menu-btn"])
        let nsMenu = try XCTUnwrap(p.menus.entries.first { $0.popover === menuPop }?.menu)
        track(nsMenu) { p.menus.action("showPopover", ["menu-tip"]) }
        let entry = try XCTUnwrap(p.menus.entries.first { $0.popover === menuTip })
        XCTAssertTrue(p.menus.isOpen(menuPop) && !entry.layer.isHidden)
        XCTAssertTrue(p.menus.focusOwner(w) === field.field)
    }

    /// A `manual` menu's NSMenu painted under a hint stays out of HTML's stacks while keeping its platform dismissal:
    /// Escape closes the hint, then the menu, and a press outside closes it once the hint has closed. A value the
    /// platform may not dismiss ends that dismissal, and Escape then leaves the menu and reaches page shortcuts.
    func testAManualMenuPaintedUnderAHintStillClosesOnEscapeAndAPressOutside() throws {
        try XCTSkipIf(ExactEnv.agentMode, "the agent paints every menu (LLP 1021 D4)")
        let (p, w) = fixture(painted: false)
        defer { p.onPress = nil; p.menus.reset() }
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }
        let menuPop = try XCTUnwrap(p.views[24]), tip = try XCTUnwrap(p.views[6]), outside = try XCTUnwrap(p.views[27])
        menuPop.props["popover"] = "manual"
        for closer in ["Escape", "a press outside", "hidePopover, once bogus"] {
            pressed.removeAll()
            p.menus.action("showPopover", ["menu", "menu-btn"])
            let nsMenu = try XCTUnwrap(p.menus.entries.first { $0.popover === menuPop }?.menu, closer)
            track(nsMenu) { p.menus.action("showPopover", ["tip", "save"]) }
            let entry = try XCTUnwrap(p.menus.entries.first { $0.popover === menuPop }, closer)
            XCTAssertTrue(entry.menu == nil && entry.stack == nil && entry.platformDismisses && p.menus.isOpen(tip), closer)
            if closer == "Escape" {
                pressEscape(in: w, via: p)
                XCTAssertTrue(p.menus.isOpen(menuPop) && !p.menus.isOpen(tip) && pressed.isEmpty, "the first Escape closes the hint")
                pressEscape(in: w, via: p)
                XCTAssertTrue(pressed.isEmpty, "the second Escape closes the painted manual menu instead of firing esc-btn")
            } else if closer == "a press outside" {
                p.menus.action("hidePopover", ["tip"])
                click(outside, in: w, via: p)
            } else {
                menuPop.props["popover"] = "bogus"
                p.apply(wireBatch([]))
                XCTAssertTrue(entry.stack == nil && !entry.platformDismisses, "a word outside the four may not be platform-dismissed")
                pressEscape(in: w, via: p)
                pressEscape(in: w, via: p)
                XCTAssertTrue(p.menus.isOpen(menuPop) && !p.menus.isOpen(tip), "Escape closes the hint and leaves the menu")
                XCTAssertEqual(pressed, [14], "Escape reaches the page shortcut once bogus")
                p.menus.action("hidePopover", ["menu"])
            }
            XCTAssertFalse(p.menus.isOpen(menuPop), closer)
        }
    }

    /// An `auto` popover's alert that a hint's show leaves open is painted in its place beneath the hint, still open and
    /// with no `toggle`: the first Escape closes the hint, the second the alert.
    func testAnAlertAHintLeavesOpenIsPaintedBeneathIt() throws {
        let (p, w) = fixture(painted: true)
        defer { p.onClipboard = nil; p.alerts.reset(); p.menus.reset() }
        addManualAlertAndDialog(to: p)
        let alert = try XCTUnwrap(p.views[62]), tip = try XCTUnwrap(p.views[6])
        alert.props["popover"] = "auto"
        let heard = toggles(of: alert, in: p)
        p.menus.action("showPopover", ["st-alert", "save"])
        XCTAssertTrue(p.alerts.shows(alert))
        waitForMainQueue()
        p.menus.action("showPopover", ["tip", "save"])
        XCTAssertTrue(p.alerts.presented == nil && p.menus.isOpen(alert) && p.menus.isOpen(tip))
        let entry = try XCTUnwrap(p.menus.entries.first { $0.popover === alert })
        XCTAssertTrue(entry.stack == .auto && entry.native == nil && alert.superview is PopoverLayer)
        XCTAssertEqual(p.menus.entries.map(\.popover.id), [62, 6], "the alert below the hint")
        waitFor("the alert's sheet to leave") { w.attachedSheet == nil }
        waitForMainQueue()
        XCTAssertEqual(heard(), ["closed,open"], "painting it fires no toggle")
        pressEscape(in: w, via: p)
        XCTAssertTrue(p.menus.isOpen(alert) && !p.menus.isOpen(tip), "the first Escape closes the hint")
        pressEscape(in: w, via: p)
        XCTAssertFalse(p.menus.isOpen(alert), "the second closes the alert")
        waitForMainQueue()
        XCTAssertEqual(heard(), ["closed,open", "open,closed"])
    }

    /// A `manual` popover's alert shown from inside an NSPopover that a new modal closes is painted beneath the modal
    /// in the page's window, where its source has gone back, not in the NSPopover's.
    func testAManualAlertShownFromAnNSPopoverIsPaintedInThePageBeneathAModal() throws {
        let (p, w) = fixture(painted: false)
        defer { p.alerts.reset(); p.dialogs.reset(); p.menus.reset() }
        addManualAlertAndDialog(to: p)
        let alert = try XCTUnwrap(p.views[62]), panel = try XCTUnwrap(p.views[3])
        p.menus.action("showPopover", ["panel", "panel-btn"])
        XCTAssertNotNil(p.menus.windowed.first { $0.node === panel })
        p.menus.action("showPopover", ["st-alert", "inside-btn"])
        XCTAssertTrue(p.alerts.shows(alert))
        p.dialogCommand("showModal", "unrelated-dlg")
        XCTAssertTrue(!p.menus.isOpen(panel) && p.menus.isOpen(alert) && p.alerts.presented == nil)
        let layer = try XCTUnwrap(alert.superview as? PopoverLayer)
        XCTAssertTrue(layer.superview === p.viewport && layer.window === w)
    }

    /// A `manual` prompt a new modal leaves open is painted before its field's `change` is heard, so a handler that
    /// hides it then closes it.
    func testAPromptsChangeHeardAsAModalOpensCanHideIt() throws {
        let (p, _) = fixture(painted: true)
        defer { p.onChange = nil; p.alerts.reset(); p.dialogs.reset(); p.menus.reset() }
        addManualAlertAndDialog(to: p)
        p.apply(wireBatch([
            ["op": "create", "id": 100, "kind": "view", "props": ["id": "st-prompt", "popover": "manual", "accessibilityRole": "alertdialog", "accessibilityLabel": "Rename"]],
            ["op": "create", "id": 101, "kind": "input", "handlers": ["change"], "props": ["value": "Untitled", "placeholder": "Name"]],
            ["op": "create", "id": 102, "kind": "button", "props": ["popovertarget": "st-prompt", "popovertargetaction": "hide"], "handlers": ["press"]],
            ["op": "create", "id": 103, "kind": "text", "props": ["text": "Save"]],
            ["op": "create", "id": 104, "kind": "button", "props": ["popovertarget": "st-prompt", "popovertargetaction": "hide"]],
            ["op": "create", "id": 105, "kind": "text", "props": ["text": "Cancel"]],
            ["op": "frame", "id": 100, "x": 0, "y": 0, "w": 200, "h": 100], ["op": "frame", "id": 101, "x": 8, "y": 8, "w": 160, "h": 24],
            ["op": "frame", "id": 102, "x": 8, "y": 40, "w": 80, "h": 28], ["op": "frame", "id": 103, "x": 0, "y": 0, "w": 60, "h": 18],
            ["op": "frame", "id": 104, "x": 96, "y": 40, "w": 80, "h": 28], ["op": "frame", "id": 105, "x": 0, "y": 0, "w": 60, "h": 18],
            ["op": "children", "id": 102, "ids": [103]], ["op": "children", "id": 104, "ids": [105]], ["op": "children", "id": 100, "ids": [101, 102, 104]],
            ["op": "children", "id": 1, "ids": root + [62, 68, 100]],
        ]))
        let prompt = try XCTUnwrap(p.views[100]), field = try XCTUnwrap(p.views[101])
        p.menus.action("showPopover", ["st-prompt", "save"])
        XCTAssertTrue(p.alerts.shows(prompt) && p.alerts.presented?.fields.first === field)
        XCTAssertEqual(p.alerts.type(field, "Kick"), "Kick")
        var heard: [String] = []
        p.onChange = { _, value in heard.append(value); p.menus.action("hidePopover", ["st-prompt"]) }
        p.dialogCommand("showModal", "unrelated-dlg")
        XCTAssertEqual(heard, ["Kick"])
        XCTAssertTrue(p.alerts.presented == nil && !p.menus.isOpen(prompt) && !(prompt.superview is PopoverLayer), "its change's handler hid it")
    }

    /// An alert whose own show hid its source stays up, anchored to nothing, until that source leaves the page.
    func testAnAlertSparedItsSourcesHidingClosesWhenThatSourceLeaves() throws {
        let (p, _) = fixture(painted: true)
        defer { p.alerts.reset(); p.menus.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 80, "kind": "view", "props": ["id": "tip-alert", "popover": "auto", "accessibilityRole": "alertdialog", "accessibilityLabel": "Discard?"]],
            ["op": "create", "id": 88, "kind": "text", "props": ["text": "Cannot undo."]],
            ["op": "create", "id": 84, "kind": "button", "props": ["popovertarget": "tip-alert", "popovertargetaction": "hide"], "handlers": ["press"]],
            ["op": "create", "id": 85, "kind": "text", "props": ["text": "Discard"]],
            ["op": "create", "id": 86, "kind": "button", "props": ["popovertarget": "tip-alert", "popovertargetaction": "hide"]],
            ["op": "create", "id": 87, "kind": "text", "props": ["text": "Cancel"]],
            ["op": "frame", "id": 80, "x": 0, "y": 0, "w": 200, "h": 80], ["op": "frame", "id": 88, "x": 8, "y": 8, "w": 160, "h": 20],
            ["op": "frame", "id": 84, "x": 8, "y": 40, "w": 80, "h": 28], ["op": "frame", "id": 85, "x": 0, "y": 0, "w": 60, "h": 18],
            ["op": "frame", "id": 86, "x": 96, "y": 40, "w": 80, "h": 28], ["op": "frame", "id": 87, "x": 0, "y": 0, "w": 60, "h": 18],
            ["op": "children", "id": 84, "ids": [85]], ["op": "children", "id": 86, "ids": [87]], ["op": "children", "id": 80, "ids": [88, 84, 86]],
            ["op": "children", "id": 6, "ids": [7, 15, 41, 49, 80]],
        ]))
        let panel = try XCTUnwrap(p.views[3]), tipAlert = try XCTUnwrap(p.views[80])
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.menus.action("showPopover", ["tip", "save"])
        p.menus.action("showPopover", ["tip-alert", "inside-btn"])
        let owner = try XCTUnwrap(p.alerts.presented)
        XCTAssertTrue(owner.node === tipAlert && !p.menus.isOpen(panel) && owner.source == nil && owner.spared)
        p.apply(wireBatch([]))
        XCTAssertTrue(p.alerts.shows(tipAlert), "its own show's hiding of its source is spared")
        p.apply(wireBatch([["op": "children", "id": 3, "ids": [28, 38, 39, 46]]]))
        XCTAssertFalse(p.alerts.shows(tipAlert), "its source left the page")
    }

    /// The page with a `manual` alert-shaped popover (62, shown as NSAlert) and an unrelated modal dialog (68)
    /// holding a button (75) that shows an `auto` popover (77).
    private func addManualAlertAndDialog(to p: Presenter) {
        p.apply(wireBatch([
            ["op": "create", "id": 62, "kind": "view", "props": ["id": "st-alert", "popover": "manual", "accessibilityRole": "alertdialog", "accessibilityLabel": "Discard?"]],
            ["op": "create", "id": 63, "kind": "text", "props": ["text": "Cannot undo."]],
            ["op": "create", "id": 64, "kind": "button", "props": ["popovertarget": "st-alert", "popovertargetaction": "hide"], "handlers": ["press"]],
            ["op": "create", "id": 65, "kind": "text", "props": ["text": "Discard"]],
            ["op": "create", "id": 66, "kind": "button", "props": ["popovertarget": "st-alert", "popovertargetaction": "hide"]],
            ["op": "create", "id": 67, "kind": "text", "props": ["text": "Cancel"]],
            ["op": "create", "id": 68, "kind": "view", "props": ["id": "unrelated-dlg", "semanticTag": "dialog"]],
            ["op": "create", "id": 69, "kind": "text", "props": ["text": "Modal"]],
            ["op": "create", "id": 75, "kind": "button", "props": ["id": "dlg-btn", "popovertarget": "dlg-pop"]],
            ["op": "create", "id": 76, "kind": "text", "props": ["text": "More"]],
            ["op": "create", "id": 77, "kind": "view", "props": ["id": "dlg-pop", "popover": "auto"]],
            ["op": "create", "id": 78, "kind": "text", "props": ["text": "In the dialog"]],
            ["op": "frame", "id": 62, "x": 0, "y": 0, "w": 200, "h": 100], ["op": "frame", "id": 63, "x": 8, "y": 8, "w": 160, "h": 20],
            ["op": "frame", "id": 64, "x": 8, "y": 40, "w": 80, "h": 28], ["op": "frame", "id": 65, "x": 0, "y": 0, "w": 60, "h": 18],
            ["op": "frame", "id": 66, "x": 96, "y": 40, "w": 80, "h": 28], ["op": "frame", "id": 67, "x": 0, "y": 0, "w": 60, "h": 18],
            ["op": "frame", "id": 68, "x": 100, "y": 60, "w": 300, "h": 200], ["op": "frame", "id": 69, "x": 8, "y": 150, "w": 100, "h": 20],
            ["op": "frame", "id": 75, "x": 8, "y": 8, "w": 80, "h": 24], ["op": "frame", "id": 76, "x": 0, "y": 0, "w": 60, "h": 18],
            ["op": "frame", "id": 77, "x": 0, "y": 0, "w": 120, "h": 40], ["op": "frame", "id": 78, "x": 8, "y": 8, "w": 100, "h": 20],
            ["op": "children", "id": 64, "ids": [65]], ["op": "children", "id": 66, "ids": [67]], ["op": "children", "id": 62, "ids": [63, 64, 66]],
            ["op": "children", "id": 75, "ids": [76]], ["op": "children", "id": 77, "ids": [78]], ["op": "children", "id": 68, "ids": [69, 75, 77]],
            ["op": "children", "id": 1, "ids": root + [62, 68]],
        ]))
    }

    /// `showModal` leaves a `manual` popover open beneath the dialog, as HTML does, a manual popover's alert painted
    /// there: the agent's taps and keys, `state.dialog` and a press in the dialog are the dialog's.
    func testAManualAlertPopoverStaysPaintedBeneathAModal() throws {
        _ = NSApplication.shared
        clicksArriveAsInTheKeyWindow() // the agent's own rule, which a test's process does not have (LLP 1115.000 D7.9)
        let session = ExactApp.shared.makeSession(label: "popover-hint-alert-mac")
        self.session = session
        let (p, w) = fixture(painted: true, presenter: session.presenter)
        defer { p.alerts.reset(); p.dialogs.reset(); p.menus.reset() }
        addManualAlertAndDialog(to: p)
        let alert = try XCTUnwrap(p.views[62]), dlg = try XCTUnwrap(p.views[68]), manual = try XCTUnwrap(p.views[29])
        let dlgBtn = try XCTUnwrap(p.views[75]), dlgPop = try XCTUnwrap(p.views[77]), dlgText = try XCTUnwrap(p.views[69])
        let agent = Agent(session: session)
        p.menus.action("showPopover", ["st-alert", "save"])
        let owner = try XCTUnwrap(p.alerts.presented)
        XCTAssertTrue(owner.node === alert && w.attachedSheet === owner.alert.window)
        p.menus.action("showPopover", ["m", "save"])
        p.dialogCommand("showModal", "unrelated-dlg")
        XCTAssertTrue(p.dialogs.active === dlg && p.alerts.presented == nil && p.menus.isOpen(alert) && p.menus.isOpen(manual))
        waitFor("the alert's sheet to leave") { w.attachedSheet == nil }
        let entry = try XCTUnwrap(p.menus.entries.first { $0.popover === alert })
        XCTAssertTrue(entry.menu == nil && entry.native == nil && alert.superview is PopoverLayer && entry.order < p.dialogs.modalOrder)
        XCTAssertEqual(p.dialogs.observation?["dialog"] as? Int, Int(dlg.id))
        XCTAssertNil(agent.tap(["id": Int(dlgBtn.id)])["error"])
        XCTAssertTrue(p.menus.isOpen(dlgPop))
        click(dlgText, in: w, via: p)
        XCTAssertFalse(p.menus.isOpen(dlgPop), "a press in the dialog outside its popover dismisses it")
        let escape = agent.type(["id": Int(dlgBtn.id), "key": "Escape"])
        XCTAssertNotEqual(escape["native"] as? String, "NSAlert", "\(escape)")
        XCTAssertTrue(p.menus.isOpen(alert) && p.menus.isOpen(manual))
    }

    /// The same in AppKit's sheets: the dialog's sheet is on the window, not on the alert's, and hiding the alert
    /// beneath it leaves the dialog up.
    func testHidingAManualAlertPopoverBeneathADialogSheetLeavesTheSheet() throws {
        let (p, w) = fixture(painted: true)
        defer { p.alerts.reset(); p.dialogs.reset(); p.menus.reset() }
        p.dialogs.painted = false
        addManualAlertAndDialog(to: p)
        let alert = try XCTUnwrap(p.views[62]), dlg = try XCTUnwrap(p.views[68])
        p.menus.action("showPopover", ["st-alert", "save"])
        let owner = try XCTUnwrap(p.alerts.presented)
        XCTAssertTrue(w.attachedSheet === owner.alert.window)
        p.dialogCommand("showModal", "unrelated-dlg")
        let sheet = try XCTUnwrap(p.dialogs.entries.last?.sheet?.window)
        waitFor("the dialog's sheet on the window", facts: { "\(String(describing: w.attachedSheet))" }) { w.attachedSheet === sheet }
        XCTAssertTrue(p.alerts.presented == nil && p.menus.isOpen(alert))
        p.menus.action("hidePopover", ["st-alert"])
        XCTAssertFalse(p.menus.isOpen(alert))
        XCTAssertTrue(w.attachedSheet === sheet && p.dialogs.active === dlg, "the dialog's sheet stays")
    }

    /// A popover drawn nowhere is in no modal's accessibility tree.
    func testAPopoverDrawnNowhereIsInNoModalAccessibilityTree() throws {
        let (p, _) = fixture(painted: true)
        defer { p.dialogs.reset(); p.menus.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 60, "kind": "view", "props": ["id": "tab-dlg", "semanticTag": "dialog"]],
            ["op": "create", "id": 61, "kind": "view", "props": ["id": "dlg-panel", "popover": "auto"]],
            ["op": "create", "id": 62, "kind": "view", "props": ["id": "dlg-child", "popover": "auto"]],
            ["op": "create", "id": 63, "kind": "input", "props": ["id": "dlg-hidden-input", "value": "secret"]],
            ["op": "create", "id": 64, "kind": "view", "props": ["id": "dlg-tip", "popover": "hint"]],
            ["op": "create", "id": 65, "kind": "button", "props": ["id": "dlg-tip-btn", "tabIndex": "0"]],
            ["op": "create", "id": 67, "kind": "button", "props": ["id": "dlg-open-tip", "tabIndex": "0"]],
            ["op": "frame", "id": 60, "x": 0, "y": 0, "w": 300, "h": 200], ["op": "frame", "id": 61, "x": 0, "y": 0, "w": 120, "h": 80],
            ["op": "frame", "id": 62, "x": 0, "y": 0, "w": 120, "h": 40], ["op": "frame", "id": 63, "x": 8, "y": 8, "w": 100, "h": 24],
            ["op": "frame", "id": 64, "x": 0, "y": 0, "w": 120, "h": 40], ["op": "frame", "id": 65, "x": 8, "y": 8, "w": 80, "h": 24],
            ["op": "frame", "id": 67, "x": 10, "y": 10, "w": 80, "h": 24],
            ["op": "children", "id": 62, "ids": [63]], ["op": "children", "id": 61, "ids": [62]], ["op": "children", "id": 64, "ids": [65]],
            ["op": "children", "id": 60, "ids": [67, 61, 64]],
            ["op": "children", "id": 1, "ids": root + [60]],
        ]))
        let dlg = try XCTUnwrap(p.views[60]), dlgChild = try XCTUnwrap(p.views[62]), dlgTip = try XCTUnwrap(p.views[64])
        p.dialogCommand("showModal", "tab-dlg")
        p.menus.action("showPopover", ["dlg-panel"])
        p.menus.action("showPopover", ["dlg-tip", "dlg-open-tip"])
        p.menus.action("showPopover", ["dlg-child", "dlg-tip-btn"])
        XCTAssertTrue(p.menus.isOpen(dlgChild) && dlgChild.isHiddenOrHasHiddenAncestor)
        XCTAssertTrue(p.menus.presented(within: dlg).contains { $0 === dlgTip })
        XCTAssertFalse(p.menus.presented(within: dlg).contains { $0 === dlgChild })
        let modal = try XCTUnwrap(p.macModalAccessibilityChildren)
        XCTAssertTrue(modal.contains { $0 === dlgTip } && !modal.contains { $0 === dlgChild })
        let exposed = p.viewport.accessibilityChildren() ?? []
        XCTAssertFalse(exposed.contains { ($0 as? NSView).map { $0 === dlgChild || $0.isDescendant(of: dlgChild) } ?? false })
    }

    /// A popover whose own show hid its source is spared that hiding, but closes when the source leaves the page;
    /// once the source shows again, its hiding closes the popover as any other's does.
    func testAPopoverSparedItsSourcesHidingClosesWhenThatSourceLeaves() throws {
        let (p, _) = fixture(painted: true)
        defer { p.menus.reset() }
        let panel = try XCTUnwrap(p.views[3]), tip = try XCTUnwrap(p.views[6]), tipAuto = try XCTUnwrap(p.views[41])
        func spare() throws -> MenuHost.Entry {
            p.menus.action("showPopover", ["panel", "panel-btn"])
            p.menus.action("showPopover", ["tip", "save"])
            p.menus.action("showPopover", ["tip-auto", "inside-btn"])
            let entry = try XCTUnwrap(p.menus.entries.first { $0.popover === tipAuto })
            XCTAssertTrue(!p.menus.isOpen(panel) && p.menus.isOpen(tip) && entry.spared && entry.source == nil)
            p.apply(wireBatch([]))
            XCTAssertTrue(p.menus.isOpen(tipAuto), "its own show's hiding of its source is spared")
            return entry
        }
        _ = try spare()
        p.apply(wireBatch([["op": "children", "id": 3, "ids": [28, 38, 39, 46]]]))
        XCTAssertTrue(!p.menus.isOpen(tipAuto) && p.menus.isOpen(tip), "its source left the page")
        p.menus.reset()

        p.apply(wireBatch([["op": "children", "id": 3, "ids": [28, 4, 38, 39, 46]]]))
        let entry = try spare()
        p.apply(wireBatch([["op": "children", "id": 3, "ids": [28, 38, 39, 46]], ["op": "children", "id": 1, "ids": root + [4]]]))
        XCTAssertTrue(p.menus.isOpen(tipAuto) && !entry.spared, "its source shows again")
        p.apply(wireBatch([["op": "style", "id": 4, "style": ["display": "none"]]]))
        XCTAssertFalse(p.menus.isOpen(tipAuto), "its source hides")
    }

    /// A route header (90 inside nav 96/97) holding a toolbar menu button (91) targeting `bar-menu` (93).
    private func addToolbarMenu(to p: Presenter, window: NSWindow, mode: String = "auto") throws -> InvokerMenu {
        p.apply(wireBatch([
            ["op": "create", "id": 96, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "a"]],
            ["op": "create", "id": 97, "kind": "view", "props": ["navigationKey": "a"]],
            ["op": "create", "id": 90, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 98, "kind": "text", "props": ["text": "Title", "accessibilityRole": "heading", "accessibilityHeadingLevel": "1"]],
            ["op": "create", "id": 91, "kind": "button", "props": ["id": "bar-btn", "accessibilityLabel": "More", "popovertarget": "bar-menu"]],
            ["op": "create", "id": 92, "kind": "image", "props": ["symbolName": "ellipsis"]],
            ["op": "create", "id": 99, "kind": "view"],
            ["op": "create", "id": 93, "kind": "view", "props": ["id": "bar-menu", "popover": mode, "accessibilityRole": "menu"]],
            ["op": "create", "id": 94, "kind": "button", "props": ["popovertarget": "bar-menu", "popovertargetaction": "hide"], "handlers": ["press"]],
            ["op": "create", "id": 95, "kind": "text", "props": ["text": "Bar item"]],
            ["op": "frame", "id": 96, "x": 0, "y": 0, "w": 300, "h": 40], ["op": "frame", "id": 97, "x": 0, "y": 0, "w": 300, "h": 40],
            ["op": "frame", "id": 90, "x": 0, "y": 0, "w": 300, "h": 36], ["op": "frame", "id": 98, "x": 0, "y": 0, "w": 80, "h": 24],
            ["op": "frame", "id": 91, "x": 0, "y": 0, "w": 40, "h": 28], ["op": "frame", "id": 92, "x": 0, "y": 0, "w": 16, "h": 16],
            ["op": "frame", "id": 99, "x": 0, "y": 36, "w": 300, "h": 4], ["op": "frame", "id": 93, "x": 0, "y": 0, "w": 120, "h": 40],
            ["op": "frame", "id": 94, "x": 0, "y": 0, "w": 120, "h": 30], ["op": "frame", "id": 95, "x": 8, "y": 4, "w": 80, "h": 20],
            ["op": "children", "id": 91, "ids": [92]], ["op": "children", "id": 94, "ids": [95]], ["op": "children", "id": 93, "ids": [94]],
            ["op": "children", "id": 90, "ids": [98, 91]], ["op": "children", "id": 97, "ids": [90, 99]], ["op": "children", "id": 96, "ids": [97]],
            ["op": "children", "id": 1, "ids": root + [96, 93]],
        ]))
        XCTAssertTrue(p.toolbar.attach(to: window))
        let item = try XCTUnwrap(p.toolbar.items[91] as? NSMenuToolbarItem)
        return try XCTUnwrap(item.menu as? InvokerMenu)
    }

    /// Dismissing an NSPopover during handoff may blur a control whose handler closes the panel;
    /// `movePresentation` leaves the closed panel hidden instead of painting it back onto the window.
    func testABlurHandlerClosingAnNSPopoverDuringHandoffLeavesItClosed() throws {
        try XCTSkipIf(ExactEnv.agentMode, "the agent paints every popover (LLP 1021 D4)")
        let (p, _) = fixture(painted: false)
        defer {
            p.onBlur = nil
            for native in p.menus.windowed { native.popover.animates = false }
            p.menus.reset()
        }
        p.apply(wireBatch([
            ["op": "create", "id": 88, "kind": "button", "props": ["id": "panel-blur-btn", "tabindex": "0"], "handlers": ["blur"]],
            ["op": "frame", "id": 88, "x": 10, "y": 100, "w": 80, "h": 20],
            ["op": "children", "id": 3, "ids": [28, 4, 38, 39, 46, 88]],
        ]))
        let panel = try XCTUnwrap(p.views[3]), blurBtn = try XCTUnwrap(p.views[88]), tip = try XCTUnwrap(p.views[6])
        p.menus.action("showPopover", ["panel", "panel-btn"])
        let native = try XCTUnwrap(p.menus.windowed.first { $0.node === panel })
        native.popover.animates = false
        let panelWindow = try XCTUnwrap(native.window)
        XCTAssertTrue(panelWindow.makeFirstResponder(blurBtn))
        var blurred = false
        p.onBlur = { [weak p] id in
            guard id == 88 else { return }
            blurred = true
            p?.menus.action("hidePopover", ["panel"])
        }
        p.menus.action("showPopover", ["tip", "save"])
        XCTAssertTrue(blurred, "dismissing the NSPopover blurred its focused button")
        XCTAssertFalse(p.menus.isOpen(panel))
        XCTAssertTrue(panel.isHiddenOrHasHiddenAncestor && !(panel.superview is PopoverLayer), "closed panel must not be painted")
        XCTAssertTrue(p.menus.isOpen(tip))
    }

    /// Closing a tracked item menu or a popover NSAlert outside `MenuHost.close` closes its stack dependents
    /// instead of leaving them open and swallowing Escape.
    func testClosingATrackedItemMenuOrPopoverAlertClosesStackDependents() throws {
        let (p, w) = fixture(painted: false)
        defer { p.onPress = nil; p.alerts.reset(); p.menus.reset(); p.statusItems.reset() }
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }
        addStatusMenu(to: p)
        p.apply(wireBatch([
            ["op": "create", "id": 79, "kind": "view", "props": ["id": "status-child", "popover": "auto"]],
            ["op": "create", "id": 81, "kind": "text", "props": ["text": "Child"]],
            ["op": "frame", "id": 79, "x": 0, "y": 0, "w": 100, "h": 30], ["op": "frame", "id": 81, "x": 8, "y": 4, "w": 80, "h": 20],
            ["op": "children", "id": 79, "ids": [81]], ["op": "children", "id": 72, "ids": [73, 79]],
        ]))
        let statusMenu = try XCTUnwrap(p.views[72]), statusChild = try XCTUnwrap(p.views[79]), tip = try XCTUnwrap(p.views[6])
        let center = NotificationCenter.default
        func openStatusAndChild() throws -> InvokerMenu {
            statusMenu.props["popover"] = "auto"
            p.apply(wireBatch([["op": "style", "id": 70, "style": [:]]]))
            let menu = try XCTUnwrap(p.statusItems.items[70]?.menu as? InvokerMenu)
            p.menus.fill(menu)
            center.post(name: NSMenu.didBeginTrackingNotification, object: menu)
            p.menus.action("showPopover", ["status-child"])
            XCTAssertTrue(p.menus.isOpen(statusMenu) && p.menus.isOpen(statusChild))
            return menu
        }

        // 1. trackingEnded closes status-child; Escape reaches the page shortcut.
        let m1 = try openStatusAndChild()
        center.post(name: NSMenu.didEndTrackingNotification, object: m1)
        p.apply(wireBatch([]))
        XCTAssertTrue(!p.menus.isOpen(statusMenu) && !p.menus.isOpen(statusChild), "trackingEnded closes child")
        pressEscape(in: w, via: p)
        XCTAssertEqual(pressed, [14], "no invisible child swallows Escape")

        // 2. sync invalidation (hiding status-btn) closes status-child.
        let m2 = try openStatusAndChild()
        p.apply(wireBatch([["op": "style", "id": 70, "style": ["display": "none"]]]))
        XCTAssertTrue(!p.menus.isOpen(statusMenu) && !p.menus.isOpen(statusChild), "sync invalidation closes child")
        center.post(name: NSMenu.didEndTrackingNotification, object: m2)

        // 3. paintItemMenu invalidation (popover -> bogus under hint) closes status-child.
        let m3 = try openStatusAndChild()
        statusMenu.props["popover"] = "bogus"
        p.menus.action("showPopover", ["tip", "save"])
        XCTAssertTrue(!p.menus.isOpen(statusMenu) && !p.menus.isOpen(statusChild) && p.menus.isOpen(tip), "paintItemMenu invalidation closes child")
        center.post(name: NSMenu.didEndTrackingNotification, object: m3)
        p.menus.reset()

        // 4. fill while tracking (itemMenuClosed) closes status-child.
        let m4 = try openStatusAndChild()
        p.menus.fill(m4)
        XCTAssertTrue(p.menus.isOpen(statusMenu) && !p.menus.isOpen(statusChild), "re-fill closes old child")
        center.post(name: NSMenu.didEndTrackingNotification, object: m4)
        p.menus.reset()

        // 5. Popover NSAlert closing via AlertHost.ended (Cancel/Escape) or AlertHost.sync closes its auto child.
        addManualAlertAndDialog(to: p)
        p.apply(wireBatch([
            ["op": "create", "id": 110, "kind": "view", "props": ["id": "alert-child", "popover": "auto"]],
            ["op": "frame", "id": 110, "x": 0, "y": 0, "w": 100, "h": 30],
            ["op": "children", "id": 64, "ids": [65, 110]],
        ]))
        let alert = try XCTUnwrap(p.views[62]), alertChild = try XCTUnwrap(p.views[110])
        alert.props["popover"] = "auto"

        p.menus.action("showPopover", ["st-alert", "save"])
        p.menus.action("showPopover", ["alert-child"])
        XCTAssertTrue(p.alerts.shows(alert) && p.menus.isOpen(alertChild))
        XCTAssertTrue(p.alerts.key("Escape"))
        XCTAssertTrue(!p.alerts.shows(alert) && !p.menus.isOpen(alertChild), "AlertHost.ended closes child")

        p.menus.action("showPopover", ["st-alert", "save"])
        p.menus.action("showPopover", ["alert-child"])
        XCTAssertTrue(p.alerts.shows(alert) && p.menus.isOpen(alertChild))
        p.apply(wireBatch([["op": "style", "id": 5, "style": ["display": "none"]]]))
        XCTAssertTrue(!p.alerts.shows(alert) && !p.menus.isOpen(alertChild), "AlertHost.sync closes child")
    }

    /// Removing or toggling `position-try-fallbacks` on a painted menu, painted toolbar menu, painted alert,
    /// or fallback-painted panel beneath a hint or modal never promotes it to an NSPopover.
    func testPaintedMenusAlertsAndFallbackPanelsStayPaintedUnderHintsAndModals() throws {
        try XCTSkipIf(ExactEnv.agentMode, "the agent paints every popover (LLP 1021 D4)")
        let (p, w) = fixture(painted: false)
        defer {
            for native in p.menus.windowed { native.popover.animates = false }
            p.alerts.reset(); p.dialogs.reset(); p.menus.reset()
        }
        let panel = try XCTUnwrap(p.views[3]), tip = try XCTUnwrap(p.views[6]), menuPop = try XCTUnwrap(p.views[24])

        // 1. Panel opened painted with position-try-fallbacks stays painted when fallbacks clear under an open hint.
        p.apply(wireBatch([["op": "style", "id": 3, "style": ["position_try_fallbacks": "flip-block"]]]))
        p.menus.action("showPopover", ["panel", "panel-btn"])
        XCTAssertTrue(p.menus.isOpen(panel) && p.menus.windowed.isEmpty)
        p.menus.action("showPopover", ["tip", "save"])
        p.apply(wireBatch([["op": "style", "id": 3, "style": [:]]]))
        XCTAssertTrue(p.menus.windowed.isEmpty && panel.superview is PopoverLayer && p.menus.isOpen(tip), "fallback panel stays under hint")
        p.menus.reset()

        // 2. Painted NSMenu stays painted when fallbacks toggle.
        p.menus.action("showPopover", ["menu", "menu-btn"])
        let nsMenu = try XCTUnwrap(p.menus.entries.first { $0.popover === menuPop }?.menu)
        track(nsMenu) { p.menus.action("showPopover", ["tip", "save"]) }
        p.apply(wireBatch([["op": "style", "id": 24, "style": ["position_try_fallbacks": "flip-block"]]]))
        p.apply(wireBatch([["op": "style", "id": 24, "style": [:]]]))
        XCTAssertTrue(p.menus.windowed.isEmpty && menuPop.superview is PopoverLayer, "painted menu never promotes to NSPopover")
        p.menus.reset()

        // 3. Painted toolbar itemMenu stays painted when fallbacks toggle.
        let barMenu = try addToolbarMenu(to: p, window: w)
        let barPop = try XCTUnwrap(p.views[93])
        p.menus.fill(barMenu)
        NotificationCenter.default.post(name: NSMenu.didBeginTrackingNotification, object: barMenu)
        p.menus.action("showPopover", ["tip", "save"])
        NotificationCenter.default.post(name: NSMenu.didEndTrackingNotification, object: barMenu)
        XCTAssertTrue(p.menus.isOpen(barPop) && barPop.superview is PopoverLayer)
        p.apply(wireBatch([["op": "style", "id": 93, "style": ["position_try_fallbacks": "flip-block"]]]))
        p.apply(wireBatch([["op": "style", "id": 93, "style": [:]]]))
        XCTAssertTrue(p.menus.windowed.isEmpty && barPop.superview is PopoverLayer, "painted toolbar menu never promotes")
        p.menus.reset()

        // 4. Painted alert (under a hint, and a manual one beneath a modal) stays painted when fallbacks toggle.
        addManualAlertAndDialog(to: p)
        let alert = try XCTUnwrap(p.views[62])
        alert.props["popover"] = "auto"
        p.menus.action("showPopover", ["st-alert", "save"])
        p.menus.action("showPopover", ["tip", "save"])
        p.apply(wireBatch([["op": "style", "id": 62, "style": ["position_try_fallbacks": "flip-block"]]]))
        p.apply(wireBatch([["op": "style", "id": 62, "style": [:]]]))
        XCTAssertTrue(p.menus.windowed.isEmpty && alert.superview is PopoverLayer, "painted alert under hint never promotes")
        p.menus.reset()

        alert.props["popover"] = "manual"
        p.menus.action("showPopover", ["st-alert", "save"])
        p.dialogCommand("showModal", "unrelated-dlg")
        p.apply(wireBatch([["op": "style", "id": 62, "style": ["position_try_fallbacks": "flip-block"]]]))
        p.apply(wireBatch([["op": "style", "id": 62, "style": [:]]]))
        XCTAssertTrue(p.menus.windowed.isEmpty && alert.superview is PopoverLayer, "manual alert beneath modal never promotes")
    }

    /// `paintMenu` and `paintItemMenu` lay out and refresh themselves, so a painted menu is never stranded at
    /// `.zero` frame if the hint's show aborts before `finishPainted`.
    func testPaintedMenusLayOutAndRefreshWhenTheHintAbortsBeforeFinishing() throws {
        try XCTSkipIf(ExactEnv.agentMode, "the agent paints every menu (LLP 1021 D4)")
        let (p, w) = fixture(painted: false)
        defer { p.onChange = nil; p.alerts.reset(); p.menus.reset() }
        let barMenu = try addToolbarMenu(to: p, window: w)
        p.apply(wireBatch([
            ["op": "create", "id": 100, "kind": "view", "props": ["id": "st-prompt", "popover": "manual", "accessibilityRole": "alertdialog", "accessibilityLabel": "Rename"]],
            ["op": "create", "id": 101, "kind": "input", "handlers": ["change"], "props": ["value": "Untitled", "placeholder": "Name"]],
            ["op": "create", "id": 102, "kind": "button", "props": ["popovertarget": "st-prompt", "popovertargetaction": "hide"], "handlers": ["press"]],
            ["op": "create", "id": 103, "kind": "text", "props": ["text": "Save"]],
            ["op": "create", "id": 104, "kind": "button", "props": ["popovertarget": "st-prompt", "popovertargetaction": "hide"]],
            ["op": "create", "id": 105, "kind": "text", "props": ["text": "Cancel"]],
            ["op": "frame", "id": 100, "x": 0, "y": 0, "w": 200, "h": 100], ["op": "frame", "id": 101, "x": 8, "y": 8, "w": 160, "h": 24],
            ["op": "frame", "id": 102, "x": 8, "y": 40, "w": 80, "h": 28], ["op": "frame", "id": 103, "x": 0, "y": 0, "w": 60, "h": 18],
            ["op": "frame", "id": 104, "x": 96, "y": 40, "w": 80, "h": 28], ["op": "frame", "id": 105, "x": 0, "y": 0, "w": 60, "h": 18],
            ["op": "children", "id": 102, "ids": [103]], ["op": "children", "id": 104, "ids": [105]], ["op": "children", "id": 100, "ids": [101, 102, 104]],
            ["op": "children", "id": 1, "ids": root + [96, 93, 100]],
        ]))
        let menuPop = try XCTUnwrap(p.views[24]), barPop = try XCTUnwrap(p.views[93]), tip = try XCTUnwrap(p.views[6])
        let field = try XCTUnwrap(p.views[101])
        var aborted = false
        func armAbortingPrompt(_ text: String) {
            aborted = false
            p.apply(wireBatch([["op": "style", "id": 6, "style": [:]]]))
            p.menus.action("showPopover", ["st-prompt", "save"])
            XCTAssertEqual(p.alerts.type(field, text), text)
            p.onChange = { [weak p] _, _ in
                aborted = true
                p?.menus.action("hidePopover", ["st-prompt"])
                p?.apply(wireBatch([["op": "style", "id": 6, "style": ["display": "none"]]]))
            }
        }

        // 1. paintMenu
        armAbortingPrompt("Abort1")
        p.menus.action("showPopover", ["menu", "menu-btn"])
        let nsMenu = try XCTUnwrap(p.menus.entries.first { $0.popover === menuPop }?.menu)
        track(nsMenu) { p.menus.action("showPopover", ["tip", "save"]) }
        XCTAssertTrue(aborted && !p.menus.isOpen(tip) && p.menus.isOpen(menuPop))
        let menuEntry = try XCTUnwrap(p.menus.entries.first { $0.popover === menuPop })
        XCTAssertEqual(menuEntry.layer.frame, p.viewport.bounds, "paintMenu laid out its layer")
        click(menuPop, in: w, via: p)
        XCTAssertTrue(p.menus.isOpen(menuPop), "clicking inside laid-out painted menu keeps it open")
        p.menus.reset()
        waitFor("the prompt's sheet to leave") { w.attachedSheet == nil }

        // 2. paintItemMenu
        armAbortingPrompt("Abort2")
        p.menus.fill(barMenu)
        NotificationCenter.default.post(name: NSMenu.didBeginTrackingNotification, object: barMenu)
        p.menus.action("showPopover", ["tip", "save"])
        NotificationCenter.default.post(name: NSMenu.didEndTrackingNotification, object: barMenu)
        XCTAssertTrue(aborted && !p.menus.isOpen(tip) && p.menus.isOpen(barPop))
        let barEntry = try XCTUnwrap(p.menus.entries.first { $0.popover === barPop })
        XCTAssertEqual(barEntry.layer.frame, p.viewport.bounds, "paintItemMenu laid out its layer")
        click(barPop, in: w, via: p)
        XCTAssertTrue(p.menus.isOpen(barPop), "clicking inside laid-out painted toolbar menu keeps it open")
    }

    /// An `auto` popover NSAlert opened from inside an NSPopover blocks light-dismiss clicks in the NSPopover's
    /// window (LLP 1115.000 D13.4) and takes the first Escape before closing the NSPopover.
    func testAlertOpenedFromNSPopoverBlocksOutsideClicksAndTakesFirstEscape() throws {
        try XCTSkipIf(ExactEnv.agentMode, "the agent paints every popover (LLP 1021 D4)")
        let (p, _) = fixture(painted: false)
        defer {
            p.onPress = nil
            for native in p.menus.windowed { native.popover.animates = false }
            p.alerts.reset(); p.menus.reset()
        }
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }
        addManualAlertAndDialog(to: p)
        let panel = try XCTUnwrap(p.views[3]), inside = try XCTUnwrap(p.views[4]), alert = try XCTUnwrap(p.views[62])
        alert.props["popover"] = "auto"
        p.menus.action("showPopover", ["panel", "panel-btn"])
        let native = try XCTUnwrap(p.menus.windowed.first { $0.node === panel })
        native.popover.animates = false
        let panelWindow = try XCTUnwrap(native.window)
        p.menus.action("showPopover", ["st-alert", "inside-btn"])
        XCTAssertTrue(p.alerts.shows(alert) && p.menus.isOpen(panel))

        click(inside, in: panelWindow, via: p)
        XCTAssertTrue(p.alerts.shows(alert) && p.menus.isOpen(panel), "clicking NSPopover window must not dismiss NSAlert")

        pressEscape(in: panelWindow, via: p)
        XCTAssertTrue(!p.alerts.shows(alert) && p.menus.isOpen(panel) && pressed.isEmpty, "first Escape closes only the alert")
        pressEscape(in: panelWindow, via: p)
        XCTAssertTrue(!p.menus.isOpen(panel) && pressed.isEmpty, "second Escape closes the NSPopover")
    }

    /// An accessibility `menuNeedsUpdate` without tracking leaves an open manual popover open; `fill` declines
    /// tracking when `prepareShow` fails; and a spared item menu validates its invoker through `invokerHolds`.
    func testItemMenuAccessibilityReadDeclineOnRefusalAndSparedLifecycle() throws {
        let (p, w) = fixture(painted: true)
        defer { p.onBlur = nil; p.menus.reset(); p.statusItems.reset() }
        addStatusMenu(to: p)
        let statusMenu = try XCTUnwrap(p.views[72]), statusBtn = try XCTUnwrap(p.views[70])
        let menu = try XCTUnwrap(p.statusItems.items[70]?.menu as? InvokerMenu)
        let center = NotificationCenter.default

        // 1. Accessibility read (`menuNeedsUpdate` without tracking) must not close an open manual popover.
        statusMenu.props["popover"] = "manual"
        p.menus.action("showPopover", ["status-menu"])
        XCTAssertTrue(p.menus.isOpen(statusMenu))
        p.menus.menuNeedsUpdate(menu)
        waitForMainQueue()
        XCTAssertTrue(p.menus.isOpen(statusMenu), "untracked menuNeedsUpdate must not toggle popover closed")
        p.menus.reset()

        // 2. `fill` cancels/declines tracking when `prepareShow` or its post-check refuses the menu.
        statusMenu.props["popover"] = "auto"
        p.apply(wireBatch([
            ["op": "create", "id": 88, "kind": "button", "props": ["id": "tip-blur-btn", "tabindex": "0"], "handlers": ["blur"]],
            ["op": "frame", "id": 88, "x": 96, "y": 24, "w": 40, "h": 20],
            ["op": "children", "id": 6, "ids": [7, 15, 41, 49, 88]],
        ]))
        let tipBlur = try XCTUnwrap(p.views[88])
        for trackingFirst in [false, true] {
            statusMenu.props["popover"] = "auto"
            p.menus.action("showPopover", ["tip", "save"])
            XCTAssertTrue(w.makeFirstResponder(tipBlur))
            p.onBlur = { id in
                guard id == 88 else { return }
                statusMenu.props["popover"] = "hint"
            }
            if trackingFirst { center.post(name: NSMenu.didBeginTrackingNotification, object: menu) }
            p.menus.fill(menu)
            XCTAssertTrue(menu.items.isEmpty && menu.shows == nil && !p.menus.isOpen(statusMenu), "trackingFirst=\(trackingFirst)")
            if !trackingFirst {
                XCTAssertTrue(menu.declined, "untracked fill marks menu declined on prepareShow refusal")
                center.post(name: NSMenu.didBeginTrackingNotification, object: menu)
                XCTAssertFalse(menu.declined)
            }
            center.post(name: NSMenu.didEndTrackingNotification, object: menu)
            p.onBlur = nil
            p.menus.reset()
        }

        // 3. Spared status menu validates its button through `invokerHolds` (routeInert and re-show/re-hide).
        statusMenu.props["popover"] = "auto"
        func openSparedStatusMenu() throws -> InvokerMenu {
            p.apply(wireBatch([
                ["op": "style", "id": 70, "style": [:]],
                ["op": "children", "id": 1, "ids": root],
                ["op": "children", "id": 3, "ids": [28, 4, 38, 39, 46, 70]],
                ["op": "children", "id": 6, "ids": [7, 15, 41, 49, 72]],
            ]))
            p.menus.action("showPopover", ["panel", "panel-btn"])
            p.apply(wireBatch([]))
            let placed = try XCTUnwrap(p.statusItems.items[70]?.menu as? InvokerMenu)
            p.menus.action("showPopover", ["tip", "save"])
            p.menus.fill(placed)
            center.post(name: NSMenu.didBeginTrackingNotification, object: placed)
            XCTAssertTrue(!p.menus.isOpen(try XCTUnwrap(p.views[3])) && p.menus.isOpen(statusMenu) && placed.spared)
            return placed
        }
        let s1 = try openSparedStatusMenu()
        statusBtn.routeInert = true
        p.apply(wireBatch([]))
        XCTAssertFalse(p.menus.isOpen(statusMenu), "routeInert closes spared itemMenu")
        statusBtn.routeInert = false
        center.post(name: NSMenu.didEndTrackingNotification, object: s1)
        p.menus.reset()

        let s2 = try openSparedStatusMenu()
        p.apply(wireBatch([
            ["op": "children", "id": 3, "ids": [28, 4, 38, 39, 46]],
            ["op": "children", "id": 1, "ids": root + [70]],
        ]))
        XCTAssertTrue(p.menus.isOpen(statusMenu) && !s2.spared, "re-showing button clears spared")
        p.apply(wireBatch([["op": "style", "id": 70, "style": ["display": "none"]]]))
        XCTAssertFalse(p.menus.isOpen(statusMenu), "re-hiding button closes itemMenu")
        center.post(name: NSMenu.didEndTrackingNotification, object: s2)
    }

    /// A blur handler hiding an unrelated page button does not spare a new hint, and a painted manual menu stays
    /// out of the auto stack so hiding an independent auto panel leaves it and a hint open.
    func testUnrelatedSourceBlurDoesNotSpareAndHidingAutoPanelLeavesPaintedManualMenuOpen() throws {
        let (p, w) = fixture(painted: true)
        defer { p.onBlur = nil; p.menus.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 88, "kind": "button", "props": ["id": "tip-blur-btn", "tabindex": "0"], "handlers": ["blur"]],
            ["op": "frame", "id": 88, "x": 96, "y": 24, "w": 40, "h": 20],
            ["op": "children", "id": 6, "ids": [7, 15, 41, 49, 88]],
        ]))
        let tip = try XCTUnwrap(p.views[6]), tip2 = try XCTUnwrap(p.views[8]), tipBlur = try XCTUnwrap(p.views[88])
        p.menus.action("showPopover", ["tip", "save"])
        XCTAssertTrue(w.makeFirstResponder(tipBlur))
        p.onBlur = { [weak p] id in
            guard id == 88 else { return }
            p?.apply(wireBatch([["op": "style", "id": 5, "style": ["display": "none"]]]))
        }
        p.menus.action("showPopover", ["tip2", "save"])
        p.apply(wireBatch([]))
        XCTAssertTrue(!p.menus.isOpen(tip) && !p.menus.isOpen(tip2), "unrelated button hidden by blur is not spared")
        p.onBlur = nil
        p.menus.reset()

        guard !ExactEnv.agentMode else { return }
        let (p2, w2) = fixture(painted: false)
        defer {
            for native in p2.menus.windowed { native.popover.animates = false }
            p2.menus.reset()
        }
        let panel = try XCTUnwrap(p2.views[3]), panel2 = try XCTUnwrap(p2.views[10])
        let menuPop = try XCTUnwrap(p2.views[24]), tipA = try XCTUnwrap(p2.views[6])
        menuPop.props["popover"] = "manual"
        p2.apply(wireBatch([["op": "style", "id": 3, "style": ["position_try_fallbacks": "flip-block"]]]))
        p2.menus.action("showPopover", ["panel", "panel-btn"])
        p2.menus.action("showPopover", ["menu", "menu-btn"])
        let nsMenu = try XCTUnwrap(p2.menus.entries.first { $0.popover === menuPop }?.menu)
        track(nsMenu) { p2.menus.action("showPopover", ["tip", "save"]) }
        XCTAssertTrue(p2.menus.isOpen(panel) && p2.menus.isOpen(menuPop) && p2.menus.isOpen(tipA))

        p2.menus.action("hidePopover", ["panel"])
        XCTAssertTrue(!p2.menus.isOpen(panel) && p2.menus.isOpen(menuPop) && p2.menus.isOpen(tipA),
                      "hiding an independent auto panel leaves painted manual menu and hint open")
        p2.menus.action("showPopover", ["panel2", "save"])
        XCTAssertTrue(p2.menus.isOpen(panel2) && p2.menus.isOpen(menuPop) && !p2.menus.isOpen(tipA),
                      "showing another auto panel leaves painted manual menu open")
        click(menuPop, in: w2, via: p2)
        XCTAssertTrue(!p2.menus.isOpen(panel2) && p2.menus.isOpen(menuPop),
                      "clicking inside painted manual menu keeps it open")
        click(try XCTUnwrap(p2.views[27]), in: w2, via: p2)
        XCTAssertFalse(p2.menus.isOpen(menuPop), "clicking outside closes painted manual menu")

        // The same for a manual toolbar menu handed off through `paintItemMenu`.
        let barMenu = try addToolbarMenu(to: p2, window: w2, mode: "manual")
        let barPop = try XCTUnwrap(p2.views[93])
        p2.menus.action("showPopover", ["panel", "panel-btn"])
        p2.menus.fill(barMenu)
        NotificationCenter.default.post(name: NSMenu.didBeginTrackingNotification, object: barMenu)
        p2.menus.action("showPopover", ["tip", "save"])
        NotificationCenter.default.post(name: NSMenu.didEndTrackingNotification, object: barMenu)
        let barEntry = try XCTUnwrap(p2.menus.entries.first { $0.popover === barPop })
        XCTAssertTrue(barEntry.stack == nil && barEntry.platformDismisses && p2.menus.isOpen(panel) && p2.menus.isOpen(tipA))
        p2.menus.action("hidePopover", ["panel"])
        XCTAssertTrue(!p2.menus.isOpen(panel) && p2.menus.isOpen(barPop) && p2.menus.isOpen(tipA),
                      "hiding an independent auto panel leaves painted manual toolbar menu and hint open")
        pressEscape(in: w2, via: p2)
        XCTAssertTrue(!p2.menus.isOpen(tipA) && p2.menus.isOpen(barPop))
        pressEscape(in: w2, via: p2)
        XCTAssertFalse(p2.menus.isOpen(barPop), "Escape closes painted manual toolbar menu")
    }

    /// `prepareShow` revalidates and replans after every close so a blur handler that opens the target does not
    /// let a stale close plan close its ancestor, and a source hidden before its enclosing popover closes (either
    /// in `fill`'s `onPress` or in an earlier close's blur handler) is neither closed over nor falsely spared.
    func testPrepareShowRevalidatesAfterEachCloseAndRefusesHiddenSourceInFill() throws {
        let (p, w) = fixture(painted: true)
        defer { p.onBlur = nil; p.onPress = nil; p.menus.reset(); p.statusItems.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 88, "kind": "button", "props": ["id": "tip-blur-btn", "tabindex": "0"], "handlers": ["blur"]],
            ["op": "frame", "id": 88, "x": 96, "y": 24, "w": 40, "h": 20],
            ["op": "children", "id": 6, "ids": [7, 15, 41, 49, 88]],
        ]))
        let panel = try XCTUnwrap(p.views[3]), tip = try XCTUnwrap(p.views[6])
        let panel2 = try XCTUnwrap(p.views[10]), tipBlur = try XCTUnwrap(p.views[88])

        // 1. A2: panel (auto) + independent tip (hint) open; requesting panel2 closes tip whose blur handler
        // opens panel2 from inside panel. The outer show must not close panel using its stale close plan.
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.menus.action("showPopover", ["tip", "save"])
        XCTAssertTrue(w.makeFirstResponder(tipBlur))
        p.onBlur = { [weak p] id in
            guard id == 88 else { return }
            p?.menus.action("showPopover", ["panel2", "inside-btn"])
        }
        p.menus.action("showPopover", ["panel2"])
        p.apply(wireBatch([]))
        XCTAssertTrue(!p.menus.isOpen(tip) && p.menus.isOpen(panel) && p.menus.isOpen(panel2),
                      "revalidating after closing tip keeps panel and panel2 open")
        p.onBlur = nil
        p.menus.reset()

        // 2. B4a: a status button whose `press` handler hides or disconnects it during `fill` must not close
        // unrelated open popovers before refusing the menu.
        addStatusMenu(to: p)
        let statusBtn = try XCTUnwrap(p.views[70]), statusMenu = try XCTUnwrap(p.views[72])
        statusBtn.handlers.insert("press")
        let menu = try XCTUnwrap(p.statusItems.items[70]?.menu as? InvokerMenu)
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.menus.action("showPopover", ["tip", "save"])
        p.onPress = { [weak p] id in
            guard id == 70 else { return }
            p?.apply(wireBatch([["op": "style", "id": 70, "style": ["display": "none"]]]))
        }
        p.menus.fill(menu)
        XCTAssertTrue(menu.items.isEmpty && menu.declined && !p.menus.isOpen(statusMenu))
        XCTAssertTrue(p.menus.isOpen(panel) && p.menus.isOpen(tip), "hiding status button in onPress must not close open popovers")
        p.onPress = nil
        p.menus.reset()

        // 3. B4b: a status button inside an open panel whose `press` handler hides it during `fill` must not close
        // panel or falsely spare the status menu.
        p.apply(wireBatch([
            ["op": "style", "id": 70, "style": [:]],
            ["op": "children", "id": 1, "ids": root],
            ["op": "children", "id": 3, "ids": [28, 4, 38, 39, 46, 70]],
            ["op": "children", "id": 6, "ids": [7, 15, 41, 49, 88, 72]],
        ]))
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.apply(wireBatch([]))
        let placed = try XCTUnwrap(p.statusItems.items[70]?.menu as? InvokerMenu)
        p.menus.action("showPopover", ["tip", "save"])
        p.onPress = { [weak p] id in
            guard id == 70 else { return }
            p?.apply(wireBatch([["op": "style", "id": 70, "style": ["display": "none"]]]))
        }
        p.menus.fill(placed)
        XCTAssertTrue(placed.items.isEmpty && !placed.spared && p.menus.isOpen(panel) && p.menus.isOpen(tip),
                      "hiding in-panel status button in onPress must not close panel or spare menu")
        p.onPress = nil
        p.menus.reset()

        // 4. B4c: a blur handler from an earlier close (`child-auto`) hiding a source (`inside-btn`) inside `panel`
        // before `panel` closes must neither close `panel` nor falsely spare `tip-child`.
        p.apply(wireBatch([
            ["op": "create", "id": 90, "kind": "button", "props": ["id": "other-blur-btn", "tabindex": "0"], "handlers": ["blur"]],
            ["op": "frame", "id": 90, "x": 8, "y": 4, "w": 40, "h": 20],
            ["op": "children", "id": 39, "ids": [40, 90]],
            ["op": "children", "id": 3, "ids": [28, 4, 38, 39, 46]],
            ["op": "children", "id": 6, "ids": [7, 15, 41, 49]],
            ["op": "style", "id": 4, "style": [:]],
        ]))
        let childAuto = try XCTUnwrap(p.views[39]), tipChild = try XCTUnwrap(p.views[49]), otherBlur = try XCTUnwrap(p.views[90])
        p.menus.action("showPopover", ["panel", "panel-btn"])
        p.menus.action("showPopover", ["child-auto"])
        p.menus.action("showPopover", ["tip", "save"])
        XCTAssertTrue(p.menus.isOpen(panel) && p.menus.isOpen(childAuto) && p.menus.isOpen(tip))
        XCTAssertTrue(w.makeFirstResponder(otherBlur))
        p.onBlur = { [weak p] id in
            guard id == 90 else { return }
            p?.apply(wireBatch([["op": "style", "id": 4, "style": ["display": "none"]]]))
        }
        p.menus.action("showPopover", ["tip-child", "inside-btn"])
        p.apply(wireBatch([]))
        XCTAssertTrue(!p.menus.isOpen(childAuto) && p.menus.isOpen(panel) && p.menus.isOpen(tip) && !p.menus.isOpen(tipChild),
                      "blur hiding inside-btn before panel closes must neither close panel nor spare tip-child")
    }

    /// A `manual` popover alert's Escape routes to its Cancel button before an ancestor `NSPopover` when presented
    /// as `NSAlert`, and stays bound at its opening rank after `paintAlert` paints it beneath a hint.
    func testManualAlertEscapeFromParentNSPopoverAndAfterPaintingUnderHint() throws {
        try XCTSkipIf(ExactEnv.agentMode, "the agent paints every popover (LLP 1021 D4)")
        let (p, w) = fixture(painted: false)
        defer {
            p.onPress = nil
            for native in p.menus.windowed { native.popover.animates = false }
            p.alerts.reset(); p.menus.reset()
        }
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }
        addManualAlertAndDialog(to: p)
        let panel = try XCTUnwrap(p.views[3]), alert = try XCTUnwrap(p.views[62])
        let cancelBtn = try XCTUnwrap(p.views[66]), tip = try XCTUnwrap(p.views[6]), outside = try XCTUnwrap(p.views[27])

        // 1. A3: manual popover alert opened from inside an auto NSPopover takes Escape in the NSPopover's window
        // before the parent NSPopover closes.
        p.menus.action("showPopover", ["panel", "panel-btn"])
        let native = try XCTUnwrap(p.menus.windowed.first { $0.node === panel })
        native.popover.animates = false
        let panelWindow = try XCTUnwrap(native.window)
        p.menus.action("showPopover", ["st-alert", "inside-btn"])
        XCTAssertTrue(p.alerts.shows(alert) && p.menus.isOpen(panel))
        pressEscape(in: panelWindow, via: p)
        p.apply(wireBatch([]))
        XCTAssertTrue(!p.alerts.shows(alert) && p.menus.isOpen(panel) && pressed.isEmpty,
                      "first Escape in parent NSPopover closes manual alert, keeping panel open")
        pressEscape(in: panelWindow, via: p)
        XCTAssertTrue(!p.menus.isOpen(panel) && pressed.isEmpty, "second Escape closes parent NSPopover")
        p.menus.reset()

        // 2. A5: manual popover alert painted under a hint keeps its Cancel Escape binding at its opening rank,
        // still ignores outside clicks, and drops Escape if popover becomes bogus or Cancel disables.
        p.menus.action("showPopover", ["st-alert", "save"])
        p.menus.action("showPopover", ["tip", "save"])
        XCTAssertTrue(!p.alerts.shows(alert) && p.menus.isOpen(alert) && p.menus.isOpen(tip))
        click(outside, in: w, via: p)
        XCTAssertTrue(!p.menus.isOpen(tip) && p.menus.isOpen(alert), "outside click closes hint and leaves painted manual alert open")
        p.menus.action("showPopover", ["tip", "save"])
        pressEscape(in: w, via: p)
        XCTAssertTrue(!p.menus.isOpen(tip) && p.menus.isOpen(alert) && pressed.isEmpty, "first Escape closes hint")
        pressEscape(in: w, via: p)
        XCTAssertTrue(!p.menus.isOpen(alert) && pressed.isEmpty, "second Escape closes painted manual alert before page shortcut")
        pressEscape(in: w, via: p)
        XCTAssertEqual(pressed, [14], "third Escape reaches page shortcut")
        pressed.removeAll()

        // Mutating popover to "bogus" or disabling Cancel drops the Escape binding on the painted manual alert.
        p.menus.action("showPopover", ["st-alert", "save"])
        p.menus.action("showPopover", ["tip", "save"])
        alert.props["popover"] = "bogus"
        pressEscape(in: w, via: p)
        XCTAssertTrue(!p.menus.isOpen(tip) && p.menus.isOpen(alert) && pressed.isEmpty)
        pressEscape(in: w, via: p)
        XCTAssertTrue(p.menus.isOpen(alert) && pressed == [14], "bogus painted alert passes Escape to page shortcut")
        pressed.removeAll()
        alert.props["popover"] = "manual"
        cancelBtn.props["disabled"] = "true"
        pressEscape(in: w, via: p)
        XCTAssertTrue(p.menus.isOpen(alert) && pressed == [14], "disabled Cancel drops Escape binding")
        cancelBtn.props.removeValue(forKey: "disabled")
        pressEscape(in: w, via: p)
        XCTAssertFalse(p.menus.isOpen(alert), "re-enabled Cancel restores Escape binding")
    }

    /// Selecting a row of a spared status menu dispatches its press while retaining target/route/connection checks,
    /// and a driver `agentClick` on a status button forwards retargeted commands and open-popover toggles once.
    func testSparedStatusMenuPickAndAgentClickForwarding() throws {
        let (p, _) = fixture(painted: true)
        defer { p.onPress = nil; p.dialogs.reset(); p.menus.reset(); p.statusItems.reset() }
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }
        addStatusMenu(to: p)
        addManualAlertAndDialog(to: p)
        let statusBtn = try XCTUnwrap(p.views[70]), statusMenu = try XCTUnwrap(p.views[72])
        let dlg = try XCTUnwrap(p.views[68])
        let center = NotificationCenter.default

        func openSparedStatusMenu() throws -> InvokerMenu {
            statusBtn.props["popovertarget"] = "status-menu"
            statusBtn.routeInert = false
            p.apply(wireBatch([
                ["op": "style", "id": 70, "style": [:]],
                ["op": "children", "id": 1, "ids": root + [62, 68]],
                ["op": "children", "id": 3, "ids": [28, 4, 38, 39, 46, 70]],
                ["op": "children", "id": 6, "ids": [7, 15, 41, 49, 72]],
            ]))
            p.menus.action("showPopover", ["panel", "panel-btn"])
            p.apply(wireBatch([]))
            let placed = try XCTUnwrap(p.statusItems.items[70]?.menu as? InvokerMenu)
            p.menus.action("showPopover", ["tip", "save"])
            p.menus.fill(placed)
            center.post(name: NSMenu.didBeginTrackingNotification, object: placed)
            XCTAssertTrue(p.menus.isOpen(statusMenu) && placed.spared)
            return placed
        }

        // 1. A4: picking an enabled row in a spared status menu dispatches its press.
        let m1 = try openSparedStatusMenu()
        XCTAssertEqual(m1.items.first?.isEnabled, true)
        m1.performActionForItem(at: 0)
        center.post(name: NSMenu.didEndTrackingNotification, object: m1)
        waitForMainQueue()
        XCTAssertEqual(pressed, [73], "picking a row in a spared status menu presses the row")
        pressed.removeAll()
        p.menus.reset()

        // Invalidating target or route before the deferred pick runs cancels it.
        let m2 = try openSparedStatusMenu()
        m2.performActionForItem(at: 0)
        statusBtn.props.removeValue(forKey: "popovertarget")
        center.post(name: NSMenu.didEndTrackingNotification, object: m2)
        waitForMainQueue()
        XCTAssertEqual(pressed, [], "retargeting status button cancels spared pick")
        p.menus.reset()

        let m3 = try openSparedStatusMenu()
        m3.performActionForItem(at: 0)
        statusBtn.routeInert = true
        center.post(name: NSMenu.didEndTrackingNotification, object: m3)
        waitForMainQueue()
        XCTAssertEqual(pressed, [], "inactive route cancels spared pick")
        statusBtn.routeInert = false
        p.menus.reset()

        // 2. A6/B3: agentClick forwards retargeted show-modal command once and leaves agentMenu nil.
        statusBtn.props["popovertarget"] = "status-menu"
        statusBtn.handlers.insert("press")
        p.apply(wireBatch([
            ["op": "children", "id": 3, "ids": [28, 4, 38, 39, 46]],
            ["op": "children", "id": 6, "ids": [7, 15, 41, 49]],
            ["op": "children", "id": 1, "ids": root + [62, 68, 70, 72]],
        ]))
        p.onPress = { id in
            guard id == 70 else { return }
            statusBtn.props.removeValue(forKey: "popovertarget")
            statusBtn.props["commandfor"] = "unrelated-dlg"
            statusBtn.props["command"] = "show-modal"
        }
        let reply = try XCTUnwrap(p.statusItems.agentClick(statusBtn))
        XCTAssertEqual(reply["menu"] as? [String], [])
        waitForMainQueue()
        XCTAssertTrue(p.dialogs.owns(dlg), "agentClick forwards retargeted show-modal command")
        XCTAssertNil(p.statusItems.agentChoose(try XCTUnwrap(p.views[73])), "agentMenu cleared on empty fill")
        p.dialogs.reset()
        p.onPress = nil

        // agentClick on a status button whose manual menu popover is already open painted toggles it closed.
        statusBtn.props.removeValue(forKey: "commandfor")
        statusBtn.props.removeValue(forKey: "command")
        statusBtn.props["popovertarget"] = "status-menu"
        statusMenu.props["popover"] = "manual"
        p.apply(wireBatch([]))
        p.menus.action("showPopover", ["status-menu"])
        XCTAssertTrue(p.menus.isOpen(statusMenu))
        _ = p.statusItems.agentClick(statusBtn)
        waitForMainQueue()
        XCTAssertFalse(p.menus.isOpen(statusMenu), "agentClick toggles already-open painted status menu closed")
    }

    /// Unsheeting a popover `NSAlert` keeps an open `auto` `NSPopover` `.applicationDefined` until the sheet
    /// finishes leaving (both under a hint inside the `NSPopover` and before `showModal`), and moving an `NSPopover`
    /// to painted relocates source-less painted popovers authored inside it into the live window.
    func testUnsheetPreservesNSPopoverAndMovedNSPopoverRelocatesPaintedChildren() throws {
        try XCTSkipIf(ExactEnv.agentMode, "the agent paints every popover (LLP 1021 D4)")
        let (p, w) = fixture(painted: false)
        defer {
            p.onChange = nil
            for native in p.menus.windowed { native.popover.animates = false }
            p.alerts.reset(); p.dialogs.reset(); p.menus.reset()
        }
        addManualAlertAndDialog(to: p)
        let panel = try XCTUnwrap(p.views[3]), tip = try XCTUnwrap(p.views[6])
        let tipChild = try XCTUnwrap(p.views[49])

        // 1. B1a: panel (auto NSPopover) + popover NSAlert (prompt) on viewport.window + hint from inside panel.
        // During unsheet (between `unpresent` and `endSheet`, observed in `endPrompt`'s `onChange`), panel must stay
        // `.applicationDefined`; once the sheet leaves, panel stays open and native and returns to `.transient`.
        p.apply(wireBatch([
            ["op": "create", "id": 115, "kind": "view", "props": ["id": "st-prompt", "popover": "manual", "accessibilityRole": "alertdialog", "accessibilityLabel": "Rename"]],
            ["op": "create", "id": 116, "kind": "input", "handlers": ["change"], "props": ["value": "Untitled", "placeholder": "Name"]],
            ["op": "create", "id": 117, "kind": "button", "props": ["popovertarget": "st-prompt", "popovertargetaction": "hide"], "handlers": ["press"]],
            ["op": "create", "id": 118, "kind": "text", "props": ["text": "Save"]],
            ["op": "create", "id": 119, "kind": "button", "props": ["popovertarget": "st-prompt", "popovertargetaction": "hide"]],
            ["op": "create", "id": 122, "kind": "text", "props": ["text": "Cancel"]],
            ["op": "frame", "id": 115, "x": 0, "y": 0, "w": 200, "h": 100], ["op": "frame", "id": 116, "x": 8, "y": 8, "w": 160, "h": 24],
            ["op": "frame", "id": 117, "x": 8, "y": 40, "w": 80, "h": 28], ["op": "frame", "id": 118, "x": 0, "y": 0, "w": 60, "h": 18],
            ["op": "frame", "id": 119, "x": 96, "y": 40, "w": 80, "h": 28], ["op": "frame", "id": 122, "x": 0, "y": 0, "w": 60, "h": 18],
            ["op": "children", "id": 117, "ids": [118]], ["op": "children", "id": 119, "ids": [122]], ["op": "children", "id": 115, "ids": [116, 117, 119]],
            ["op": "children", "id": 1, "ids": root + [62, 68, 115]],
        ]))
        let prompt = try XCTUnwrap(p.views[115]), promptField = try XCTUnwrap(p.views[116])
        p.menus.action("showPopover", ["panel", "panel-btn"])
        let native1 = try XCTUnwrap(p.menus.windowed.first { $0.node === panel })
        native1.popover.animates = false
        let panelWindow1 = try XCTUnwrap(native1.window)
        panelWindow1.makeKey()
        p.menus.action("showPopover", ["st-prompt", "save"])
        XCTAssertTrue(p.alerts.shows(prompt) && native1.popover.behavior == .applicationDefined)
        XCTAssertEqual(p.alerts.type(promptField, "Edited"), "Edited")
        var behaviorBeforeEndSheet: NSPopover.Behavior?
        p.onChange = { _, _ in behaviorBeforeEndSheet = native1.popover.behavior }
        p.menus.action("showPopover", ["tip", "inside-btn"])
        p.onChange = nil
        XCTAssertEqual(behaviorBeforeEndSheet, .applicationDefined, "panel stays applicationDefined while sheet is still attached")
        XCTAssertTrue(p.menus.isOpen(panel) && native1.popover.isShown && p.menus.isOpen(tip) && p.menus.isOpen(prompt),
                      "unsheeting alert under hint inside panel must not close panel")
        XCTAssertEqual(native1.popover.behavior, .transient, "panel returns to transient once sheet has ended")
        p.alerts.reset(); p.menus.reset()
        waitFor("first alert sheet to leave") { w.attachedSheet == nil }

        // 2. B1b: panel (auto NSPopover) holding a <dialog> + manual prompt alert on viewport.window + showModal.
        p.apply(wireBatch([
            ["op": "create", "id": 120, "kind": "view", "props": ["id": "panel-dlg", "semanticTag": "dialog"]],
            ["op": "create", "id": 121, "kind": "text", "props": ["text": "In panel"]],
            ["op": "frame", "id": 120, "x": 0, "y": 0, "w": 140, "h": 80],
            ["op": "frame", "id": 121, "x": 8, "y": 8, "w": 100, "h": 20],
            ["op": "children", "id": 120, "ids": [121]],
            ["op": "children", "id": 3, "ids": [28, 4, 38, 39, 46, 120]],
        ]))
        let panelDlg = try XCTUnwrap(p.views[120])
        p.menus.action("showPopover", ["panel", "panel-btn"])
        let native2 = try XCTUnwrap(p.menus.windowed.first { $0.node === panel })
        native2.popover.animates = false
        let panelWindow2 = try XCTUnwrap(native2.window)
        panelWindow2.makeKey()
        p.menus.action("showPopover", ["st-prompt", "save"])
        XCTAssertTrue(p.alerts.shows(prompt) && native2.popover.behavior == .applicationDefined)
        XCTAssertEqual(p.alerts.type(promptField, "Edited2"), "Edited2")
        var behaviorBeforeDialogEndSheet: NSPopover.Behavior?
        p.onChange = { _, _ in behaviorBeforeDialogEndSheet = native2.popover.behavior }
        p.dialogCommand("showModal", "panel-dlg")
        p.onChange = nil
        XCTAssertEqual(behaviorBeforeDialogEndSheet, .applicationDefined, "panel stays applicationDefined while showModal unsheets alert")
        XCTAssertTrue(p.menus.isOpen(panel) && native2.popover.isShown && p.dialogs.owns(panelDlg) && p.menus.isOpen(prompt),
                      "showModal unsheeting manual alert must keep panel open and open panel-dlg")
        XCTAssertEqual(native2.popover.behavior, .applicationDefined, "panel stays applicationDefined under panel-dlg")
        p.dialogs.reset(); p.alerts.reset(); p.menus.reset()
        waitFor("second alert sheet to leave") { w.attachedSheet == nil }

        // 3. B2: source-less hint + grandchild authored inside native NSPopover relocate into viewport.window when
        // the NSPopover moves to painted (both via position-try-fallbacks and via paintInPlace under a main-window hint).
        p.apply(wireBatch([
            ["op": "children", "id": 1, "ids": [2, 5, 14, 23, 27, 37, 3, 8, 10, 12, 16, 19, 24, 29, 34, 43, 47, 62, 68]],
            ["op": "children", "id": 3, "ids": [28, 4, 38, 39, 46, 6]],
        ]))
        p.menus.action("showPopover", ["panel", "panel-btn"])
        let native3 = try XCTUnwrap(p.menus.windowed.first { $0.node === panel })
        native3.popover.animates = false
        let panelWindow3 = try XCTUnwrap(native3.window)
        p.menus.action("showPopover", ["tip"])
        p.menus.action("showPopover", ["tip-child"])
        XCTAssertTrue(tip.window === panelWindow3 && tipChild.window === panelWindow3)
        p.apply(wireBatch([["op": "style", "id": 3, "style": ["position_try_fallbacks": "flip-block"]]]))
        XCTAssertTrue(panel.window === w && tip.window === w && tipChild.window === w,
                      "source-less hints authored in panel move to viewport.window when panel moves to painted")
        XCTAssertTrue(p.menus.entries.first(where: { $0.popover === tip })?.layer.superview === p.viewport)
        XCTAssertTrue(p.menus.entries.first(where: { $0.popover === tipChild })?.layer.superview === p.viewport)
        XCTAssertEqual(p.openTopLayer.frames.map(\.0), [3, 6, 49])
        p.menus.reset()

        // Also via paintInPlace when a child hint opens from a main-window source.
        p.apply(wireBatch([["op": "style", "id": 3, "style": [:]]]))
        p.menus.action("showPopover", ["panel", "panel-btn"])
        let native4 = try XCTUnwrap(p.menus.windowed.first { $0.node === panel })
        native4.popover.animates = false
        let panelWindow4 = try XCTUnwrap(native4.window)
        p.menus.action("showPopover", ["tip"])
        XCTAssertTrue(tip.window === panelWindow4)
        p.menus.action("showPopover", ["tip-child", "save"])
        XCTAssertTrue(panel.window === w && tip.window === w && tipChild.window === w,
                      "paintInPlace relocates source-less hint authored in panel into viewport.window")
        XCTAssertEqual(p.openTopLayer.frames.map(\.0), [3, 6, 49])
    }
}
#endif
