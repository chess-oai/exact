#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactDialogs

extension NodePoolIOSTests {
    private final class TestKey: UIKey {
        var text = "\r", code = UIKeyboardHIDUsage.keyboardReturnOrEnter
        override var characters: String { text }
        override var charactersIgnoringModifiers: String { text }
        override var keyCode: UIKeyboardHIDUsage { code }
        override var modifierFlags: UIKeyModifierFlags { [] }
    }
    private final class TestPress: UIPress {
        let value = TestKey()
        init(_ text: String, _ code: UIKeyboardHIDUsage) { super.init(); value.text = text; value.code = code }
        override var key: UIKey? { value }
    }
    final class TestTouch: UITouch {
        let target: UIView
        init(_ target: UIView) { self.target = target; super.init() }
        override var view: UIView? { target }
        override func location(in view: UIView?) -> CGPoint {
            target.convert(CGPoint(x: target.bounds.midX, y: target.bounds.midY), to: view)
        }
    }
    final class TestAnimator: NSObject, UIContextMenuInteractionAnimating {
        var previewViewController: UIViewController? { nil }
        private var completions: [() -> Void] = []
        func addAnimations(_ animations: @escaping () -> Void) { animations() }
        func addCompletion(_ completion: @escaping () -> Void) { completions.append(completion) }
        func finish() {
            let pending = completions
            completions.removeAll()
            pending.forEach { $0() }
        }
    }
    private struct SplitMix64 {
        var state: UInt64
        mutating func next() -> UInt64 {
            state &+= 0x9e37_79b9_7f4a_7c15
            var z = state
            z = (z ^ (z >> 30)) &* 0xbf58_476d_1ce4_e5b9
            z = (z ^ (z >> 27)) &* 0x94d0_49bb_1331_11eb
            return z ^ (z >> 31)
        }
        mutating func int(below bound: Int) -> Int { Int(next() % UInt64(bound)) }
    }

    func customMenuRowOps(_ base: Int, y: Double, command: Bool = false, plain: Bool = false,
                                  filled: Bool = false, clipped: Bool = false,
                                  sharedTarget: String? = nil) -> [[String: Any]] {
        let targetName = sharedTarget ?? "menu-\(base)"
        var invokerProps: [String: String] = ["accessibilityLabel": "Actions for \(base)", "testId": "invoker-\(base)"]
        if !plain {
            if command { invokerProps["commandfor"] = targetName; invokerProps["command"] = "toggle-popover" }
            else { invokerProps["popovertarget"] = targetName }
        }
        if clipped { invokerProps["backgroundMaterial"] = "glass" }
        var invokerStyle: [String: Any] = ["appearance": "none"]
        if filled { invokerStyle["background_color"] = [255, 0, 0, 255] }
        if clipped { invokerStyle["overflow_x"] = "hidden"; invokerStyle["overflow_y"] = "hidden" }
        var ops: [[String: Any]] = [
            ["op": "create", "id": base, "kind": "view", "props": ["testId": "row-\(base)"]],
            ["op": "create", "id": base + 1, "kind": "button", "handlers": ["press"], "props": invokerProps, "style": invokerStyle],
            ["op": "create", "id": base + 4, "kind": "text", "props": ["text": "More"]],
            ["op": "children", "id": base + 1, "ids": [base + 4]],
            ["op": "frame", "id": base, "x": 0.0, "y": y, "w": 300.0, "h": 60.0],
            ["op": "frame", "id": base + 1, "x": 240.0, "y": 10.0, "w": 44.0, "h": 44.0],
            ["op": "frame", "id": base + 4, "x": 0.0, "y": 0.0, "w": 44.0, "h": 44.0],
        ]
        if sharedTarget != nil {
            ops.append(["op": "children", "id": base, "ids": [base + 1]])
            return ops
        }
        ops += [
            ["op": "create", "id": base + 2, "kind": "view", "handlers": ["toggle"],
             "props": ["popover": "auto", "id": targetName, "accessibilityRole": "menu"]],
            ["op": "create", "id": base + 3, "kind": "button", "handlers": ["press"],
             "props": ["popovertarget": targetName, "popovertargetaction": "hide", "accessibilityLabel": "Edit \(base)"]],
            ["op": "create", "id": base + 5, "kind": "text", "props": ["text": "Edit \(base)"]],
            ["op": "children", "id": base, "ids": [base + 1, base + 2]],
            ["op": "children", "id": base + 2, "ids": [base + 3]],
            ["op": "children", "id": base + 3, "ids": [base + 5]],
            ["op": "frame", "id": base + 2, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
            ["op": "frame", "id": base + 3, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
            ["op": "frame", "id": base + 5, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
        ]
        return ops
    }

    private func hostedCustomFixture(scene: UIWindowScene, ops: [[String: Any]], roots: [Int] = [1],
                                     listChildren: [Int] = [10], presenter p: Presenter = Presenter()) -> (Presenter, UIViewController, UIWindow) {
        let controller = UIViewController()
        let hosted = UIWindow(windowScene: scene)
        hosted.frame = CGRect(x: 0, y: 0, width: 400, height: 600)
        hosted.rootViewController = controller
        hosted.makeKeyAndVisible()
        p.viewport.frame = controller.view.bounds
        controller.view.addSubview(p.viewport)
        window = hosted
        p.apply(wireBatch([collections(listChildren.map { ($0, $0) }),
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]]]
            + ops
            + [["op": "children", "id": 1, "ids": listChildren], ["op": "roots", "ids": roots],
               ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
               ["op": "content", "id": 1, "w": 300.0, "h": 2000.0]]))
        return (p, controller, hosted)
    }

    private func axSummary(_ p: Presenter) -> [(id: UInt32?, role: String?, name: String?, interactive: Bool?)] {
        let elements = p.axElements(roots: [p.viewport])["elements"] as? [[String: Any]] ?? []
        return elements.map { ($0["id"] as? UInt32, $0["role"] as? String, $0["name"] as? String, $0["interactive"] as? Bool) }
    }

    private func actions(in menu: UIMenu) -> [UIAction] {
        menu.children.flatMap { element -> [UIAction] in
            if let action = element as? UIAction { return [action] }
            if let sub = element as? UIMenu { return actions(in: sub) }
            return []
        }
    }

    /// The brief's bar: an idle row holding a custom invoker's menu button parks
    /// with its overlay dropped (leaving no menu, target, or accessibility element
    /// pointing at the retired node), and the next row of the same shape takes its
    /// views with VoiceOver, hardware keyboard, and UIKit's installed menu reaching
    /// and dispatching the next row's item.
    func testCustomMenuRowParksAndIsTakenByNextRowAtRest() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "opening UIKit's pull-down menu requires a window scene")
        }
        guard #available(iOS 17.4, *) else { throw XCTSkip("`performPrimaryAction` requires iOS 17.4") }

        for command in [false, true] {
            let (p, _, hosted) = hostedCustomFixture(scene: scene, ops: customMenuRowOps(10, y: 0, command: command))
            defer { p.menus.reset() }
            let row = try XCTUnwrap(p.views[10]), invoker = try XCTUnwrap(p.views[11])
            let pop = try XCTUnwrap(p.views[12]), item = try XCTUnwrap(p.views[13])
            let oldOverlay = try XCTUnwrap(invoker.subviews.compactMap { $0 as? MenuButton }.first, "custom invoker mounts a MenuButton")
            XCTAssertNotNil(oldOverlay.menu)

            // Retire at rest with no replacement yet: parks and leaves no menu, target, or accessibility element.
            p.apply(wireBatch([collections([])] + destroy(Array(10...15)) + [["op": "children", "id": 1, "ids": []]]))
            XCTAssertEqual(p.pool.parks, 1, "idle custom-menu row parks (command=\(command))")
            XCTAssertEqual(p.pool.count, 1)
            XCTAssertTrue(p.pool.isParked(row))
            XCTAssertTrue(row.isHidden)
            XCTAssertEqual(invoker.incarnation, 0)
            XCTAssertFalse(invoker.subviews.contains { $0 is InvokerButton }, "overlay dropped when parking")
            XCTAssertFalse(p.menus.inspectionOwns(oldOverlay))
            XCTAssertNil(oldOverlay.superview)
            XCTAssertNil(oldOverlay.menu)
            XCTAssertFalse(oldOverlay.showsMenuAsPrimaryAction)
            XCTAssertNil(oldOverlay.popover)
            XCTAssertNil(oldOverlay.invoker)
            XCTAssertNil(oldOverlay.toggled)
            XCTAssertNil(oldOverlay.focus)
            XCTAssertNil(oldOverlay.accessibilityLabel)
            XCTAssertNil(oldOverlay.accessibilityIdentifier)
            XCTAssertTrue((p.axElements(roots: [row])["elements"] as? [[String: Any]] ?? []).isEmpty)
            XCTAssertFalse(axSummary(p).contains { $0.id.map { $0 >= 10 } == true || $0.name?.contains("10") == true })
            XCTAssertFalse(p.moveFocus(backward: false), "parked row takes no keyboard focus")

            // Mount the next row of the same shape: takes parked views and syncs a fresh MenuButton.
            p.apply(wireBatch([collections([(20, 20)])] + customMenuRowOps(20, y: 60, command: command)
                + [["op": "children", "id": 1, "ids": [20]]]))
            XCTAssertEqual(p.pool.takes, 1)
            XCTAssertEqual(p.pool.count, 0)
            XCTAssertTrue(p.views[20] === row && p.views[21] === invoker && p.views[22] === pop && p.views[23] === item)
            let freshOverlay = try XCTUnwrap(invoker.subviews.compactMap { $0 as? MenuButton }.first)
            XCTAssertFalse(freshOverlay === oldOverlay, "MenuHost.sync creates a fresh overlay")
            XCTAssertTrue(freshOverlay.showsMenuAsPrimaryAction)
            XCTAssertNotNil(freshOverlay.menu)
            XCTAssertTrue(freshOverlay.invoker === invoker && freshOverlay.popover === pop)
            XCTAssertEqual(freshOverlay.accessibilityLabel, "Actions for 20")
            XCTAssertEqual(freshOverlay.accessibilityIdentifier, "invoker-20")
            let hit = hosted.hitTest(invoker.convert(CGPoint(x: invoker.bounds.midX, y: invoker.bounds.midY), to: nil), with: nil)
            XCTAssertTrue(hit === freshOverlay, "touch reaches the fresh MenuButton")

            // Public accessibility elements match a never-parked row identically.
            let fresh = Presenter()
            let freshWindow = UIWindow(windowScene: scene)
            freshWindow.frame = CGRect(x: 0, y: 0, width: 400, height: 600)
            fresh.viewport.frame = freshWindow.bounds
            freshWindow.addSubview(fresh.viewport)
            freshWindow.makeKeyAndVisible()
            defer { fresh.menus.reset(); freshWindow.isHidden = true }
            fresh.apply(wireBatch([collections([(20, 20)]), ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]]]
                + customMenuRowOps(20, y: 60, command: command)
                + [["op": "children", "id": 1, "ids": [20]], ["op": "roots", "ids": [1]],
                   ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
                   ["op": "content", "id": 1, "w": 300.0, "h": 2000.0]]))
            let expectedClosed = axSummary(fresh), actualClosed = axSummary(p)
            XCTAssertEqual(actualClosed.map(\.id), expectedClosed.map(\.id))
            XCTAssertEqual(actualClosed.map(\.role), expectedClosed.map(\.role))
            XCTAssertEqual(actualClosed.map(\.name), expectedClosed.map(\.name))
            XCTAssertEqual(actualClosed.map(\.interactive), expectedClosed.map(\.interactive))

            // VoiceOver activation reaches the next row's menu as on a never-parked row.
            var pressed: [UInt32] = []
            p.onPress = { pressed.append($0) }
            XCTAssertTrue(invoker.accessibilityActivate())
            XCTAssertTrue(p.menus.isOpen(pop))
            XCTAssertEqual(pressed, [21])
            XCTAssertTrue(try XCTUnwrap(fresh.views[21]).accessibilityActivate())
            XCTAssertEqual(axSummary(p).map(\.id), axSummary(fresh).map(\.id))
            XCTAssertTrue(axSummary(p).contains { $0.id == 23 && $0.name == "Edit 20" })
            p.menus.action("hidePopover", ["menu-20"])
            XCTAssertFalse(p.menus.isOpen(pop))
            freshWindow.isHidden = true
            hosted.makeKeyAndVisible()

            // Hardware keyboard Tab + Enter + Space reach and toggle the next row's menu.
            XCTAssertTrue(p.moveFocus(backward: false))
            XCTAssertTrue(invoker.isFirstResponder)
            let enter = TestPress("\r", .keyboardReturnOrEnter), space = TestPress(" ", .keyboardSpacebar)
            invoker.pressesBegan([enter], with: nil); invoker.pressesEnded([enter], with: nil)
            XCTAssertTrue(p.menus.isOpen(pop))
            invoker.pressesBegan([space], with: nil); invoker.pressesEnded([space], with: nil)
            XCTAssertFalse(p.menus.isOpen(pop))
            _ = invoker.resignFirstResponder()

            // Open UIKit's installed menu directly and choose "Edit 20".
            freshOverlay.performPrimaryAction()
            waitFor("fresh overlay menu opens") { freshOverlay.isMenuOpen && p.menus.isOpen(pop) }
            var resolved: [UIAction] = []
            waitFor("fresh overlay menu populates Edit 20") {
                resolved = []
                freshOverlay.contextMenuInteraction?.updateVisibleMenu { menu in
                    resolved = self.actions(in: menu)
                    return menu
                }
                return resolved.contains { $0.title == "Edit 20" }
            }
            XCTAssertEqual(resolved.map(\.title), ["Edit 20"])
            try XCTUnwrap(resolved.first { $0.title == "Edit 20" }).performWithSender(nil, target: nil)
            XCTAssertEqual(pressed, [21, 21, 21, 21, 23], "installed menu invokes opener 21 and dispatches Edit 20 to node 23")
            freshOverlay.dismissMenu()
            waitFor("fresh overlay menu closes") { !freshOverlay.isPresentingMenu && !p.menus.isOpen(pop) }

            // Once touched, row 20 does not park on retirement; an idle row 30 still parks and lends cleanly to plain row 40.
            p.apply(wireBatch([collections([(30, 30)])] + destroy(Array(20...25)) + customMenuRowOps(30, y: 0, command: command)
                + [["op": "children", "id": 1, "ids": [30]]]))
            XCTAssertEqual(p.pool.parks, 1, "interacted row 20 does not park")
            XCTAssertFalse(p.views[30] === row)
            let idleRow = try XCTUnwrap(p.views[30]), idleInvoker = try XCTUnwrap(p.views[31])
            p.apply(wireBatch([collections([(40, 40)])] + destroy(Array(30...35)) + customMenuRowOps(40, y: 0, plain: true)
                + [["op": "children", "id": 1, "ids": [40]]]))
            XCTAssertEqual(p.pool.parks, 2)
            XCTAssertEqual(p.pool.takes, 2)
            XCTAssertTrue(p.views[40] === idleRow && p.views[41] === idleInvoker)
            XCTAssertFalse(idleInvoker.subviews.contains { $0 is InvokerButton }, "plain replacement keeps no MenuButton")
        }
    }

    /// Clipped custom invokers (`container !== view`) and rows targeting a shared external popover also park at rest.
    func testClippedAndSharedPopoverCustomMenuRowsParkAtRest() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let p = listFixture(customMenuRowOps(10, y: 0, clipped: true), root: 10)
        defer { p.menus.reset() }
        let clippedRow = try XCTUnwrap(p.views[10]), clippedInvoker = try XCTUnwrap(p.views[11])
        XCTAssertTrue(clippedInvoker.container !== clippedInvoker)
        XCTAssertNotNil(clippedInvoker.subviews.compactMap { $0 as? MenuButton }.first)
        p.apply(wireBatch([collections([(20, 20)])] + destroy(Array(10...15)) + customMenuRowOps(20, y: 60, clipped: true)
            + [["op": "children", "id": 1, "ids": [20]]]))
        XCTAssertEqual(p.pool.parks, 1); XCTAssertEqual(p.pool.takes, 1)
        XCTAssertTrue(p.views[20] === clippedRow && p.views[21] === clippedInvoker)

        let shared = Presenter()
        defer { shared.menus.reset() }
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 600))
        shared.viewport.frame = window.bounds; window.addSubview(shared.viewport); window.makeKeyAndVisible()
        let externalMenu: [[String: Any]] = [
            ["op": "create", "id": 2, "kind": "view", "props": ["popover": "auto", "id": "shared-menu", "accessibilityRole": "menu"]],
            ["op": "create", "id": 3, "kind": "button", "handlers": ["press"], "props": ["popovertarget": "shared-menu", "popovertargetaction": "hide", "accessibilityLabel": "Share"]],
            ["op": "create", "id": 4, "kind": "text", "props": ["text": "Share"]],
            ["op": "children", "id": 2, "ids": [3]], ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
        ]
        shared.apply(wireBatch([collections([(10, 10)]), ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]]]
            + externalMenu + customMenuRowOps(10, y: 0, sharedTarget: "shared-menu")
            + [["op": "children", "id": 1, "ids": [10]], ["op": "roots", "ids": [1, 2]],
               ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
               ["op": "content", "id": 1, "w": 300.0, "h": 2000.0]]))
        let sharedRow = try XCTUnwrap(shared.views[10]), sharedInvoker = try XCTUnwrap(shared.views[11])
        XCTAssertNotNil(sharedInvoker.subviews.compactMap { $0 as? MenuButton }.first)
        shared.apply(wireBatch([collections([(20, 20)])] + destroy([10, 11, 14]) + customMenuRowOps(20, y: 60, sharedTarget: "shared-menu")
            + [["op": "children", "id": 1, "ids": [20]]]))
        XCTAssertEqual(shared.pool.parks, 1); XCTAssertEqual(shared.pool.takes, 1)
        XCTAssertTrue(shared.views[20] === sharedRow && shared.views[21] === sharedInvoker)
    }

    /// Monotonic rule: once UIKit asks a custom menu invoker for any callback, or its popover is shown
    /// by the app, that row never parks for the rest of its life, even after dismissal finishes.
    func testEachMenuCallbackPreventsCustomMenuRowFromParking() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        enum CallbackKind: String, CaseIterable {
            case configurationAbandoned
            case highlightFilled
            case highlightTransparentRetained
            case dismissalRetainedAfterEnd
            case displayAndEnd
            case menuAttachmentPoint
            case highlightedAtRetire
            case programmaticShowPopover
            case contextMenuOnRow
            case customConfirmationInvoker
        }

        for kind in CallbackKind.allCases {
            var retainedPreview: UITargetedPreview?
            let filled = kind == .highlightFilled
            let p: Presenter
            if kind == .customConfirmationInvoker {
                let confirmOps: [[String: Any]] = [
                    ["op": "create", "id": 10, "kind": "view", "props": ["testId": "row-10"]],
                    ["op": "create", "id": 11, "kind": "button", "props": ["popovertarget": "dlg-10"], "style": ["appearance": "none"]],
                    ["op": "create", "id": 12, "kind": "view", "props": ["popover": "auto", "id": "dlg-10", "accessibilityRole": "alertdialog"]],
                    ["op": "create", "id": 13, "kind": "button", "handlers": ["press"], "props": ["popovertarget": "dlg-10", "popovertargetaction": "hide"]],
                    ["op": "create", "id": 14, "kind": "text", "props": ["text": "Delete"]],
                    ["op": "create", "id": 15, "kind": "text", "props": ["text": "Confirm"]],
                    ["op": "children", "id": 10, "ids": [11, 12]],
                    ["op": "children", "id": 11, "ids": [14]],
                    ["op": "children", "id": 12, "ids": [13]],
                    ["op": "children", "id": 13, "ids": [15]],
                    ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 300.0, "h": 60.0],
                    ["op": "frame", "id": 11, "x": 240.0, "y": 10.0, "w": 44.0, "h": 44.0],
                    ["op": "frame", "id": 12, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
                    ["op": "frame", "id": 13, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
                    ["op": "frame", "id": 14, "x": 0.0, "y": 0.0, "w": 44.0, "h": 44.0],
                    ["op": "frame", "id": 15, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
                ]
                p = listFixture(confirmOps, root: 10)
            } else if kind == .contextMenuOnRow {
                var ops = customMenuRowOps(10, y: 0)
                ops[0]["props"] = ["testId": "row-10", "contextPopover": "menu-10"]
                p = listFixture(ops, root: 10)
            } else {
                p = listFixture(customMenuRowOps(10, y: 0, filled: filled), root: 10)
            }
            defer { p.menus.reset() }
            let row = try XCTUnwrap(p.views[10]), invoker = try XCTUnwrap(p.views[11])

            switch kind {
            case .configurationAbandoned:
                let button = try XCTUnwrap(invoker.subviews.compactMap { $0 as? MenuButton }.first)
                let interaction = try XCTUnwrap(button.contextMenuInteraction)
                _ = button.contextMenuInteraction(interaction, configurationForMenuAtLocation: .zero)
            case .highlightFilled, .highlightTransparentRetained:
                let button = try XCTUnwrap(invoker.subviews.compactMap { $0 as? MenuButton }.first)
                let interaction = try XCTUnwrap(button.contextMenuInteraction)
                let config = UIContextMenuConfiguration(identifier: nil, previewProvider: nil) { _ in button.menu }
                retainedPreview = button.contextMenuInteraction(interaction, previewForHighlightingMenuWithConfiguration: config)
            case .dismissalRetainedAfterEnd:
                let button = try XCTUnwrap(invoker.subviews.compactMap { $0 as? MenuButton }.first)
                let interaction = try XCTUnwrap(button.contextMenuInteraction)
                let config = try XCTUnwrap(button.contextMenuInteraction(interaction, configurationForMenuAtLocation: .zero))
                button.contextMenuInteraction(interaction, willDisplayMenuFor: config, animator: nil)
                retainedPreview = button.contextMenuInteraction(interaction, previewForDismissingMenuWithConfiguration: config)
                let anim = TestAnimator()
                button.contextMenuInteraction(interaction, willEndFor: config, animator: anim)
                anim.finish()
            case .displayAndEnd:
                let button = try XCTUnwrap(invoker.subviews.compactMap { $0 as? MenuButton }.first)
                let interaction = try XCTUnwrap(button.contextMenuInteraction)
                let config = try XCTUnwrap(button.contextMenuInteraction(interaction, configurationForMenuAtLocation: .zero))
                button.contextMenuInteraction(interaction, willDisplayMenuFor: config, animator: nil)
                button.contextMenuInteraction(interaction, willEndFor: config, animator: nil)
            case .menuAttachmentPoint:
                let button = try XCTUnwrap(invoker.subviews.compactMap { $0 as? MenuButton }.first)
                let config = UIContextMenuConfiguration(identifier: nil, previewProvider: nil) { _ in button.menu }
                _ = button.menuAttachmentPoint(for: config)
            case .highlightedAtRetire:
                let button = try XCTUnwrap(invoker.subviews.compactMap { $0 as? MenuButton }.first)
                button.isHighlighted = true
            case .programmaticShowPopover:
                p.menus.action("showPopover", ["menu-10"])
                p.menus.action("hidePopover", ["menu-10"])
            case .contextMenuOnRow:
                let interaction = try XCTUnwrap(row.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)
                _ = p.menus.context.contextMenuInteraction(interaction, configurationForMenuAtLocation: .zero)
            case .customConfirmationInvoker:
                XCTAssertFalse(invoker.subviews.contains { $0 is MenuButton })
                XCTAssertTrue(invoker.subviews.contains { $0 is InvokerButton })
            }

            p.apply(wireBatch([collections([(20, 20)])] + destroy(Array(10...15)) + customMenuRowOps(20, y: 60, filled: filled)
                + [["op": "children", "id": 1, "ids": [20]]]))
            XCTAssertEqual(p.pool.parks, 0, "\(kind.rawValue) must not park")
            XCTAssertEqual(p.pool.takes, 0, "\(kind.rawValue) must not be taken")
            XCTAssertFalse(p.views[20] === row, "\(kind.rawValue) must not reuse retired row")
            if let retainedPreview {
                XCTAssertFalse(retainedPreview.view === p.views[21], "\(kind.rawValue): retained preview must not point at replacement invoker")
            }
        }
    }

    /// Per-invoker monotonicity: an unrelated manual popover, a presented dialog sheet holding a
    /// virtualized list, an unrelated context menu, or another touched row never prevents idle rows
    /// from parking.
    func testUnrelatedPresentationsDoNotBlockCustomMenuRowParking() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "dialog sheet presentation requires a window scene")
        }

        // 1. Unrelated open `popover="manual"` sibling of the list (round 9 finding 2) + sibling touched row.
        let manualPop: [[String: Any]] = [
            ["op": "create", "id": 2, "kind": "view", "props": ["popover": "manual", "id": "unrelated-manual"]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "Status"]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 160.0, "h": 40.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 160.0, "h": 40.0],
        ]
        let (p, _, _) = hostedCustomFixture(scene: scene, ops: manualPop + customMenuRowOps(10, y: 0) + customMenuRowOps(30, y: 60),
                                            roots: [1, 2], listChildren: [10, 30])
        defer { p.menus.reset() }
        p.menus.action("showPopover", ["unrelated-manual"])
        XCTAssertTrue(p.menus.isOpen(try XCTUnwrap(p.views[2])))
        // Touch row 10's menu only; leave row 30 untouched.
        let row10 = try XCTUnwrap(p.views[10]), row30 = try XCTUnwrap(p.views[30])
        let btn10 = try XCTUnwrap(p.views[11]?.subviews.compactMap { $0 as? MenuButton }.first)
        _ = btn10.contextMenuInteraction(try XCTUnwrap(btn10.contextMenuInteraction), configurationForMenuAtLocation: .zero)
        // Retire both rows and build rows 20 and 40: row 10 does not park; row 30 parks and is taken despite open manual popover.
        p.apply(wireBatch([collections([(20, 20), (40, 40)])] + destroy(Array(10...15) + Array(30...35))
            + customMenuRowOps(20, y: 0) + customMenuRowOps(40, y: 60)
            + [["op": "children", "id": 1, "ids": [20, 40]]]))
        XCTAssertEqual(p.pool.parks, 1, "untouched row 30 parks despite open manual popover and touched row 10")
        XCTAssertEqual(p.pool.takes, 1)
        XCTAssertFalse(p.views[20] === row10 || p.views[40] === row10, "touched row 10 is never reused")
        XCTAssertTrue(p.views[20] === row30 || p.views[40] === row30, "untouched row 30 is reused")

        // 2. Virtualized list inside a presented dialog sheet parks its idle custom-menu rows (round 8 finding 3).
        let q = Presenter()
        defer { q.menus.reset() }
        let sheetController = UIViewController()
        let sheetWindow = UIWindow(windowScene: scene)
        sheetWindow.frame = CGRect(x: 0, y: 0, width: 400, height: 600)
        sheetWindow.rootViewController = sheetController
        sheetWindow.makeKeyAndVisible()
        q.viewport.frame = sheetController.view.bounds
        sheetController.view.addSubview(q.viewport)
        window = sheetWindow
        let dialogOps: [[String: Any]] = [
            ["op": "create", "id": 500, "kind": "view", "props": ["id": "sheet-dlg", "semanticTag": "dialog"]],
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
        ] + customMenuRowOps(10, y: 0) + [
            ["op": "children", "id": 1, "ids": [10]],
            ["op": "children", "id": 500, "ids": [1]],
            ["op": "roots", "ids": [500]],
            ["op": "frame", "id": 500, "x": 0.0, "y": 0.0, "w": 360.0, "h": 480.0],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 300.0],
            ["op": "content", "id": 1, "w": 320.0, "h": 2000.0],
        ]
        q.apply(wireBatch([collections([(10, 10)])] + dialogOps))
        q.menus.showModal("sheet-dlg")
        waitFor("dialog sheet presented") { q.dialogs.isOpen(q.views[500]!) && !q.dialogs.inTransition }
        let sheetRow = try XCTUnwrap(q.views[10])
        q.apply(wireBatch([collections([(20, 20)])] + destroy(Array(10...15)) + customMenuRowOps(20, y: 60)
            + [["op": "children", "id": 1, "ids": [20]]]))
        XCTAssertEqual(q.pool.parks, 1, "idle custom-menu row inside presented dialog sheet parks")
        XCTAssertEqual(q.pool.takes, 1)
        XCTAssertTrue(q.views[20] === sheetRow)
        q.menus.closeModal("sheet-dlg")
        waitFor("dialog sheet dismissed") { !q.dialogs.inTransition && q.dialogs.top == nil }
    }

    /// `MenuButton` behaviour stays identical to `origin/main` (round 9 findings 3, 4, and 5):
    /// abandoned highlight + `hidePopover` returns lent fill; overlapping dismissal/highlight keeps
    /// B's fill; highlight request for an open menu returns its invoker preview.
    func testMenuButtonLifecycleMatchesMain() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let p = listFixture(customMenuRowOps(10, y: 0, filled: true), root: 10)
        defer { p.menus.reset() }
        let invoker = try XCTUnwrap(p.views[11])
        invoker.layer.displayIfNeeded()
        let button = try XCTUnwrap(invoker.subviews.compactMap { $0 as? MenuButton }.first)
        let interaction = try XCTUnwrap(button.contextMenuInteraction)

        // Round 9 #3: abandoned highlight + hidePopover returns lent fill.
        do {
            let cfg = try XCTUnwrap(button.contextMenuInteraction(interaction, configurationForMenuAtLocation: .zero))
            _ = try XCTUnwrap(button.contextMenuInteraction(interaction, previewForHighlightingMenuWithConfiguration: cfg))
            XCTAssertNotNil(invoker.extras?.lentFill)
        }
        p.menus.action("hidePopover", ["menu-10"])
        XCTAssertNil(invoker.extras?.lentFill, "hidePopover returns lent fill after abandoned highlight")

        // Round 9 #4: start A's dismissal, request B's highlight, complete A's animation, display B -> B keeps fill.
        let cfgA = try XCTUnwrap(button.contextMenuInteraction(interaction, configurationForMenuAtLocation: .zero))
        _ = try XCTUnwrap(button.contextMenuInteraction(interaction, previewForHighlightingMenuWithConfiguration: cfgA))
        button.contextMenuInteraction(interaction, willDisplayMenuFor: cfgA, animator: nil)
        let animA = TestAnimator()
        button.contextMenuInteraction(interaction, willEndFor: cfgA, animator: animA)
        let cfgB = try XCTUnwrap(button.contextMenuInteraction(interaction, configurationForMenuAtLocation: .zero))
        _ = try XCTUnwrap(button.contextMenuInteraction(interaction, previewForHighlightingMenuWithConfiguration: cfgB))
        animA.finish()
        button.contextMenuInteraction(interaction, willDisplayMenuFor: cfgB, animator: nil)
        XCTAssertTrue(button.isMenuOpen)
        XCTAssertNotNil(invoker.extras?.lentFill, "overlapping B keeps its lent fill after A's dismissal completes")

        // Round 9 #5: highlight request for open B returns a preview of the invoker.
        let previewWhileOpen = button.contextMenuInteraction(interaction, previewForHighlightingMenuWithConfiguration: cfgB)
        XCTAssertTrue(previewWhileOpen?.view === invoker, "open menu still answers highlight preview requests")
        button.contextMenuInteraction(interaction, willEndFor: cfgB, animator: nil)
        XCTAssertNil(invoker.extras?.lentFill)
    }

    /// Generated differential test: randomized sequences of open, cancel, preview, highlight,
    /// dismiss, animate-end, programmatic show/hide, retire, and replace run identically on a
    /// parking presenter and a non-parking reference presenter.
    func testRandomizedCustomMenuLifecycleMatchesNonParkingReference() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        final class Harness {
            let p = Presenter()
            let window: UIWindow
            let blockParking: Bool
            var rows: [Int] = []
            var nextBase = 10
            var configs: [Int: UIContextMenuConfiguration] = [:]
            var animators: [Int: TestAnimator] = [:]
            var touched = Set<Int>()
            var retainedPreviews: [(base: Int, preview: UITargetedPreview)] = []
            var toggleEvents: [String] = []

            init(blockParking: Bool) {
                self.blockParking = blockParking
                window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 600))
                p.viewport.frame = window.bounds
                window.addSubview(p.viewport)
                window.makeKeyAndVisible()
                p.onClipboard = { [weak self] id, _, payload in self?.toggleEvents.append("\(id):\(payload)") }
            }
            func stopParking(_ base: Int) {
                guard blockParking, let row = p.views[UInt32(base)] else { return }
                let blocker = UIView()
                blocker.isHidden = true
                blocker.isUserInteractionEnabled = false
                row.addSubview(blocker)
            }
            func button(for base: Int) -> MenuButton? {
                p.views[UInt32(base + 1)]?.subviews.compactMap { $0 as? MenuButton }.first
            }
            func snapshot() -> String {
                let parts = rows.map { base -> String in
                    let popOpen = p.views[UInt32(base + 2)].map { p.menus.isOpen($0) } ?? false
                    let btn = button(for: base)
                    let lent = p.views[UInt32(base + 1)]?.extras?.lentFill != nil
                    return "\(base):open=\(popOpen):menuOpen=\(btn?.isMenuOpen ?? false):presenting=\(btn?.isPresentingMenu ?? false):lent=\(lent)"
                }
                let manualOpen = p.views[2].map { p.menus.isOpen($0) } ?? false
                return "manual=\(manualOpen)|" + parts.joined(separator: ",")
            }
            func reset() { p.menus.reset(); window.isHidden = true }
        }

        var totalParks = 0, totalTakes = 0
        for seed in UInt64(1)...16 {
            var rng = SplitMix64(state: seed &* 0x9e37_79b9_7f4a_7c15)
            let real = Harness(blockParking: false)
            let ref = Harness(blockParking: true)
            defer { real.reset(); ref.reset() }

            func applyBoth(_ ops: [[String: Any]], createdBases: [Int] = []) {
                for h in [real, ref] {
                    h.p.apply(wireBatch(ops))
                    for b in createdBases { h.stopParking(b) }
                }
            }

            let initialBases = [10, 20, 30]
            real.rows = initialBases; ref.rows = initialBases
            real.nextBase = 40; ref.nextBase = 40
            let initOps: [[String: Any]] = [
                collections(initialBases.map { ($0, $0) }),
                ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
                ["op": "create", "id": 2, "kind": "view", "props": ["popover": "manual", "id": "side-pop"]],
                ["op": "create", "id": 3, "kind": "text", "props": ["text": "Side"]],
                ["op": "children", "id": 2, "ids": [3]],
                ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 120.0, "h": 30.0],
                ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 120.0, "h": 30.0],
            ] + initialBases.enumerated().flatMap { customMenuRowOps($0.element, y: Double($0.offset * 60), filled: $0.element % 20 == 0) }
                + [["op": "children", "id": 1, "ids": initialBases], ["op": "roots", "ids": [1, 2]],
                   ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
                   ["op": "content", "id": 1, "w": 300.0, "h": 3000.0]]
            applyBoth(initOps, createdBases: initialBases)

            for step in 0..<40 {
                let op = rng.int(below: 10)
                let idx = rng.int(below: real.rows.count)
                let base = real.rows[idx]

                switch op {
                case 0: // open (configure + display)
                    real.touched.insert(base)
                    for h in [real, ref] {
                        guard let b = h.button(for: base), let ix = b.contextMenuInteraction,
                              let cfg = b.contextMenuInteraction(ix, configurationForMenuAtLocation: .zero) else { continue }
                        h.configs[base] = cfg
                        b.contextMenuInteraction(ix, willDisplayMenuFor: cfg, animator: nil)
                    }
                case 1: // highlight preview (retained)
                    real.touched.insert(base)
                    for h in [real, ref] {
                        guard let b = h.button(for: base), let ix = b.contextMenuInteraction else { continue }
                        let cfg = h.configs[base] ?? UIContextMenuConfiguration(identifier: nil, previewProvider: nil) { _ in b.menu }
                        if let preview = b.contextMenuInteraction(ix, previewForHighlightingMenuWithConfiguration: cfg) {
                            h.retainedPreviews.append((base, preview))
                        }
                    }
                case 2: // dismissal preview (retained)
                    real.touched.insert(base)
                    for h in [real, ref] {
                        guard let b = h.button(for: base), let ix = b.contextMenuInteraction else { continue }
                        let cfg = h.configs[base] ?? UIContextMenuConfiguration(identifier: nil, previewProvider: nil) { _ in b.menu }
                        if let preview = b.contextMenuInteraction(ix, previewForDismissingMenuWithConfiguration: cfg) {
                            h.retainedPreviews.append((base, preview))
                        }
                    }
                case 3: // cancel / hidePopover
                    for h in [real, ref] {
                        h.p.menus.action("hidePopover", ["menu-\(base)"])
                    }
                case 4: // dismiss with deferred animator
                    if real.configs[base] != nil { real.touched.insert(base) }
                    for h in [real, ref] {
                        guard let b = h.button(for: base), let ix = b.contextMenuInteraction, let cfg = h.configs[base] else { continue }
                        let anim = TestAnimator()
                        h.animators[base] = anim
                        b.contextMenuInteraction(ix, willEndFor: cfg, animator: anim)
                    }
                case 5: // finish deferred animator
                    for h in [real, ref] {
                        h.animators.removeValue(forKey: base)?.finish()
                    }
                case 6: // toggle unrelated manual popover
                    let cmd = (real.p.views[2].map { real.p.menus.isOpen($0) } ?? false) ? "hidePopover" : "showPopover"
                    for h in [real, ref] { h.p.menus.action(cmd, ["side-pop"]) }
                case 7: // programmatic showPopover on row menu
                    real.touched.insert(base)
                    for h in [real, ref] { h.p.menus.action("showPopover", ["menu-\(base)"]) }
                case 8, 9: // retire and replace row with identical shape
                    let parksBefore = real.p.pool.parks
                    let wasTouched = real.touched.contains(base)
                    let next = real.nextBase
                    real.nextBase += 10; ref.nextBase += 10
                    var nextRows = real.rows
                    nextRows[idx] = next
                    real.rows = nextRows; ref.rows = nextRows
                    let replaceOps = [collections(nextRows.map { ($0, $0) })]
                        + destroy(Array(base...(base + 5)))
                        + customMenuRowOps(next, y: Double(idx * 60), filled: next % 20 == 0)
                        + [["op": "children", "id": 1, "ids": nextRows]]
                    applyBoth(replaceOps, createdBases: [next])
                    XCTAssertEqual(real.p.pool.parks - parksBefore, wasTouched ? 0 : 1,
                                   "seed \(seed) step \(step): base \(base) wasTouched=\(wasTouched)")
                default:
                    break
                }

                XCTAssertEqual(real.snapshot(), ref.snapshot(), "seed \(seed) step \(step) op \(op) diverged from non-parking reference")
                // No retained preview from a retired row may ever point at any currently live view.
                let liveViews = Set(real.p.views.values.map(ObjectIdentifier.init))
                for entry in real.retainedPreviews where !real.rows.contains(entry.base) {
                    XCTAssertFalse(liveViews.contains(ObjectIdentifier(entry.preview.view)),
                                   "seed \(seed) step \(step): retired row \(entry.base)'s retained preview points at a live view")
                }
            }
            waitForMainQueue()
            XCTAssertEqual(real.toggleEvents, ref.toggleEvents, "seed \(seed): toggle events match non-parking reference")
            XCTAssertEqual(ref.p.pool.parks, 0, "reference presenter must never park")
            totalParks += real.p.pool.parks
            totalTakes += real.p.pool.takes
        }
        XCTAssertGreaterThan(totalParks, 0, "randomized differential run exercised idle custom-menu parking")
        XCTAssertGreaterThan(totalTakes, 0, "randomized differential run exercised idle custom-menu reuse")
    }

    /// Reviewer A #1: a retained confirmation `UIAction` from an external invoker targeting a pooled row
    /// must not open the replacement row's alert, and an open confirmation on a retired row must close
    /// without reaching the replacement row.
    func testExternalConfirmActionAndOpenAlertDoNotReachReplacementRow() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "presenting a UIAlertController requires a window scene")
        }
        func rowWithAlert(_ base: Int, y: Double, alertName: String? = nil) -> [[String: Any]] {
            let name = alertName ?? "alert-\(base)"
            var ops = customMenuRowOps(base, y: y)
            ops += [
                ["op": "create", "id": base + 6, "kind": "view", "handlers": ["toggle"],
                 "props": ["popover": "auto", "id": name, "accessibilityRole": "alertdialog"]],
                ["op": "create", "id": base + 7, "kind": "button", "handlers": ["press"],
                 "props": ["popovertarget": name, "popovertargetaction": "hide", "accessibilityLabel": "Delete"]],
                ["op": "create", "id": base + 8, "kind": "text", "props": ["text": "Delete"]],
                ["op": "children", "id": base + 6, "ids": [base + 7]],
                ["op": "children", "id": base + 7, "ids": [base + 8]],
                ["op": "children", "id": base, "ids": [base + 1, base + 2, base + 6]],
                ["op": "frame", "id": base + 6, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
                ["op": "frame", "id": base + 7, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
                ["op": "frame", "id": base + 8, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
            ]
            return ops
        }
        let extOps: [[String: Any]] = [
            ["op": "create", "id": 2, "kind": "button", "props": ["popovertarget": "alert-10", "accessibilityLabel": "External Delete"],
             "style": ["appearance": "none"]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "External Delete"]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "frame", "id": 2, "x": 0.0, "y": 320.0, "w": 160.0, "h": 44.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 160.0, "h": 44.0],
        ]
        let (p, _, _) = hostedCustomFixture(scene: scene, ops: extOps + rowWithAlert(10, y: 0), roots: [1, 2], listChildren: [10])
        defer { p.menus.reset() }
        let extButton = try XCTUnwrap(p.views[2]?.subviews.compactMap { $0 as? InvokerButton }.first)
        var retained: UIAction?
        extButton.enumerateEventHandlers { action, _, event, stop in
            if event.contains(.touchUpInside), let action { retained = action; stop = true }
        }
        let action = try XCTUnwrap(retained, "external confirmation button installs a UIAction")
        let row10 = try XCTUnwrap(p.views[10]), alert10 = try XCTUnwrap(p.views[16])

        // Replace row 10 with row 20 (reusing alert10), then deliver the retained UIAction.
        p.apply(wireBatch([collections([(20, 20)])] + destroy(Array(10...18)) + rowWithAlert(20, y: 60)
            + [["op": "children", "id": 1, "ids": [20]]]))
        XCTAssertEqual(p.pool.parks, 1)
        XCTAssertEqual(p.pool.takes, 1)
        XCTAssertTrue(p.views[20] === row10 && p.views[26] === alert10)

        action.performWithSender(nil, target: nil)
        XCTAssertNil(p.menus.confirmation, "retained confirmation UIAction must not open row 20's alert")
        XCTAssertFalse(p.menus.isOpen(alert10))

        // Open row 20's alert through the external button, then replace row 20 with row 30 while open.
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["popovertarget": "alert-20", "accessibilityLabel": "External Delete"]]]))
        XCTAssertTrue(p.menus.openConfirmation(from: p.views[2], popover: alert10, modal: false, dispatchPress: false))
        XCTAssertTrue(p.menus.isOpen(alert10))
        p.apply(wireBatch([collections([(30, 30)])] + destroy(Array(20...28)) + rowWithAlert(30, y: 120, alertName: "alert-20")
            + [["op": "children", "id": 1, "ids": [30]]]))
        XCTAssertNil(p.menus.confirmation, "open alert on retired row closes when replacement reuses its views")
        XCTAssertFalse(p.menus.isOpen(try XCTUnwrap(p.views[36])))
    }

    /// Reviewer A #2 & #3: an external native pull-down whose display callback ran before the deferred
    /// rows provider, and a pending context menu whose target was adopted via `current(_:)`, must not
    /// mark the replacement row's popover open after the retired row parks and is taken.
    func testExternalNativePullDownAndAdoptedContextMenuDoNotLeakToReplacementRow() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }

        // A2: external native pull-down targets row 10's popover; willDisplayMenuFor fires before
        // rows(of:); row 10 is replaced by row 20 with the same popover name.
        do {
            let p = Presenter()
            defer { p.menus.reset() }
            window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 600))
            p.viewport.frame = window.bounds; window.addSubview(p.viewport); window.makeKeyAndVisible()
            p.buttonFace = { _ in var f = ButtonFace(); f.title = "External"; return f }
            var toggleEvents: [String] = []
            p.onClipboard = { id, _, payload in toggleEvents.append("\(id):\(payload)") }

            let extNative: [[String: Any]] = [
                ["op": "create", "id": 2, "kind": "control", "handlers": ["press"],
                 "props": ["type": "button", "accessibilityLabel": "External", "popovertarget": "row-menu"],
                 "style": ["appearance": "auto", "text_color": [0, 0, 0, 255]]],
                ["op": "frame", "id": 2, "x": 0.0, "y": 320.0, "w": 120.0, "h": 44.0],
            ]
            func namedMenuRow(_ base: Int, y: Double, menuName: String) -> [[String: Any]] {
                var ops = customMenuRowOps(base, y: y)
                ops[1]["props"] = ["popovertarget": menuName, "accessibilityLabel": "Actions for \(base)", "testId": "invoker-\(base)"]
                ops[7]["props"] = ["popover": "auto", "id": menuName, "accessibilityRole": "menu"]
                ops[8]["props"] = ["popovertarget": menuName, "popovertargetaction": "hide", "accessibilityLabel": "Edit \(base)"]
                return ops
            }
            p.apply(wireBatch([collections([(10, 10)]), ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]]]
                + extNative + namedMenuRow(10, y: 0, menuName: "row-menu")
                + [["op": "children", "id": 1, "ids": [10]], ["op": "roots", "ids": [1, 2]],
                   ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
                   ["op": "content", "id": 1, "w": 300.0, "h": 2000.0]]))
            let native = try XCTUnwrap(p.controls.controls[2] as? NativeButtonIOS)
            let ix = try XCTUnwrap(native.contextMenuInteraction)
            let cfg = UIContextMenuConfiguration(identifier: nil, previewProvider: nil) { _ in native.menu }
            let pop10 = try XCTUnwrap(p.views[12])
            native.contextMenuInteraction(ix, willDisplayMenuFor: cfg, animator: nil)
            XCTAssertTrue(p.menus.isOpen(pop10))
            waitForMainQueue()
            toggleEvents.removeAll()

            p.apply(wireBatch([collections([(20, 20)])] + destroy(Array(10...15)) + namedMenuRow(20, y: 60, menuName: "row-menu")
                + [["op": "children", "id": 1, "ids": [20]]]))
            let pop20 = try XCTUnwrap(p.views[22])
            XCTAssertFalse(native.isMenuOpen, "external native pull-down dismisses stale row 10 menu on replacement")
            XCTAssertFalse(p.menus.isOpen(pop20), "row 20 popover must not report open from row 10's external pull-down")
            waitForMainQueue()
            XCTAssertFalse(toggleEvents.contains { $0.hasPrefix("22:") }, "row 20 receives no toggle event from row 10's menu")
        }

        // A3: pending external context menu adopts row 10's popover via current(_:) after the popover
        // name moves to row 10; row 20 takes row 10's views with a different popover name; late
        // willDisplayMenuFor must not mark row 20's popover open.
        do {
            let p = Presenter()
            defer { p.menus.reset() }
            window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 600))
            p.viewport.frame = window.bounds; window.addSubview(p.viewport); window.makeKeyAndVisible()
            var toggleEvents: [String] = []
            p.onClipboard = { id, _, payload in toggleEvents.append("\(id):\(payload)") }

            let extOps: [[String: Any]] = [
                ["op": "create", "id": 2, "kind": "view", "props": ["contextPopover": "shared-pop"]],
                ["op": "create", "id": 3, "kind": "view", "props": ["popover": "auto", "id": "shared-pop", "accessibilityRole": "menu"]],
                ["op": "create", "id": 4, "kind": "button", "handlers": ["press"], "props": ["accessibilityLabel": "Ext"]],
                ["op": "children", "id": 3, "ids": [4]],
                ["op": "frame", "id": 2, "x": 0.0, "y": 320.0, "w": 120.0, "h": 44.0],
                ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 120.0, "h": 44.0],
                ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 120.0, "h": 44.0],
            ]
            p.apply(wireBatch([collections([(10, 10)]), ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]]]
                + extOps + customMenuRowOps(10, y: 0)
                + [["op": "children", "id": 1, "ids": [10]], ["op": "roots", "ids": [1, 2, 3]],
                   ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
                   ["op": "content", "id": 1, "w": 300.0, "h": 2000.0]]))
            let ext = try XCTUnwrap(p.views[2])
            let ix = try XCTUnwrap(ext.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)
            let cfg = try XCTUnwrap(p.menus.context.contextMenuInteraction(ix, configurationForMenuAtLocation: .zero))

            // Move "shared-pop" from external view 3 to row 10's popover 12 so current(_:) adopts it.
            p.apply(wireBatch([
                ["op": "props", "id": 3, "set": ["id": "ext-other"]],
                ["op": "props", "id": 12, "set": ["id": "shared-pop"]],
            ]))
            XCTAssertTrue(p.menus.context.open?.popover === p.views[12])
            let pop10 = try XCTUnwrap(p.views[12])

            // Replace row 10 with row 20 using a different popover name ("menu-20").
            p.apply(wireBatch([collections([(20, 20)])] + destroy(Array(10...15)) + customMenuRowOps(20, y: 60)
                + [["op": "children", "id": 1, "ids": [20]]]))
            let pop20 = try XCTUnwrap(p.views[22])
            XCTAssertTrue(pop20 === pop10, "untouched row 10 parks and is taken by row 20")

            // Deliver the original configuration's display callback: must not open row 20's "menu-20".
            p.menus.context.contextMenuInteraction(ix, willDisplayMenuFor: cfg, animator: nil)
            XCTAssertFalse(p.menus.isOpen(pop20), "late context menu display must not mark row 20's differently named popover open")
            waitForMainQueue()
            XCTAssertFalse(toggleEvents.contains { $0.hasPrefix("22:") }, "row 20 receives no toggle event from adopted context menu")
            p.menus.context.contextMenuInteraction(ix, willEndFor: cfg, animator: nil)
        }
    }

    /// Reviewer A #4, Reviewer B #1 & #2: rows without custom menu overlays keep `origin/main`'s
    /// parking behavior after showPopover/hidePopover, after opening and dismissing a native button's
    /// alertdialog, after dialog-sheet focus capture, and around an open native pull-down heavy leaf.
    func testNativeRowsAndDialogFocusStillParkAsOnMain() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "dialog sheet and alert presentation require a window scene")
        }

        // A4: native-only row whose popover was opened via showPopover and closed via hidePopover still parks.
        do {
            func popRow(_ base: Int, y: Double) -> [[String: Any]] {
                [
                    ["op": "create", "id": base, "kind": "view"],
                    ["op": "create", "id": base + 1, "kind": "view", "props": ["popover": "auto", "id": "tip-\(base)"]],
                    ["op": "create", "id": base + 2, "kind": "text", "props": ["text": "Tip \(base)"]],
                    ["op": "children", "id": base, "ids": [base + 1]],
                    ["op": "children", "id": base + 1, "ids": [base + 2]],
                    ["op": "frame", "id": base, "x": 0.0, "y": y, "w": 300.0, "h": 44.0],
                    ["op": "frame", "id": base + 1, "x": 0.0, "y": 0.0, "w": 120.0, "h": 30.0],
                    ["op": "frame", "id": base + 2, "x": 0.0, "y": 0.0, "w": 120.0, "h": 30.0],
                ]
            }
            let p = listFixture(popRow(10, y: 0), root: 10)
            defer { p.menus.reset() }
            let row10 = try XCTUnwrap(p.views[10])
            p.menus.action("showPopover", ["tip-10"])
            p.menus.action("hidePopover", ["tip-10"])
            p.apply(wireBatch([collections([(20, 20)])] + destroy([10, 11, 12]) + popRow(20, y: 44)
                + [["op": "children", "id": 1, "ids": [20]]]))
            XCTAssertEqual(p.pool.parks, 1, "native-only row parks after showPopover/hidePopover")
            XCTAssertEqual(p.pool.takes, 1)
            XCTAssertTrue(p.views[20] === row10)
        }

        // B1a: native button opens alertdialog, dismisses it, retires -> row still parks.
        do {
            func nativeAlertRow(_ base: Int, y: Double) -> [[String: Any]] {
                [
                    ["op": "create", "id": base, "kind": "view"],
                    ["op": "create", "id": base + 1, "kind": "control", "handlers": ["press"],
                     "props": ["type": "button", "accessibilityLabel": "Ask \(base)", "popovertarget": "dlg-\(base)"],
                     "style": ["appearance": "auto", "text_color": [0, 0, 0, 255]]],
                    ["op": "create", "id": base + 2, "kind": "view",
                     "props": ["popover": "auto", "id": "dlg-\(base)", "accessibilityRole": "alertdialog"]],
                    ["op": "create", "id": base + 3, "kind": "button", "handlers": ["press"],
                     "props": ["popovertarget": "dlg-\(base)", "popovertargetaction": "hide", "accessibilityLabel": "OK"]],
                    ["op": "create", "id": base + 4, "kind": "text", "props": ["text": "OK"]],
                    ["op": "children", "id": base, "ids": [base + 1, base + 2]],
                    ["op": "children", "id": base + 2, "ids": [base + 3]],
                    ["op": "children", "id": base + 3, "ids": [base + 4]],
                    ["op": "frame", "id": base, "x": 0.0, "y": y, "w": 300.0, "h": 44.0],
                    ["op": "frame", "id": base + 1, "x": 0.0, "y": 0.0, "w": 80.0, "h": 44.0],
                    ["op": "frame", "id": base + 2, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
                    ["op": "frame", "id": base + 3, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
                    ["op": "frame", "id": base + 4, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
                ]
            }
            let p = Presenter()
            p.buttonFace = { _ in var f = ButtonFace(); f.title = "Ask"; return f }
            let (_, _, _) = hostedCustomFixture(scene: scene, ops: nativeAlertRow(10, y: 0), presenter: p)
            defer { p.menus.reset() }
            let row10 = try XCTUnwrap(p.views[10])
            XCTAssertTrue(p.menus.openConfirmation(from: p.views[11], popover: try XCTUnwrap(p.views[12]), modal: false, dispatchPress: false))
            p.menus.action("hidePopover", ["dlg-10"])
            waitFor("alert dismissed") { p.menus.confirmation == nil }
            p.apply(wireBatch([collections([(20, 20)])] + destroy(Array(10...14)) + nativeAlertRow(20, y: 44)
                + [["op": "children", "id": 1, "ids": [20]]]))
            XCTAssertEqual(p.pool.parks, 1, "row with native alert button parks after alert closes")
            XCTAssertEqual(p.pool.takes, 1)
            XCTAssertTrue(p.views[20] === row10)
        }

        // B1b: non-field node in a virtualized row held focus when a dialog sheet opened, then closed -> row parks.
        do {
            func focusRow(_ base: Int, y: Double) -> [[String: Any]] {
                [
                    ["op": "create", "id": base, "kind": "view"],
                    ["op": "create", "id": base + 1, "kind": "button", "handlers": ["press"],
                     "props": ["accessibilityLabel": "Row \(base)"]],
                    ["op": "children", "id": base, "ids": [base + 1]],
                    ["op": "frame", "id": base, "x": 0.0, "y": y, "w": 300.0, "h": 44.0],
                    ["op": "frame", "id": base + 1, "x": 0.0, "y": 0.0, "w": 100.0, "h": 44.0],
                ]
            }
            let dlgOps: [[String: Any]] = [
                ["op": "create", "id": 500, "kind": "view", "props": ["id": "sheet-b1", "semanticTag": "dialog"]],
                ["op": "create", "id": 501, "kind": "text", "props": ["text": "Sheet"]],
                ["op": "children", "id": 500, "ids": [501]],
                ["op": "frame", "id": 500, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
                ["op": "frame", "id": 501, "x": 0.0, "y": 0.0, "w": 200.0, "h": 40.0],
            ]
            let (p, _, _) = hostedCustomFixture(scene: scene, ops: dlgOps + focusRow(10, y: 0), roots: [1, 500], listChildren: [10])
            defer { p.menus.reset() }
            let row10 = try XCTUnwrap(p.views[10]), btn10 = try XCTUnwrap(p.views[11])
            XCTAssertTrue(btn10.becomeFirstResponder())
            p.menus.showModal("sheet-b1")
            waitFor("sheet opens") { p.dialogs.isOpen(p.views[500]!) && !p.dialogs.inTransition }
            p.menus.closeModal("sheet-b1")
            waitFor("sheet closes") { !p.dialogs.inTransition && p.dialogs.top == nil }
            _ = btn10.resignFirstResponder()
            p.apply(wireBatch([collections([(20, 20)])] + destroy([10, 11]) + focusRow(20, y: 44)
                + [["op": "children", "id": 1, "ids": [20]]]))
            XCTAssertEqual(p.pool.parks, 1, "row whose non-field node held focus when a dialog sheet opened still parks")
            XCTAssertEqual(p.pool.takes, 1)
            XCTAssertTrue(p.views[20] === row10)
        }

        // B2: row with a label and an open native pull-down retires -> native pull-down goes as heavy leaf
        // while the label and row still park, matching `origin/main`.
        do {
            let p = Presenter()
            defer { p.menus.reset() }
            window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 600))
            p.viewport.frame = window.bounds; window.addSubview(p.viewport); window.makeKeyAndVisible()
            p.buttonFace = { _ in var f = ButtonFace(); f.title = "Menu"; return f }
            let ops: [[String: Any]] = [
                collections([(10, 10)]),
                ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
                ["op": "create", "id": 10, "kind": "view"],
                ["op": "create", "id": 11, "kind": "text", "props": ["text": "Label 10"]],
                ["op": "create", "id": 12, "kind": "control", "handlers": ["press"],
                 "props": ["type": "button", "accessibilityLabel": "Menu", "popovertarget": "m10"],
                 "style": ["appearance": "auto", "text_color": [0, 0, 0, 255]]],
                ["op": "create", "id": 13, "kind": "view", "props": ["popover": "auto", "id": "m10", "accessibilityRole": "menu"]],
                ["op": "create", "id": 14, "kind": "button", "handlers": ["press"], "props": ["popovertarget": "m10", "popovertargetaction": "hide"]],
                ["op": "children", "id": 10, "ids": [11, 12, 13]],
                ["op": "children", "id": 13, "ids": [14]],
                ["op": "children", "id": 1, "ids": [10]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
                ["op": "content", "id": 1, "w": 300.0, "h": 2000.0],
                ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 300.0, "h": 44.0],
                ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 120.0, "h": 44.0],
                ["op": "frame", "id": 12, "x": 200.0, "y": 0.0, "w": 80.0, "h": 44.0],
                ["op": "frame", "id": 13, "x": 0.0, "y": 0.0, "w": 120.0, "h": 44.0],
                ["op": "frame", "id": 14, "x": 0.0, "y": 0.0, "w": 120.0, "h": 44.0],
            ]
            p.apply(wireBatch(ops))
            let row10 = try XCTUnwrap(p.views[10])
            let native = try XCTUnwrap(p.controls.controls[12] as? NativeButtonIOS)
            let ix = try XCTUnwrap(native.contextMenuInteraction)
            let cfg = try XCTUnwrap(native.contextMenuInteraction(ix, configurationForMenuAtLocation: .zero))
            native.contextMenuInteraction(ix, willDisplayMenuFor: cfg, animator: nil)
            p.apply(wireBatch([collections([])] + destroy(Array(10...14)) + [["op": "children", "id": 1, "ids": []]]))
            XCTAssertEqual(p.pool.parks, 1, "row parks around open native pull-down heavy leaf")
            XCTAssertEqual(p.pool.leavesDropped["control"], 1)
            XCTAssertTrue(p.pool.isParked(row10))
        }
    }

    /// Reviewer A #5: an untouched custom menu beside an idle carousel parks and reuses both the row
    /// and its inner cards; a touched menu or moving carousel still prevents parking.
    func testUntouchedCustomMenuBesideIdleCarouselParksAndReusesCards() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        func menuCarouselRow(_ base: Int, y: Double) -> [[String: Any]] {
            var ops = customMenuRowOps(base, y: y)
            ops += [
                ["op": "create", "id": base + 6, "kind": "scroll", "style": ["overflow_x": "scroll"]],
                ["op": "create", "id": base + 7, "kind": "view"],
                ["op": "create", "id": base + 8, "kind": "text", "props": ["text": "Card \(base)"]],
                ["op": "children", "id": base + 7, "ids": [base + 8]],
                ["op": "children", "id": base + 6, "ids": [base + 7]],
                ["op": "children", "id": base, "ids": [base + 1, base + 2, base + 6]],
                ["op": "frame", "id": base + 6, "x": 0.0, "y": 0.0, "w": 200.0, "h": 50.0],
                ["op": "frame", "id": base + 7, "x": 0.0, "y": 0.0, "w": 100.0, "h": 50.0],
                ["op": "frame", "id": base + 8, "x": 0.0, "y": 0.0, "w": 100.0, "h": 20.0],
                ["op": "content", "id": base + 6, "w": 500.0, "h": 50.0],
            ]
            return ops
        }
        let p = listFixture(menuCarouselRow(10, y: 0), root: 10)
        defer { p.menus.reset() }
        let row10 = try XCTUnwrap(p.views[10]), card10 = try XCTUnwrap(p.views[17])
        p.apply(wireBatch([collections([(20, 20)])] + destroy(Array(10...18)) + menuCarouselRow(20, y: 60)
            + [["op": "children", "id": 1, "ids": [20]]]))
        XCTAssertEqual(p.pool.parks, 2, "idle menu + carousel row and its card both park")
        XCTAssertEqual(p.pool.takes, 2)
        XCTAssertTrue(p.views[20] === row10 && p.views[27] === card10)
        XCTAssertNotNil(p.views[21]?.subviews.compactMap { $0 as? MenuButton }.first)

        // Touch row 20's menu -> must not park on next retirement.
        let btn20 = try XCTUnwrap(p.views[21]?.subviews.compactMap { $0 as? MenuButton }.first)
        _ = btn20.contextMenuInteraction(try XCTUnwrap(btn20.contextMenuInteraction), configurationForMenuAtLocation: .zero)
        p.apply(wireBatch([collections([(30, 30)])] + destroy(Array(20...28)) + menuCarouselRow(30, y: 120)
            + [["op": "children", "id": 1, "ids": [30]]]))
        XCTAssertEqual(p.pool.parks, 2, "touched menu beside carousel must not park")
        XCTAssertFalse(p.views[30] === row10)
    }

    /// Reviewer A (round 11) #1, #2, #3: target retargeting during press, dialog-sheet focus
    /// restoration, and shared context-menu item opener anchoring must validate `NodeView.incarnation`
    /// so parking and reusing an untouched custom-menu row never leaks into the replacement row.
    func testRetargetedConfirmationDialogFocusAndMenuItemOpenerValidateIncarnation() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "presenting confirmations and dialog sheets requires a window scene")
        }

        // #1: External button's press handler replaces row 10's alert with a same-named
        // `role="menu"` in row 20 (reusing the alert's NodeView) and calls `showPopover`.
        do {
            func rowWithPopover(_ base: Int, y: Double, role: String) -> [[String: Any]] {
                var ops = customMenuRowOps(base, y: y)
                ops += [
                    ["op": "create", "id": base + 6, "kind": "view", "handlers": ["toggle"],
                     "props": ["popover": "auto", "id": "shared-pop", "accessibilityRole": role]],
                    ["op": "create", "id": base + 7, "kind": "button", "handlers": ["press"],
                     "props": ["popovertarget": "shared-pop", "popovertargetaction": "hide", "accessibilityLabel": "Act \(base)"]],
                    ["op": "create", "id": base + 8, "kind": "text", "props": ["text": "Act \(base)"]],
                    ["op": "children", "id": base + 6, "ids": [base + 7]],
                    ["op": "children", "id": base + 7, "ids": [base + 8]],
                    ["op": "children", "id": base, "ids": [base + 1, base + 2, base + 6]],
                    ["op": "frame", "id": base + 6, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
                    ["op": "frame", "id": base + 7, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
                    ["op": "frame", "id": base + 8, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
                ]
                return ops
            }
            let extOps: [[String: Any]] = [
                ["op": "create", "id": 2, "kind": "button", "handlers": ["press"],
                 "props": ["popovertarget": "shared-pop", "popovertargetaction": "show", "accessibilityLabel": "External"],
                 "style": ["appearance": "none"]],
                ["op": "create", "id": 3, "kind": "text", "props": ["text": "External"]],
                ["op": "children", "id": 2, "ids": [3]],
                ["op": "frame", "id": 2, "x": 0.0, "y": 320.0, "w": 160.0, "h": 44.0],
                ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 160.0, "h": 44.0],
            ]
            let (p, _, _) = hostedCustomFixture(scene: scene, ops: extOps + rowWithPopover(10, y: 0, role: "alertdialog"), roots: [1, 2], listChildren: [10])
            defer { p.menus.reset() }
            let alert10 = try XCTUnwrap(p.views[16])
            p.onPress = { id in
                guard id == 2 else { return }
                p.apply(wireBatch([self.collections([(20, 20)])] + self.destroy(Array(10...18))
                    + rowWithPopover(20, y: 60, role: "menu")
                    + [["op": "children", "id": 1, "ids": [20]]]))
                p.menus.action("showPopover", ["shared-pop"])
            }
            let opened = p.menus.openConfirmation(from: p.views[2], popover: alert10, modal: false)
            let menu20 = try XCTUnwrap(p.views[26])
            XCTAssertEqual(p.pool.parks, 1, "untouched custom-menu row 10 parks during press")
            XCTAssertEqual(p.pool.takes, 1, "row 20 reuses row 10's views")
            XCTAssertTrue(menu20 === alert10, "row 20's menu reuses row 10's alert NodeView")
            XCTAssertFalse(opened, "retargeted press must not present a confirmation over row 20's role=menu")
            XCTAssertNil(p.menus.confirmation, "no confirmation alert may be presented over row 20's menu")
            XCTAssertTrue(p.menus.agentOpen[menu20.id]?.popover === menu20, "row 20's showPopover menu stays open")
        }

        // #2: Focus button 11 in an untouched custom-menu row, open a dialog sheet, replace row 10
        // with row 20 while the sheet is open, then close the sheet: button 21 must not gain focus.
        do {
            let dlgOps: [[String: Any]] = [
                ["op": "create", "id": 500, "kind": "view", "props": ["id": "sheet-r11", "semanticTag": "dialog"]],
                ["op": "create", "id": 501, "kind": "text", "props": ["text": "Sheet"]],
                ["op": "children", "id": 500, "ids": [501]],
                ["op": "frame", "id": 500, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
                ["op": "frame", "id": 501, "x": 0.0, "y": 0.0, "w": 200.0, "h": 40.0],
            ]
            let (p, _, _) = hostedCustomFixture(scene: scene, ops: dlgOps + customMenuRowOps(10, y: 0), roots: [1, 500], listChildren: [10])
            defer { p.menus.reset() }
            let btn11 = try XCTUnwrap(p.views[11])
            XCTAssertTrue(btn11.becomeFirstResponder())
            XCTAssertTrue(p.focusedNode === btn11)

            // Unreplaced row: closing the sheet still restores first responder to button 11.
            p.menus.showModal("sheet-r11")
            waitFor("sheet opens (unreplaced)") { p.dialogs.isOpen(p.views[500]!) && !p.dialogs.inTransition }
            XCTAssertFalse(btn11.isFirstResponder)
            p.menus.closeModal("sheet-r11")
            waitFor("sheet closes (unreplaced)") { !p.dialogs.inTransition && p.dialogs.top == nil }
            XCTAssertTrue(btn11.isFirstResponder, "closing sheet restores focus when original row stayed live")

            // Replaced row: parking and reusing button 11 as button 21 must not focus button 21.
            p.menus.showModal("sheet-r11")
            waitFor("sheet opens (replaced)") { p.dialogs.isOpen(p.views[500]!) && !p.dialogs.inTransition }
            XCTAssertFalse(btn11.isFirstResponder)
            p.apply(wireBatch([collections([(20, 20)])] + destroy(Array(10...15)) + customMenuRowOps(20, y: 60)
                + [["op": "children", "id": 1, "ids": [20]]]))
            let btn21 = try XCTUnwrap(p.views[21])
            XCTAssertEqual(p.pool.parks, 1)
            XCTAssertEqual(p.pool.takes, 1)
            XCTAssertTrue(btn21 === btn11, "button 21 reused button 11's NodeView")

            p.menus.closeModal("sheet-r11")
            waitFor("sheet closes (replaced)") { !p.dialogs.inTransition && p.dialogs.top == nil }
            XCTAssertFalse(btn21.isFirstResponder, "closing dialog sheet must not focus replacement row's button 21")
            XCTAssertNil(p.focusedNode, "no node should hold focus after focused row was replaced")

            // Dialog sheet source also validates incarnation: reusing row 20 as row 30 clears source.
            let row20 = try XCTUnwrap(p.views[20]), sheet = try XCTUnwrap(p.views[500])
            XCTAssertTrue(p.menus.openConfirmation(from: row20, popover: sheet, modal: true, dispatchPress: false))
            waitFor("sheet opens from row 20") { p.dialogs.isOpen(sheet) && !p.dialogs.inTransition }
            XCTAssertEqual(p.dialogs.observation?["source"] as? Int, 20)
            p.apply(wireBatch([collections([(30, 30)])] + destroy(Array(20...25)) + customMenuRowOps(30, y: 120)
                + [["op": "children", "id": 1, "ids": [30]]]))
            XCTAssertTrue(p.views[30] === row20)
            XCTAssertTrue(p.dialogs.observation?["source"] is NSNull, "dialog sheet source clears when row 20 is reused as row 30")
            p.menus.closeModal("sheet-r11")
            waitFor("sheet closes (source replaced)") { !p.dialogs.inTransition && p.dialogs.top == nil }
        }

        // #3: Open a shared context menu from row 10; choose an item whose press handler replaces
        // row 10 with row 20 and whose target is a Details popover. Details must not anchor to row 20.
        do {
            func ctxRow(_ base: Int, y: Double) -> [[String: Any]] {
                var ops = customMenuRowOps(base, y: y)
                ops[0]["props"] = ["testId": "row-\(base)", "contextPopover": "shared-ctx"]
                return ops
            }
            let extOps: [[String: Any]] = [
                ["op": "create", "id": 300, "kind": "view", "props": ["popover": "auto", "id": "shared-ctx", "accessibilityRole": "menu"]],
                ["op": "create", "id": 301, "kind": "button", "handlers": ["press"],
                 "props": ["popovertarget": "details-pop", "accessibilityLabel": "Details"]],
                ["op": "create", "id": 302, "kind": "text", "props": ["text": "Details"]],
                ["op": "children", "id": 300, "ids": [301]],
                ["op": "children", "id": 301, "ids": [302]],
                ["op": "frame", "id": 300, "x": 0.0, "y": 0.0, "w": 160.0, "h": 44.0],
                ["op": "frame", "id": 301, "x": 0.0, "y": 0.0, "w": 160.0, "h": 44.0],
                ["op": "frame", "id": 302, "x": 0.0, "y": 0.0, "w": 160.0, "h": 44.0],
                ["op": "create", "id": 400, "kind": "view", "props": ["popover": "auto", "id": "details-pop"]],
                ["op": "create", "id": 401, "kind": "text", "props": ["text": "Row details"]],
                ["op": "children", "id": 400, "ids": [401]],
                ["op": "frame", "id": 400, "x": 0.0, "y": 0.0, "w": 200.0, "h": 80.0],
                ["op": "frame", "id": 401, "x": 0.0, "y": 0.0, "w": 200.0, "h": 40.0],
            ]
            let (p, _, _) = hostedCustomFixture(scene: scene, ops: extOps + ctxRow(10, y: 0), roots: [1, 300, 400], listChildren: [10])
            defer { p.menus.reset() }
            let row10 = try XCTUnwrap(p.views[10]), detailsPop = try XCTUnwrap(p.views[400])
            let ix = try XCTUnwrap(row10.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)
            let cfg = try XCTUnwrap(p.menus.context.contextMenuInteraction(ix, configurationForMenuAtLocation: .zero))
            let open = try XCTUnwrap(p.menus.context.open)
            let builtMenu = try XCTUnwrap(p.menus.context.menu(open))
            let detailsAction = try XCTUnwrap(actions(in: builtMenu).first { $0.title == "Details" })
            p.menus.context.contextMenuInteraction(ix, willDisplayMenuFor: cfg, animator: nil)
            p.menus.context.contextMenuInteraction(ix, willEndFor: cfg, animator: nil)

            p.onPress = { id in
                guard id == 301 else { return }
                p.apply(wireBatch([self.collections([(20, 20)])] + self.destroy(Array(10...15)) + ctxRow(20, y: 60)
                    + [["op": "children", "id": 1, "ids": [20]]]))
            }
            detailsAction.performWithSender(nil, target: nil)
            waitForMainQueue()

            let row20 = try XCTUnwrap(p.views[20])
            XCTAssertEqual(p.pool.parks, 1)
            XCTAssertEqual(p.pool.takes, 1)
            XCTAssertTrue(row20 === row10, "row 20 reused row 10's NodeView")
            XCTAssertTrue(p.menus.isOpen(detailsPop), "Details popover still opens")
            XCTAssertNil(p.menus.agentOpen[detailsPop.id]?.source, "Details popover must not anchor to replacement row 20")
            XCTAssertTrue(p.menus.observation()?["source"] is NSNull, "Details observation must not report row 20 as source")

            // Positive control: when row 20 stays live, choosing Details anchors to row 20.
            p.menus.action("hidePopover", ["details-pop"])
            p.onPress = nil
            let ix20 = try XCTUnwrap(row20.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)
            let cfg20 = try XCTUnwrap(p.menus.context.contextMenuInteraction(ix20, configurationForMenuAtLocation: .zero))
            let open20 = try XCTUnwrap(p.menus.context.open)
            let builtMenu20 = try XCTUnwrap(p.menus.context.menu(open20))
            let detailsAction20 = try XCTUnwrap(actions(in: builtMenu20).first { $0.title == "Details" })
            p.menus.context.contextMenuInteraction(ix20, willDisplayMenuFor: cfg20, animator: nil)
            p.menus.context.contextMenuInteraction(ix20, willEndFor: cfg20, animator: nil)
            detailsAction20.performWithSender(nil, target: nil)
            waitForMainQueue()
            XCTAssertTrue(p.menus.isOpen(detailsPop))
            XCTAssertEqual(p.menus.agentOpen[detailsPop.id]?.source, 20, "Details anchors to live opener when row was not replaced")
        }
    }

    /// Reviewer A (round 18) #1: pressing Enter on row 10's focused custom menu button runs its
    /// `key` handler synchronously. If that handler moves focus outside the list and replaces row 10
    /// with same-shaped row 20 without preventing default, neither hardware `pressesBegan` nor the
    /// agent's keyboard path may run row 20's press, menu activation, or `keyup` on the reused button.
    func testKeyboardActivationValidatesIncarnationAcrossKeyHandler() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "focusing a custom menu button requires a key window scene")
        }
        func keyRow(_ base: Int, y: Double) -> [[String: Any]] {
            var ops = customMenuRowOps(base, y: y)
            ops[1]["handlers"] = ["press", "key", "keyup"]
            return ops
        }
        let outsideOps: [[String: Any]] = [
            ["op": "create", "id": 300, "kind": "button",
             "props": ["tabIndex": "0", "accessibilityLabel": "Outside"]],
            ["op": "frame", "id": 300, "x": 0.0, "y": 320.0, "w": 120.0, "h": 40.0],
        ]

        // Hardware keyboard path (`NodeView.pressesBegan` / `pressesEnded`).
        do {
            let (p, _, _) = hostedCustomFixture(scene: scene, ops: outsideOps + keyRow(10, y: 0), roots: [1, 300])
            defer { p.menus.reset() }
            let btn11 = try XCTUnwrap(p.views[11]), outside = try XCTUnwrap(p.views[300])
            XCTAssertTrue(btn11.becomeFirstResponder())
            XCTAssertTrue(p.focusedNode === btn11)

            var pressed: [UInt32] = [], keyUps: [UInt32] = []
            p.onPress = { pressed.append($0) }
            p.onKey = { [weak self, weak p, weak outside] id, press in
                if press.up { keyUps.append(id); return }
                guard let self, let p, let outside, id == 11 else { return }
                XCTAssertTrue(outside.becomeFirstResponder())
                p.apply(wireBatch([self.collections([(20, 20)])] + self.destroy(Array(10...15))
                    + keyRow(20, y: 60) + [["op": "children", "id": 1, "ids": [20]]]))
            }

            let enter = TestPress("\r", .keyboardReturnOrEnter)
            btn11.pressesBegan([enter], with: nil)
            btn11.pressesEnded([enter], with: nil)
            let btn21 = try XCTUnwrap(p.views[21]), pop22 = try XCTUnwrap(p.views[22])
            XCTAssertEqual(p.pool.parks, 1, "row 10 parked after moving focus outside")
            XCTAssertEqual(p.pool.takes, 1)
            XCTAssertTrue(btn21 === btn11, "row 20 reused row 10's parked button")
            XCTAssertEqual(pressed, [], "hardware Enter on row 10 must not dispatch row 20's press")
            XCTAssertFalse(p.menus.isOpen(pop22), "hardware Enter on row 10 must not open row 20's menu")
            XCTAssertEqual(keyUps, [], "hardware Enter release must not dispatch keyup to row 20")

            // Positive control: unreplaced row 20 still presses and opens its menu on Enter.
            XCTAssertTrue(btn21.becomeFirstResponder())
            btn21.pressesBegan([enter], with: nil)
            btn21.pressesEnded([enter], with: nil)
            XCTAssertEqual(pressed, [21])
            XCTAssertTrue(p.menus.isOpen(pop22))
        }

        // Agent keyboard path (`Agent.type(["id": ..., "key": "Enter"])`).
        do {
            let session = ExactApp.shared.makeSession(label: "pool-agent-key")
            defer { session.destroy() }
            let (p, _, _) = hostedCustomFixture(scene: scene, ops: outsideOps + keyRow(10, y: 0),
                                                roots: [1, 300], presenter: session.presenter)
            defer { p.menus.reset() }
            let agent = Agent(session: session)
            let btn11 = try XCTUnwrap(p.views[11]), outside = try XCTUnwrap(p.views[300])
            XCTAssertTrue(btn11.becomeFirstResponder())

            var pressed: [UInt32] = [], keyUps: [UInt32] = []
            p.onPress = { pressed.append($0) }
            p.onKey = { [weak self, weak p, weak outside] id, press in
                if press.up { keyUps.append(id); return }
                guard let self, let p, let outside, id == 11 else { return }
                XCTAssertTrue(outside.becomeFirstResponder())
                p.apply(wireBatch([self.collections([(20, 20)])] + self.destroy(Array(10...15))
                    + keyRow(20, y: 60) + [["op": "children", "id": 1, "ids": [20]]]))
            }

            let reply = agent.type(["id": 11, "key": "Enter"])
            XCTAssertNil(reply["error"])
            let btn21 = try XCTUnwrap(p.views[21]), pop22 = try XCTUnwrap(p.views[22])
            XCTAssertEqual(p.pool.parks, 1, "row 10 parked during agent key handler")
            XCTAssertEqual(p.pool.takes, 1)
            XCTAssertTrue(btn21 === btn11, "row 20 reused row 10's parked button")
            XCTAssertEqual(reply["typed"] as? Int, 11, "agent reply keeps original target id")
            XCTAssertEqual(pressed, [], "agent Enter on row 10 must not dispatch row 20's press")
            XCTAssertFalse(p.menus.isOpen(pop22), "agent Enter on row 10 must not open row 20's menu")
            XCTAssertEqual(keyUps, [], "agent Enter release must not dispatch keyup to row 20")

            // Positive control: unreplaced row 20 still presses and opens its menu via agent key.
            XCTAssertNil(agent.type(["id": 21, "key": "Enter"])["error"])
            XCTAssertEqual(pressed, [21])
            XCTAssertTrue(p.menus.isOpen(pop22))
            XCTAssertEqual(keyUps, [21])
        }
    }

    /// Reviewer A (round 18) #2: retaining a custom-menu row's `ParagraphAccessibility` action
    /// summary across pool reuse must not query or invoke the replacement row's `aria-actions`.
    func testRetainedAccessibilitySummaryDoesNotLeakAcrossPoolReuse() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "custom menu row fixture uses a hosted window scene")
        }
        func actionRow(_ base: Int, y: Double) -> [[String: Any]] {
            var ops = customMenuRowOps(base, y: y)
            ops[0]["props"] = ["testId": "row-\(base)", "accessibilityActions": "delete-\(base)"]
            ops += [
                ["op": "create", "id": base + 6, "kind": "button", "handlers": ["press"],
                 "props": ["id": "delete-\(base)", "accessibilityLabel": "Delete \(base)"]],
                ["op": "children", "id": base, "ids": [base + 1, base + 2, base + 6]],
                ["op": "frame", "id": base + 6, "x": 180.0, "y": 10.0, "w": 44.0, "h": 44.0],
            ]
            return ops
        }
        let (p, _, _) = hostedCustomFixture(scene: scene, ops: actionRow(10, y: 0))
        defer { p.menus.reset() }
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }

        let row10 = try XCTUnwrap(p.views[10])
        let summary10 = try XCTUnwrap(row10.accessibilityElements?.compactMap { $0 as? ParagraphAccessibility }.first)
        XCTAssertEqual(summary10.inspectionViewId, 10)
        XCTAssertEqual(summary10.accessibilityCustomActions?.map(\.name), ["Delete 10"])

        p.apply(wireBatch([collections([(20, 20)])] + destroy([10, 11, 12, 13, 14, 15, 16])
            + actionRow(20, y: 60) + [["op": "children", "id": 1, "ids": [20]]]))
        let row20 = try XCTUnwrap(p.views[20])
        XCTAssertEqual(p.pool.parks, 1)
        XCTAssertEqual(p.pool.takes, 1)
        XCTAssertTrue(row20 === row10, "row 20 reused row 10's parked view")

        // The retained summary from row 10 must offer neither row 20's identity nor its actions.
        XCTAssertNil(summary10.inspectionViewId, "retained summary must not report row 20's node id")
        let staleActions = summary10.accessibilityCustomActions ?? []
        XCTAssertTrue(staleActions.isEmpty, "retained summary must not offer row 20's actions: \(staleActions.map(\.name))")
        for action in staleActions { _ = action.actionHandler?(action) }
        XCTAssertEqual(pressed, [], "retained summary must not invoke row 20's Delete action")

        // Positive control: row 20's fresh summary offers and invokes Delete 20.
        let summary20 = try XCTUnwrap(row20.accessibilityElements?.compactMap { $0 as? ParagraphAccessibility }.first)
        XCTAssertFalse(summary20 === summary10)
        XCTAssertEqual(summary20.inspectionViewId, 20)
        let delete20 = try XCTUnwrap(summary20.accessibilityCustomActions?.first { $0.name == "Delete 20" })
        XCTAssertEqual(delete20.actionHandler?(delete20), true)
        XCTAssertEqual(pressed, [26])
    }

    /// Reviewer A (round 18) #3: tapping a non-control part of a custom-menu row inside a zoomable
    /// scroller defers the single tap across `ScrollZoom.doubleTapWait`. Replacing the row during
    /// that interval must not dispatch row 20's press when the deferred tap runs.
    func testDeferredSingleTapInZoomableScrollerValidatesIncarnation() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "zoomable scroller fixture uses a hosted window scene")
        }
        func tapRow(_ base: Int, y: Double) -> [[String: Any]] {
            var ops = customMenuRowOps(base, y: y)
            ops[0]["handlers"] = ["press"]
            ops += [
                ["op": "create", "id": base + 6, "kind": "text", "props": ["text": "Item \(base)"]],
                ["op": "children", "id": base, "ids": [base + 6, base + 1, base + 2]],
                ["op": "frame", "id": base + 6, "x": 10.0, "y": 10.0, "w": 160.0, "h": 40.0],
            ]
            return ops
        }
        let p = Presenter()
        let controller = UIViewController()
        let hosted = UIWindow(windowScene: scene)
        hosted.frame = CGRect(x: 0, y: 0, width: 400, height: 600)
        hosted.rootViewController = controller
        hosted.makeKeyAndVisible()
        p.viewport.frame = controller.view.bounds
        controller.view.addSubview(p.viewport)
        window = hosted
        defer { p.menus.reset() }

        p.apply(wireBatch([collections([(10, 10)]),
            ["op": "create", "id": 2, "kind": "scroll",
             "style": ["overflow_x": "auto", "overflow_y": "auto", "min_zoom": 1, "max_zoom": 4]],
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]]]
            + tapRow(10, y: 0)
            + [["op": "children", "id": 1, "ids": [10]],
               ["op": "children", "id": 2, "ids": [1]],
               ["op": "roots", "ids": [2]],
               ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
               ["op": "content", "id": 2, "w": 300.0, "h": 300.0],
               ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
               ["op": "content", "id": 1, "w": 300.0, "h": 2000.0]]))

        let zoom = try XCTUnwrap(p.views[2]?.extras?.zoom, "outer scroller installed zoom")
        XCTAssertEqual(zoom.doubleTap?.isEnabled, true)
        let row10 = try XCTUnwrap(p.views[10]), text16 = try XCTUnwrap(p.views[16])
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }

        let tap10 = TestTouch(text16)
        text16.touchesBegan([tap10], with: nil)
        text16.touchesEnded([tap10], with: nil)
        XCTAssertNotNil(zoom.heldPress, "single tap on non-control row content waits on double-tap window")
        XCTAssertEqual(pressed, [])

        // Replace row 10 with same-shaped row 20 before the double-tap window elapses.
        p.apply(wireBatch([collections([(20, 20)])] + destroy([10, 11, 12, 13, 14, 15, 16])
            + tapRow(20, y: 60) + [["op": "children", "id": 1, "ids": [20]]]))
        let row20 = try XCTUnwrap(p.views[20]), text26 = try XCTUnwrap(p.views[26])
        XCTAssertEqual(p.pool.parks, 1)
        XCTAssertEqual(p.pool.takes, 1)
        XCTAssertTrue(row20 === row10, "row 20 reused row 10's parked view")
        XCTAssertTrue(text26 === text16, "row 20 reused row 10's parked text view")

        waitFor("deferred single tap window elapses") { zoom.heldPress == nil }
        waitForMainQueue()
        XCTAssertEqual(pressed, [], "deferred single tap from row 10 must not dispatch row 20's press")

        // Positive control: tapping unreplaced row 20 still dispatches row 20's press after the wait.
        let tap20 = TestTouch(text26)
        text26.touchesBegan([tap20], with: nil)
        text26.touchesEnded([tap20], with: nil)
        XCTAssertNotNil(zoom.heldPress)
        waitFor("row 20 deferred single tap runs") { zoom.heldPress == nil && pressed == [20] }
        XCTAssertEqual(pressed, [20])
    }
}
#endif
