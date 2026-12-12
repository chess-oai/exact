// LLP 1021 D2, LLP 1005 §3 (#2778): iOS reports MouseEvent.detail and
// MouseEvent.pointerType on presses from UITouch (and 0, "" on keyboard,
// accessibility, UIAction menu and UIAlertAction rows), and
// PointerEvent.isPrimary per window.
#if os(iOS)
import UIKit
import XCTest
@testable import ExactCore
@testable import ExactControls
@testable import ExactKit
@testable import ExactNavigation

final class EventRecordsIOSTests: XCTestCase {
    private final class MockTouch: UITouch {
        let target: UIView
        var point: CGPoint
        var mockPhase: UITouch.Phase = .began
        var mockTapCount: Int
        var mockType: UITouch.TouchType
        init(_ target: UIView, at point: CGPoint, tapCount: Int = 1, type: UITouch.TouchType = .direct) {
            self.target = target
            self.point = point
            self.mockTapCount = tapCount
            self.mockType = type
            super.init()
        }
        override var view: UIView? { target }
        override var window: UIWindow? { target.window }
        override var phase: UITouch.Phase { mockPhase }
        override var tapCount: Int { mockTapCount }
        override var type: UITouch.TouchType { mockType }
        override var timestamp: TimeInterval { ProcessInfo.processInfo.systemUptime }
        override func location(in view: UIView?) -> CGPoint { target.convert(point, to: view) }
        override func previousLocation(in view: UIView?) -> CGPoint { location(in: view) }
    }

    private final class MockEvent: UIEvent {
        var active: Set<UITouch>
        init(_ active: Set<UITouch>) { self.active = active; super.init() }
        override var allTouches: Set<UITouch>? { active }
    }

    private final class ReturnKey: UIKey {
        override var characters: String { "\r" }
        override var charactersIgnoringModifiers: String { "\r" }
        override var keyCode: UIKeyboardHIDUsage { .keyboardReturnOrEnter }
        override var modifierFlags: UIKeyModifierFlags { [] }
    }

    private final class ReturnPress: UIPress {
        private let value = ReturnKey()
        override var key: UIKey? { value }
    }

    private var session: ExactSession?
    private var window: UIWindow?

    override func tearDown() {
        session?.presenter.reset()
        session?.destroy()
        session = nil
        window?.isHidden = true
        window = nil
        super.tearDown()
    }

    private func boot(_ plan: String = "EVENT_RECORDS") throws -> ExactSession {
        let s = ExactApp.shared.makeSession(label: "event-records-ios")
        session = s
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
        let w = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 600))
        w.frame = CGRect(x: 0, y: 0, width: 400, height: 600)
        let host = UIViewController()
        w.rootViewController = host
        let view = ExactView(session: s)
        view.frame = w.bounds
        host.view.addSubview(view)
        w.makeKeyAndVisible()
        window = w
        XCTAssertNil(s.boot(plan: try fixturePlan(plan), size: w.bounds.size).error)
        view.layoutIfNeeded()
        waitForMainQueue()
        return s
    }

    private func node(_ s: ExactSession, _ testId: String) throws -> NodeView {
        try XCTUnwrap(s.presenter.views.values.first { $0.props["testId"] == testId }, testId)
    }

    private func log(_ s: ExactSession, _ testId: String) -> String {
        s.presenter.views.values.first { $0.props["testId"] == testId }?.props["text"] ?? ""
    }

    private func tap(_ view: UIView, tapCount: Int = 1, type: UITouch.TouchType = .direct) {
        let touch = MockTouch(view, at: CGPoint(x: view.bounds.midX, y: view.bounds.midY), tapCount: tapCount, type: type)
        view.touchesBegan([touch], with: nil)
        touch.mockPhase = .ended
        view.touchesEnded([touch], with: nil)
    }

    func testTouchDoubleTapPencilIndirectPointerKeyboardAccessibilityMenuAndAgentPressRecords() throws {
        let s = try boot()
        let custom = try node(s, "custom")
        let nativeNode = try node(s, "native")
        let nativeButton = try XCTUnwrap(s.presenter.controls.controls[nativeNode.id] as? NativeButtonIOS)
        let menu = try node(s, "row-menu")

        // Tap (1, touch), double tap's second (2, touch), pencil (1, pen), indirect pointer (1, mouse),
        // and a touch UIKit counts as no tap, whose 0 passes through.
        tap(custom, tapCount: 1, type: .direct)
        tap(custom, tapCount: 2, type: .direct)
        tap(custom, tapCount: 1, type: .pencil)
        tap(custom, tapCount: 1, type: .indirectPointer)
        tap(custom, tapCount: 0, type: .direct)

        // A native button's action with no touch, as VoiceOver sends it; then the agent's tap.
        nativeButton.sendActions(for: .primaryActionTriggered)
        let nativeReply = Agent(session: s).tap(["id": Int(nativeNode.id)])
        XCTAssertEqual(nativeReply["tapped"] as? Int, Int(nativeNode.id), "\(nativeReply)")
        waitForMainQueue()

        // Hardware keyboard Return on custom button.
        custom.pressesBegan([ReturnPress()], with: nil)

        // VoiceOver / accessibility activation.
        XCTAssertTrue(custom.accessibilityActivate())

        // UIAction menu row.
        let menuAction = try XCTUnwrap(s.presenter.menus.items(of: menu).first as? UIAction)
        menuAction.performWithSender(nil, target: nil)
        waitForMainQueue()

        // Agent tap stands for a touch press (1, touch).
        let reply = Agent(session: s).tap(["id": Int(custom.id)])
        XCTAssertEqual(reply["tapped"] as? Int, Int(custom.id), "\(reply)")
        waitForMainQueue()

        XCTAssertEqual(log(s, "press-log"), [
            "custom:1:touch",
            "custom:2:touch",
            "custom:1:pen",
            "custom:1:mouse",
            "custom:0:touch",
            "native:0:",
            "native:1:touch",
            "custom:0:",
            "custom:0:",
            "menu:0:",
            "custom:1:touch",
        ].joined(separator: ";") + ";")
    }

    func testAgentTapOnSubstitutedMenuRowReportsZeroDetailAndEmptyPointerType() throws {
        let s = try boot()
        let opener = try node(s, "opener")
        let customOpener = try node(s, "custom-opener")
        let menu = try node(s, "row-menu")
        let menuRow = try node(s, "menu-row")

        // Tapping an in-page pull-down opener through the agent stands in for UIKit's
        // UIDeferredMenuElement delivery: reports (0, "") while keeping tap coordinates,
        // and opens the painted menu with substitutesMenu == true.
        let openerReply = Agent(session: s).tap(["id": Int(opener.id)])
        XCTAssertEqual(openerReply["tapped"] as? Int, Int(opener.id), "\(openerReply)")
        let openerAt = try XCTUnwrap(openerReply["at"] as? [Double])
        XCTAssertTrue(s.presenter.menus.platformMenus.contains { $0.popover === menu })
        XCTAssertEqual(s.presenter.menus.agentOpen[menu.id]?.substitutesMenu, true)
        waitForMainQueue()

        // Tapping a row inside that substituted menu also reports (0, "") while keeping its coordinates.
        let menuReply = Agent(session: s).tap(["id": Int(menuRow.id)])
        XCTAssertEqual(menuReply["tapped"] as? Int, Int(menuRow.id), "\(menuReply)")
        let tappedAt = try XCTUnwrap(menuReply["at"] as? [Double])
        XCTAssertEqual(tappedAt.count, 2)
        XCTAssertGreaterThan(tappedAt[0], 0)
        XCTAssertGreaterThan(tappedAt[1], 0)

        // A custom pull-down opener (`appearance="none"`) opening the same menu also reports (0, "").
        s.presenter.menus.drop(menu.id)
        let customOpenerReply = Agent(session: s).tap(["id": Int(customOpener.id)])
        XCTAssertEqual(customOpenerReply["tapped"] as? Int, Int(customOpener.id), "\(customOpenerReply)")
        XCTAssertEqual(s.presenter.menus.agentOpen[menu.id]?.substitutesMenu, true)
        waitForMainQueue()

        // Control: a script-opened popover (`substitutesMenu == false`) is painted in production too,
        // so tapping its row reports (1, "touch").
        s.presenter.menus.drop(menu.id)
        s.presenter.menus.action("showPopover", ["row-menu"])
        XCTAssertEqual(s.presenter.menus.agentOpen[menu.id]?.substitutesMenu, false)
        waitForMainQueue()
        let paintedReply = Agent(session: s).tap(["id": Int(menuRow.id)])
        XCTAssertEqual(paintedReply["tapped"] as? Int, Int(menuRow.id), "\(paintedReply)")
        waitForMainQueue()

        XCTAssertEqual(log(s, "press-log"), ["opener:0:", "menu:0:", "custom-opener:0:", "menu:1:touch"].joined(separator: ";") + ";")
        let coords = log(s, "menu-coords").split(separator: ";").map(String.init)
        XCTAssertEqual(coords.count, 4, "\(coords)")
        let openerCoord = coords[0].split(separator: ",").compactMap { Double($0) }
        XCTAssertEqual(openerCoord.count, 2)
        XCTAssertEqual(openerCoord[0], openerAt[0], accuracy: 1.0)
        XCTAssertEqual(openerCoord[1], openerAt[1], accuracy: 1.0)
        let rowCoord = coords[1].split(separator: ",").compactMap { Double($0) }
        XCTAssertEqual(rowCoord.count, 2)
        XCTAssertEqual(rowCoord[0], tappedAt[0], accuracy: 1.0)
        XCTAssertEqual(rowCoord[1], tappedAt[1], accuracy: 1.0)
    }

    func testSubstitutedMenuConfirmationAndReentrantCheckboxActionReportNeutral() throws {
        guard UIApplication.shared.connectedScenes.first != nil else {
            throw missing("scene", "UIAlertController presentation and UIControl target-action require a hosted scene")
        }
        let s = try boot()
        let opener = try node(s, "opener")
        let menuConfirm = try node(s, "menu-confirm")
        let confirmCancel = try node(s, "confirm-cancel")
        let checkboxNode = try node(s, "checkbox")
        let checkbox = try XCTUnwrap(s.presenter.controls.controls[checkboxNode.id] as? ExactCheckbox)

        // A menu row that opens a confirmation inside a substituted menu reports (0, "").
        XCTAssertTrue(s.presenter.menus.openFromBar(opener))
        waitForMainQueue()
        let confirmReply = Agent(session: s).tap(["id": Int(menuConfirm.id)])
        XCTAssertEqual(confirmReply["tapped"] as? Int, Int(menuConfirm.id), "\(confirmReply)")
        waitFor("substituted menu confirmation opens", cap: 5) {
            s.presenter.menus.confirmation != nil && !s.presenter.menus.inTransition
        }
        XCTAssertEqual(Agent(session: s).tap(["id": Int(confirmCancel.id)])["tapped"] as? Int, Int(confirmCancel.id))
        waitFor("substituted menu confirmation closes", cap: 5) { s.presenter.menus.confirmation == nil }

        // A synchronous re-entrant eventless action during an agent checkbox tap reports (0, "").
        let original = s.presenter.onPress
        defer { s.presenter.onPress = original }
        var reentered = false
        s.presenter.onPress = { id in
            original?(id)
            guard id == checkboxNode.id, !reentered else { return }
            reentered = true
            checkbox.sendActions(for: .touchUpInside)
        }
        XCTAssertNotNil(Agent(session: s).tap(["id": Int(checkboxNode.id)])["tapped"])
        XCTAssertEqual(log(s, "press-log"), ["menu-confirm:0:", "checkbox:1:touch", "checkbox:0:"].joined(separator: ";") + ";")
    }

    /// The agent's tap on a header button the navigation bar shows reports
    /// what the item's press does, no touch: `--chrome platform` presses
    /// UIKit's item, and the agent's own chrome paints the button in its place.
    func testAgentTapOnAHeaderButtonTheBarShowsReportsNeutral() throws {
        let s = try boot("BAR_ITEM_WEIGHT"), p = s.presenter, agent = Agent(session: s)
        waitFor("the route's bar", cap: 30) { p.navigationHost.primaryNavigation?.topViewController is RouteController }
        let open = try node(s, "open")
        let route = try XCTUnwrap(p.navigationHost.primaryNavigation?.topViewController as? RouteController).node
        XCTAssertEqual(agent.agentPressInput(for: open, pressing: open), .neutral, "the painted button")
        XCTAssertEqual(agent.agentPressInput(for: route), PressInput(detail: 1, pointerType: "touch"), "a node in the page")
        var inputs: [PressInput?] = []
        let original = p.onPress
        defer { p.onPress = original }
        p.onPress = { inputs.append(p.pressInput); original?($0) }
        let reply = agent.tap(["id": Int(open.id)])
        XCTAssertNil(reply["error"], "\(reply)")
        waitFor("the bar item's press", cap: 5) { !inputs.isEmpty }
        XCTAssertEqual(inputs, [nil], "UIKit's item")
    }

    /// What UIKit's bars show in place of authored controls is pressed with no touch, whichever chrome
    /// draws it and whether or not it shows now: a sheet header's buttons, a bottom toolbar's, the root
    /// tabs, and a header button whose pull-down of plain buttons is UIKit's menu, whose rows are too.
    func testAgentTapOnWhatABarShowsInItsPlaceReportsNeutral() throws {
        let s = try boot("EVENT_RECORDS_BARS"), p = s.presenter, agent = Agent(session: s)
        waitFor("the route's bar", cap: 30) { p.navigationHost.primaryNavigation?.topViewController is RouteController }
        let sort = try node(s, "sort-home"), menu = try node(s, "sort-home-menu"), page = try node(s, "page-home"), invite = try node(s, "invite")
        func neutral(_ ids: [String]) throws { for id in ids { XCTAssertEqual(agent.agentPressInput(for: try node(s, id)), .neutral, id) } }
        XCTAssertTrue(p.menus.platformMenu(menu, from: sort), "a header button's pull-down of plain buttons is UIKit's menu")
        try neutral(["sort-home", "tool-home", "tab-home", "tab-other"])
        XCTAssertEqual(agent.agentPressInput(for: page), PressInput(detail: 1, pointerType: "touch"), "a node in the page")
        XCTAssertEqual(agent.agentPressInput(for: try node(s, "send")), PressInput(detail: 1, pointerType: "touch"), "a closed dialog's header")
        XCTAssertNil(agent.tap(["id": Int(page.id)])["error"])
        waitFor("the sheet", cap: 10) { p.dialogs.isOpen(invite) }
        try neutral(["cancel", "send"])
        XCTAssertTrue(p.menus.platformMenu(menu, from: sort), "under the sheet, the button is still the bar's item")
    }

    /// A real tap goes through UIControl's own tracking, which sends a native button's
    /// `.primaryActionTriggered` and a checkbox's or confirmation opener's `.touchUpInside`
    /// on the lift: each press carries the tap's count and device, the checkbox's at 0, 0.
    /// Their actions sent with no touch (VoiceOver's) and chosen UIAlertAction rows report
    /// 0 and "", and the agent's tap reports 1 by touch.
    func testARealTapOnANativeButtonAndACheckboxReportsItsCountAndDevice() throws {
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "a native control's press must carry the count and device of the touch UIKit tracked")
        }
        let s = try boot(), win = try XCTUnwrap(window)
        let nativeNode = try node(s, "native"), checkboxNode = try node(s, "checkbox")
        let openerNode = try node(s, "alert-opener"), confirmOk = try node(s, "confirm-ok"), confirmCancel = try node(s, "confirm-cancel")
        let nativeButton = try XCTUnwrap(s.presenter.controls.controls[nativeNode.id] as? NativeButtonIOS)
        let checkbox = try XCTUnwrap(s.presenter.controls.controls[checkboxNode.id] as? ExactCheckbox)
        let openerButton = try XCTUnwrap(s.presenter.menus.overlays[openerNode.id] as? InvokerButton)
        let touch = try TouchRunner(self)
        defer { touch.connection.cancel() }
        touch.waitForWindow(win)
        // Real taps with synchronous re-entrant eventless actions on each native control:
        // the real tap consumes its liftedInput so the re-entrant action reports (0, "").
        let originalOnPress = s.presenter.onPress
        defer { s.presenter.onPress = originalOnPress }
        var reentered: Set<UInt32> = []
        s.presenter.onPress = { id in
            originalOnPress?(id)
            guard reentered.insert(id).inserted else { return }
            switch id {
            case nativeNode.id: nativeButton.sendActions(for: .primaryActionTriggered)
            case checkboxNode.id: checkbox.sendActions(for: .touchUpInside)
            case openerNode.id: openerButton.sendActions(for: .touchUpInside)
            default: break
            }
        }
        for control in [nativeButton, checkbox, openerButton] as [UIView] {
            let center = control.convert(CGPoint(x: control.bounds.midX, y: control.bounds.midY), to: win)
            XCTAssertGreaterThan(center.y, win.safeAreaInsets.top, "the touch runner reaches below the status bar")
            let request = try TouchRunner.aim(center, in: win).merging(["op": "tap"]) { _, new in new }
            XCTAssertEqual(try touch.ask(request)["done"] as? Bool, true)
        }
        waitFor("a real tap's press on each and confirmation open", cap: 5) {
            self.log(s, "press-log") == "native:1:touch;native:0:;checkbox:1:touch;checkbox:0:;alert-opener:1:touch;alert-opener:0:;"
                && s.presenter.menus.confirmation != nil && !s.presenter.menus.inTransition
        }
        s.presenter.onPress = originalOnPress
        XCTAssertNil(nativeButton.liftedInput)
        XCTAssertNil(checkbox.liftedInput)
        XCTAssertNil(openerButton.liftedInput)
        // Choosing the alert's UIAlertAction reports 0 and "".
        XCTAssertEqual(Agent(session: s).tap(["id": Int(confirmOk.id)])["tapped"] as? Int, Int(confirmOk.id))
        waitFor("alert action press and dismissal", cap: 5) {
            self.log(s, "press-log").hasSuffix("confirm-ok:0:;") && s.presenter.menus.confirmation == nil
        }
        // Programmatic actions (no touch, as VoiceOver sends them) report 0 and "".
        nativeButton.sendActions(for: .primaryActionTriggered)
        checkbox.sendActions(for: .touchUpInside)
        openerButton.sendActions(for: .touchUpInside)
        waitFor("eventless opener alert opens", cap: 5) { s.presenter.menus.confirmation != nil && !s.presenter.menus.inTransition }
        XCTAssertEqual(Agent(session: s).tap(["id": Int(confirmCancel.id)])["tapped"] as? Int, Int(confirmCancel.id))
        waitFor("eventless opener alert dismisses", cap: 5) { s.presenter.menus.confirmation == nil }
        // Agent taps on the checkbox and custom alert opener report 1, "touch"; the chosen alert action stays 0, "".
        XCTAssertNotNil(Agent(session: s).tap(["id": Int(checkboxNode.id)])["tapped"])
        XCTAssertNil(checkbox.liftedInput)
        XCTAssertEqual(Agent(session: s).tap(["id": Int(openerNode.id)])["tapped"] as? Int, Int(openerNode.id))
        waitFor("agent opener alert opens", cap: 5) { s.presenter.menus.confirmation != nil && !s.presenter.menus.inTransition }
        XCTAssertEqual(Agent(session: s).tap(["id": Int(confirmOk.id)])["tapped"] as? Int, Int(confirmOk.id))
        waitFor("agent alert action press lands", cap: 5) {
            self.log(s, "press-log").hasSuffix("alert-opener:1:touch;confirm-ok:0:;") && s.presenter.menus.confirmation == nil
        }
        XCTAssertEqual(log(s, "press-log"), [
            "native:1:touch",
            "native:0:",
            "checkbox:1:touch",
            "checkbox:0:",
            "alert-opener:1:touch",
            "alert-opener:0:",
            "confirm-ok:0:",
            "native:0:",
            "checkbox:0:",
            "alert-opener:0:",
            "checkbox:1:touch",
            "alert-opener:1:touch",
            "confirm-ok:0:",
        ].joined(separator: ";") + ";")
        XCTAssertEqual(log(s, "checkbox-coords"), "0,0;0,0;0,0;0,0;")
    }

    func testPointerIsPrimaryAcrossSiblingNodesThirdTouchAndContextMenu() throws {
        let s = try boot()
        let padA = try node(s, "pad-a")
        let padB = try node(s, "pad-b")
        let custom = try node(s, "custom")
        let recA = try XCTUnwrap(padA.gestureRecognizers?.first { $0 is PointerRecognizer } as? PointerRecognizer)
        let recB = try XCTUnwrap(padB.gestureRecognizers?.first { $0 is PointerRecognizer } as? PointerRecognizer)

        let t1 = MockTouch(padA, at: CGPoint(x: 20, y: 20))
        let t2 = MockTouch(padB, at: CGPoint(x: 20, y: 20))
        recA.touchesBegan([t1], with: MockEvent([t1]))
        t1.mockPhase = .stationary
        recB.touchesBegan([t2], with: MockEvent([t1, t2]))
        t2.mockPhase = .stationary

        // First touch lifts; third touch down while second stays held is still secondary.
        t1.mockPhase = .ended
        recA.touchesEnded([t1], with: MockEvent([t1, t2]))

        let t3 = MockTouch(padA, at: CGPoint(x: 30, y: 20))
        recA.touchesBegan([t3], with: MockEvent([t2, t3]))
        t3.mockPhase = .stationary

        t2.mockPhase = .ended
        recB.touchesEnded([t2], with: MockEvent([t2, t3]))
        t3.mockPhase = .ended
        recA.touchesEnded([t3], with: MockEvent([t3]))

        // Context menu always reports isPrimary=false.
        custom.deliverContext(at: CGPoint(x: custom.bounds.midX, y: custom.bounds.midY))

        XCTAssertEqual(log(s, "pointer-log"), [
            "a-down:touch:true",
            "b-down:touch:false",
            "a-up:touch:true",
            "a-down:touch:false",
            "b-up:touch:false",
            "a-up:touch:false",
            "ctx:touch:false",
        ].joined(separator: ";") + ";")
    }
}
#endif
