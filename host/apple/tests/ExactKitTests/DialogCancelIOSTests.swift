#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactDialogs

/// `#2782` item 4 (LLP 1021 §4): iOS `dialog` `cancel=` synchronous `preventDefault()`
/// on Escape / VoiceOver escape, backdrop tap (`closedby="any"`), interactive sheet
/// swipe (`isModalInPresentation` + `presentationControllerDidAttemptToDismiss`),
/// `close(id)`, and `role="alertdialog"` sheet fallback.
final class DialogCancelIOSTests: XCTestCase {
    private var window: UIWindow?
    private var session: ExactSession?
    private var kept: Presenter?

    override func tearDown() {
        if let p = kept, let controller = window?.rootViewController { dismiss(p, controller) }
        session?.destroy()
        window?.isHidden = true
        window = nil
        session = nil
        kept = nil
        super.tearDown()
    }

    private static var scene: Bool { UIApplication.shared.connectedScenes.contains { $0 is UIWindowScene } }

    private func spin(_ seconds: TimeInterval = 3, until done: () -> Bool) {
        let end = Date().addingTimeInterval(seconds)
        while !done(), Date() < end { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02)) }
    }

    private func dismiss(_ p: Presenter, _ controller: UIViewController) {
        if Self.scene { spin { !p.menus.inTransition } }
        p.menus.reset()
        if Self.scene { spin { controller.presentedViewController == nil && !p.menus.inTransition } }
    }

    private func sheet(_ controller: UIViewController) throws -> DialogSheetController {
        let presented = try XCTUnwrap(controller.presentedViewController)
        return try XCTUnwrap((presented as? UINavigationController)?.topViewController as? DialogSheetController ?? presented as? DialogSheetController)
    }

    private func page(dialog: [String: String] = [:], handlers: [String] = ["cancel", "close"],
                      confirm: [String: String] = [:], confirmHandlers: [String] = ["cancel", "close"],
                      session: ExactSession? = nil) -> (Presenter, UIViewController, Bool) {
        let p = session?.presenter ?? Presenter()
        kept = p
        let controller = UIViewController()
        let scene = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first
        let window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 800)
        window.rootViewController = controller
        window.makeKeyAndVisible()
        p.viewport.frame = controller.view.bounds
        controller.view.addSubview(p.viewport)
        self.window = window
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["id": "page"], "handlers": []],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "create", "id": 2, "kind": "view", "handlers": handlers,
             "props": ["id": "form", "semanticTag": "dialog"].merging(dialog) { $1 }],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 180.0],
            ["op": "create", "id": 3, "kind": "input", "props": ["id": "name", "value": "draft"], "handlers": ["input"]],
            ["op": "frame", "id": 3, "x": 20.0, "y": 20.0, "w": 260.0, "h": 36.0],
            ["op": "create", "id": 4, "kind": "button", "props": ["commandfor": "form", "command": "close"], "handlers": []],
            ["op": "frame", "id": 4, "x": 20.0, "y": 80.0, "w": 80.0, "h": 36.0],
            ["op": "create", "id": 20, "kind": "view", "handlers": confirmHandlers,
             "props": ["id": "confirm", "semanticTag": "dialog", "accessibilityRole": "alertdialog", "accessibilityLabel": "Discard?"].merging(confirm) { $1 }],
            ["op": "frame", "id": 20, "x": 0.0, "y": 0.0, "w": 260.0, "h": 140.0],
            ["op": "create", "id": 21, "kind": "text", "props": ["text": "Changes will be lost."], "handlers": []],
            ["op": "frame", "id": 21, "x": 16.0, "y": 16.0, "w": 220.0, "h": 24.0],
            ["op": "create", "id": 22, "kind": "button", "props": ["commandfor": "confirm", "command": "close", "destructive": "true"], "handlers": ["press"]],
            ["op": "frame", "id": 22, "x": 16.0, "y": 56.0, "w": 100.0, "h": 36.0],
            ["op": "create", "id": 23, "kind": "text", "props": ["text": "Discard"], "handlers": []],
            ["op": "create", "id": 24, "kind": "button", "props": ["commandfor": "confirm", "command": "close"], "handlers": []],
            ["op": "frame", "id": 24, "x": 130.0, "y": 56.0, "w": 100.0, "h": 36.0],
            ["op": "create", "id": 25, "kind": "text", "props": ["text": "Cancel"], "handlers": []],
            ["op": "children", "id": 1, "ids": [2, 20]],
            ["op": "children", "id": 2, "ids": [3, 4]],
            ["op": "children", "id": 20, "ids": [21, 22, 24]],
            ["op": "children", "id": 22, "ids": [23]],
            ["op": "children", "id": 24, "ids": [25]],
            ["op": "roots", "ids": [1]],
        ]))
        return (p, controller, scene != nil)
    }

    func testEscapeAndVoiceOverEscapeRespectPreventDefault() throws {
        let (p, controller, _) = page(dialog: ["cancelableCancel": "true"])
        let dialog = try XCTUnwrap(p.views[2])
        var prevent = true
        var events: [String] = []
        p.onCancel = { [unowned p] id in
            events.append("cancel \(id)")
            if prevent { p.defaultPrevented = true }
        }
        p.onClose = { events.append("close \($0)") }

        p.dialogCommand("showModal", "form")
        let s = try sheet(controller)
        if Self.scene { spin { !p.menus.inTransition } }

        // Escape prevented: stays open, no close.
        XCTAssertTrue(s.accessibilityPerformEscape())
        spin(0.1) { false }
        XCTAssertTrue(p.menus.isOpen(dialog))
        XCTAssertEqual(events, ["cancel 2"])

        // Unprevented Escape: fires cancel then close, dismisses sheet.
        prevent = false
        events = []
        XCTAssertTrue(s.accessibilityPerformEscape())
        spin { !p.menus.isOpen(dialog) && events.contains("close 2") }
        XCTAssertFalse(p.menus.isOpen(dialog))
        XCTAssertEqual(events, ["cancel 2", "close 2"])
    }

    func testBackdropTapAndInteractiveSwipeRespectClosedbyAndPreventDefault() throws {
        let (p, controller, _) = page(dialog: ["closedby": "any", "cancelableCancel": "true"])
        let dialog = try XCTUnwrap(p.views[2])
        var prevent = true
        var events: [String] = []
        p.onCancel = { [unowned p] id in
            events.append("cancel \(id)")
            if prevent { p.defaultPrevented = true }
        }
        p.onClose = { events.append("close \($0)") }

        p.dialogCommand("showModal", "form")
        let s = try sheet(controller)
        let presentation = try XCTUnwrap(s.presentationController)
        if Self.scene { spin { !p.menus.inTransition } }

        // Cancelable cancel holds swipe so UIKit calls presentationControllerDidAttemptToDismiss.
        XCTAssertTrue(s.isModalInPresentation)
        XCTAssertFalse(p.dialogHost.presentationControllerShouldDismiss(presentation))
        XCTAssertTrue(p.dialogHost.closesOnBackdrop(s))

        // Interactive swipe attempt prevented: fires cancel once, stays open, no close.
        p.dialogHost.presentationControllerDidAttemptToDismiss(presentation)
        spin(0.1) { false }
        XCTAssertTrue(p.menus.isOpen(dialog))
        XCTAssertEqual(events, ["cancel 2"])

        // Same-turn backdrop tap + dimming-view attempt deduplicates to a single cancel.
        events = []
        p.dialogHost.backdropCloseRequest(s)
        p.dialogHost.presentationControllerDidAttemptToDismiss(presentation)
        spin(0.1) { false }
        XCTAssertTrue(p.menus.isOpen(dialog))
        XCTAssertEqual(events, ["cancel 2"])

        // Dynamic closedby="none": swipe attempt logs refusal and fires no cancel.
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["closedby": "none"], "clear": []]]))
        events = []
        XCTAssertFalse(p.dialogHost.closesOnBackdrop(s))
        p.dialogHost.presentationControllerDidAttemptToDismiss(presentation)
        XCTAssertFalse(p.dialogHost.closeRequest(s))
        spin(0.1) { false }
        XCTAssertTrue(p.menus.isOpen(dialog))
        XCTAssertEqual(events, [])

        // Dynamic closedby="any" without preventDefault: swipe attempt fires cancel and dismisses with one close.
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["closedby": "any"], "clear": []]]))
        prevent = false
        p.dialogHost.presentationControllerDidAttemptToDismiss(presentation)
        spin { !p.menus.isOpen(dialog) && events.contains("close 2") }
        XCTAssertFalse(p.menus.isOpen(dialog))
        XCTAssertEqual(events, ["cancel 2", "close 2"])
    }

    func testCloseCommandFiresNoCancelAndCancelCallingCloseClosesOnce() throws {
        let (p, controller, scene) = page(dialog: ["cancelableCancel": "true"])
        guard scene else { throw missing("scene", "a presentation completes only in a scene's window") }
        let dialog = try XCTUnwrap(p.views[2])
        var events: [String] = []
        var mode = "plain"
        p.onCancel = { [unowned p] id in
            events.append("cancel \(id)")
            if mode == "close" {
                p.dialogCommand("close", "form")
            } else if mode == "close-and-prevent" {
                p.dialogCommand("close", "form")
                p.defaultPrevented = true
            }
        }
        p.onClose = { events.append("close \($0)") }

        // close(id) fires no cancel.
        p.dialogCommand("showModal", "form")
        _ = try sheet(controller)
        spin { !p.menus.inTransition }
        p.dialogCommand("close", "form")
        spin { !p.menus.isOpen(dialog) && events.contains("close 2") && !p.menus.inTransition && controller.presentedViewController == nil }
        XCTAssertEqual(events, ["close 2"])

        // cancel calling close(id) without preventDefault closes once with one close.
        events = []; mode = "close"
        p.dialogCommand("showModal", "form")
        let s1 = try sheet(controller)
        spin { !p.menus.inTransition }
        p.dialogHost.closeRequest(s1)
        spin { !p.menus.isOpen(dialog) && events.contains("close 2") && !p.menus.inTransition && controller.presentedViewController == nil }
        spin(0.1) { false }
        XCTAssertEqual(events, ["cancel 2", "close 2"])

        // cancel calling close(id) with preventDefault closes once with one close.
        events = []; mode = "close-and-prevent"
        p.dialogCommand("showModal", "form")
        let s2 = try sheet(controller)
        spin { !p.menus.inTransition }
        p.dialogHost.closeRequest(s2)
        spin { !p.menus.isOpen(dialog) && events.contains("close 2") && !p.menus.inTransition && controller.presentedViewController == nil }
        spin(0.1) { false }
        XCTAssertEqual(events, ["cancel 2", "close 2"])
    }

    func testAlertDialogWithCancelableCancelUsesSheetWhilePassiveKeepsUIAlertController() throws {
        // Passive cancel (no cancelableCancel): stays native UIAlertController.
        let (p1, c1, _) = page(confirm: [:], confirmHandlers: ["cancel", "close"])
        p1.dialogCommand("showModal", "confirm")
        XCTAssertTrue(c1.presentedViewController is UIAlertController, "passive cancel keeps native UIAlertController")
        dismiss(p1, c1)

        // Cancelable cancel: falls back to DialogSheetController so preventDefault() works.
        let (p2, c2, _) = page(confirm: ["cancelableCancel": "true"], confirmHandlers: ["cancel", "close"])
        let confirm = try XCTUnwrap(p2.views[20])
        var events: [String] = []
        p2.onCancel = { [unowned p2] id in
            events.append("cancel \(id)")
            p2.defaultPrevented = true
        }
        p2.onClose = { events.append("close \($0)") }

        p2.dialogCommand("showModal", "confirm")
        XCTAssertNil(c2.presentedViewController as? UIAlertController, "cancelable alertdialog must not use UIAlertController")
        let s = try sheet(c2)
        XCTAssertTrue(s.isModalInPresentation)
        if Self.scene { spin { !p2.menus.inTransition } }
        XCTAssertTrue(s.accessibilityPerformEscape())
        spin(0.1) { false }
        XCTAssertTrue(p2.menus.isOpen(confirm))
        XCTAssertEqual(events, ["cancel 20"])
    }

    func testSwipeVetoPresentsConfirmationAlertOverSheetAndDiscardClosesOnce() throws {
        let (p, controller, scene) = page(dialog: ["closedby": "any", "cancelableCancel": "true"])
        guard scene else { throw missing("scene", "a presentation completes only in a scene's window") }
        let editor = try XCTUnwrap(p.views[2])
        let discard = try XCTUnwrap(p.views[22])
        var dirty = true
        var events: [String] = []
        p.onCancel = { [unowned p] id in
            events.append("cancel \(id):\(dirty)")
            if id == 2, dirty {
                p.defaultPrevented = true
                p.dialogCommand("showModal", "confirm")
            }
        }
        p.onClose = { events.append("close \($0)") }
        p.onPress = { [unowned p] id in
            events.append("press \(id)")
            if id == 22 {
                dirty = false
                p.dialogCommand("close", "form")
            }
        }

        p.dialogCommand("showModal", "form")
        let host = try XCTUnwrap(controller.presentedViewController)
        let s = try sheet(controller)
        XCTAssertTrue(s.isModalInPresentation)
        spin { !p.menus.inTransition }

        // Swipe attempt while dirty: cancel calls preventDefault() + showModal("confirm"), editor stays open.
        p.dialogHost.presentationControllerDidAttemptToDismiss(try XCTUnwrap(host.presentationController))
        spin { host.presentedViewController is UIAlertController }
        XCTAssertTrue(p.menus.isOpen(editor), "editor stays open behind confirmation")
        XCTAssertTrue(host.presentedViewController is UIAlertController, "confirmation alert presents over editor sheet")
        XCTAssertEqual(events, ["cancel 2:true"])

        // Activate Discard: calls close("form") once with one close and no extra cancel.
        spin { !p.menus.inTransition }
        XCTAssertEqual(p.menus.activate(discard), true)
        spin { !p.menus.isOpen(editor) && events.contains("close 2") && !p.menus.inTransition && controller.presentedViewController == nil }
        XCTAssertFalse(p.menus.isOpen(editor))
        XCTAssertEqual(events.filter { $0.hasPrefix("cancel") }, ["cancel 2:true"])
        XCTAssertEqual(events.filter { $0 == "close 2" }, ["close 2"])

        // Reopen while clean: agentCancel (back / Escape) fires cancel then close.
        events = []
        p.dialogCommand("showModal", "form")
        _ = try sheet(controller)
        spin { !p.menus.inTransition }
        XCTAssertEqual(p.dialogHost.agentCancel(), "")
        spin { !p.menus.isOpen(editor) && events.contains("close 2") }
        XCTAssertFalse(p.menus.isOpen(editor))
        XCTAssertEqual(events, ["cancel 2:false", "close 2"])
    }
}
#endif
