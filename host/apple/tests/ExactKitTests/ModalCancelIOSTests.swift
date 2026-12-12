#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

/// Issue #3769: a refused modal or popover route dismissal on iOS
/// (`closedby="none"` or a disabled `navigationBack` control) logs the refusal
/// and dispatches `cancel` on the presented route while keeping the sheet up so
/// the app can present a save/discard confirmation alert over it.
final class ModalCancelIOSTests: XCTestCase {
    private var window: UIWindow?
    private var host: UIViewController?
    private var sessions: [ExactSession] = []

    override class func setUp() {
        super.setUp()
        ExactNavigation.install()
    }

    override func tearDown() {
        for session in sessions {
            session.presenter.menus.reset()
            session.presenter.modalHost.reset()
            session.destroy()
        }
        sessions = []
        if let host, host.presentedViewController != nil {
            host.dismiss(animated: false)
        }
        window?.isHidden = true
        window = nil
        host = nil
        super.tearDown()
    }

    private func until(_ what: String, _ seconds: Double = 5, _ done: () -> Bool) {
        let deadline = Date().addingTimeInterval(seconds)
        while !done(), Date() < deadline {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02))
        }
        XCTAssertTrue(done(), what)
    }

    private func makeSceneSession(_ label: String) -> (ExactSession, UIViewController, UIWindow) {
        let session = ExactApp.shared.makeSession(label: label)
        sessions.append(session)
        let view = ExactView(session: session)
        let controller = UIViewController()
        let scene = hostedWindowScene()
        let win = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        win.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
        win.rootViewController = controller
        win.makeKeyAndVisible()
        view.frame = controller.view.bounds
        controller.view.addSubview(view)
        view.layoutIfNeeded()
        session.firstDrawMs = ExactEnv.wall()
        window = win
        host = controller
        return (session, controller, win)
    }

    private func mountSheet(
        on p: Presenter,
        presentation: String = "modal",
        closedby: String = "none",
        backDisabled: Bool = false
    ) {
        p.buttonFace = { id in
            var f = ButtonFace()
            f.title = [4: "Cancel", 5: "Open", 12: "Discard", 13: "Keep editing"][id]
            return f
        }
        // 1. Mount primary home route first so the primary stack and popover anchor are in the window.
        let homeOps: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationKey": "home", "navigationBack": "back"], "handlers": []],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "home"], "handlers": []],
            ["op": "create", "id": 5, "kind": "control", "props": ["id": "open-anchor", "type": "button", "accessibilityRole": "button"], "handlers": ["press"], "style": ["appearance": "auto"]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 402.0, "h": 874.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 402.0, "h": 874.0],
            ["op": "frame", "id": 5, "x": 150.0, "y": 100.0, "w": 100.0, "h": 44.0],
            ["op": "children", "id": 2, "ids": [5]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
        ]
        p.apply(wireBatch(homeOps))
        until("home route and anchor in window") { p.views[5]?.window != nil }

        // 2. Push the modal/popover route onto the stack.
        var modalProps: [String: String] = [
            "navigationKey": "edit",
            "navigationPresentation": presentation,
            "closedby": closedby,
        ]
        if presentation == "popover" {
            modalProps["navigationPopoverAnchor"] = "open-anchor"
        }
        var backProps: [String: String] = ["id": "back", "type": "button", "accessibilityRole": "button"]
        if backDisabled { backProps["disabled"] = "true" }
        let modalOps: [[String: Any]] = [
            ["op": "create", "id": 3, "kind": "view", "props": modalProps, "handlers": ["cancel"]],
            ["op": "create", "id": 4, "kind": "control", "props": backProps, "handlers": ["press"], "style": ["appearance": "auto"]],
            ["op": "create", "id": 10, "kind": "view", "props": ["semanticTag": "dialog", "id": "discard-alert", "accessibilityRole": "alertdialog", "accessibilityLabel": "Discard changes?", "closedby": "closerequest"], "handlers": []],
            ["op": "create", "id": 11, "kind": "text", "props": ["text": "You have unsaved edits."], "handlers": []],
            ["op": "create", "id": 12, "kind": "control", "props": ["type": "button", "accessibilityRole": "button", "destructive": "true", "commandfor": "discard-alert", "command": "close"], "handlers": ["press"], "style": ["appearance": "auto"]],
            ["op": "create", "id": 13, "kind": "control", "props": ["type": "button", "accessibilityRole": "button", "commandfor": "discard-alert", "command": "close"], "handlers": [], "style": ["appearance": "auto"]],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 402.0, "h": 874.0],
            ["op": "frame", "id": 4, "x": 16.0, "y": 16.0, "w": 80.0, "h": 44.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 300.0, "h": 160.0],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 260.0, "h": 24.0],
            ["op": "frame", "id": 12, "x": 0.0, "y": 32.0, "w": 100.0, "h": 44.0],
            ["op": "frame", "id": 13, "x": 110.0, "y": 32.0, "w": 100.0, "h": 44.0],
            ["op": "children", "id": 10, "ids": [11, 12, 13]],
            ["op": "children", "id": 3, "ids": [4, 10]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "props", "id": 1, "set": ["navigationKey": "edit"], "clear": []],
        ]
        p.apply(wireBatch(modalOps))
    }

    /// `closedby="none"` with an enabled `navigationBack` button refuses swipe-down
    /// via `isModalInPresentation`, fires `cancel` on the modal route, and lets
    /// the handler open a confirmation `UIAlertController` over the still-open sheet.
    func testRefusedModalSwipeFiresCancelAndOpensAlertOverSheet() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "UIKit presents modal sheets and alerts only in a scene window")
        }
        let (session, host, _) = makeSceneSession("modal-cancel-swipe")
        let p = session.presenter
        var cancelledIDs: [UInt32] = []
        p.onCancel = { id in
            cancelledIDs.append(id)
            p.dialogCommand("showModal", "discard-alert")
        }
        mountSheet(on: p, closedby: "none", backDisabled: false)
        until("modal sheet presented") {
            host.presentedViewController != nil && !p.modalHost.inTransition
        }
        let presented = try XCTUnwrap(host.presentedViewController)
        let presentation = try XCTUnwrap(presented.presentationController)
        XCTAssertTrue(presented.isModalInPresentation)
        XCTAssertTrue(p.navigationHost.canInvokeBack, "Back button itself is enabled")
        XCTAssertFalse(p.modalHost.presentationControllerShouldDismiss(presentation))

        p.modalHost.presentationControllerDidAttemptToDismiss(presentation)
        XCTAssertEqual(cancelledIDs, [3], "refused swipe-down dispatches cancel on the modal route")
        until("confirmation alert presented over the still-open modal sheet") {
            p.menus.confirmation != nil && presented.presentedViewController is UIAlertController
        }
        XCTAssertTrue(host.presentedViewController === presented, "modal sheet stays mounted beneath the alert")
        p.menus.reset()
        until("alert dismissed") { p.menus.confirmation == nil && presented.presentedViewController == nil }

        // Agent `back` on a refused sheet fires cancel and reports the same refusal reason.
        XCTAssertEqual(p.modalHost.agentDismiss(), "its closedby is \"none\"")
        XCTAssertEqual(cancelledIDs, [3, 3])
    }

    /// A disabled `navigationBack` control with `closedby="any"` also refuses dismissal
    /// and fires `cancel` on swipe-down, backdrop tap, and agent `back`; once re-enabled,
    /// dismissal invokes Back without firing `cancel`.
    func testDisabledBackRefusesAndFiresCancelWhileCleanDismissalDoesNot() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "UIKit presents modal sheets only in a scene window")
        }
        let (session, host, _) = makeSceneSession("modal-cancel-disabled")
        let p = session.presenter
        var cancelledIDs: [UInt32] = []
        var pressedIDs: [UInt32] = []
        p.onCancel = { cancelledIDs.append($0) }
        p.onPress = { pressedIDs.append($0) }
        mountSheet(on: p, closedby: "any", backDisabled: true)
        until("modal sheet presented") {
            host.presentedViewController != nil && !p.modalHost.inTransition
        }
        let presented = try XCTUnwrap(host.presentedViewController)
        let presentation = try XCTUnwrap(presented.presentationController)
        XCTAssertTrue(presented.isModalInPresentation)
        XCTAssertFalse(p.modalHost.presentationControllerShouldDismiss(presentation))

        p.modalHost.presentationControllerDidAttemptToDismiss(presentation)
        XCTAssertEqual(cancelledIDs, [3])

        XCTAssertTrue(p.modalHost.canDismissByBackdrop(3))
        p.modalHost.dismissByBackdrop(3)
        XCTAssertEqual(cancelledIDs, [3, 3])

        XCTAssertEqual(p.modalHost.agentDismiss(), "its navigationBack control is disabled or has no press handler")
        XCTAssertEqual(cancelledIDs, [3, 3, 3])
        XCTAssertTrue(pressedIDs.isEmpty)

        // Enable the Back button: dismissal is now permitted and invokes Back without firing cancel.
        p.apply(wireBatch([["op": "props", "id": 4, "set": [:], "clear": ["disabled"]]]))
        XCTAssertFalse(presented.isModalInPresentation)
        XCTAssertTrue(p.modalHost.presentationControllerShouldDismiss(presentation))
        XCTAssertEqual(p.modalHost.agentDismiss(), "")
        XCTAssertEqual(pressedIDs, [4])
        XCTAssertEqual(cancelledIDs, [3, 3, 3], "a permitted dismissal does not fire cancel")
    }

    /// A popover route (`navigationPresentation="popover"`) with `closedby="none"`
    /// forwards `presentationControllerDidAttemptToDismiss` through `PopoverRoute`
    /// to `ModalHost` and fires `cancel`.
    func testPopoverRouteRefusedDismissalFiresCancel() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "UIKit presents popovers only in a scene window")
        }
        let (session, host, _) = makeSceneSession("modal-cancel-popover")
        let p = session.presenter
        var cancelledIDs: [UInt32] = []
        p.onCancel = { cancelledIDs.append($0) }
        mountSheet(on: p, presentation: "popover", closedby: "none", backDisabled: false)
        until("popover route presented") {
            host.presentedViewController != nil && !p.modalHost.inTransition
        }
        let presented = try XCTUnwrap(host.presentedViewController)
        let popover = try XCTUnwrap(presented.popoverPresentationController)
        XCTAssertTrue(presented.isModalInPresentation)
        XCTAssertEqual(popover.delegate?.presentationControllerShouldDismiss?(popover), false)
        popover.delegate?.presentationControllerDidAttemptToDismiss?(popover)
        XCTAssertEqual(cancelledIDs, [3])
    }
}
#endif
