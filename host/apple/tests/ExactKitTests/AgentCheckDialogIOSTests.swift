#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactDialogs

/// `check` on UIKit while a modal `<dialog>` (`showModal()`) is open: HTML makes
/// everything outside the active modal dialog inert, so background page controls,
/// texts and bars are left unjudged while the dialog itself (and any popover lifted
/// above it) remains judged. A non-modal popover leaves the page judged.
final class AgentCheckDialogIOSTests: XCTestCase {
    private var window: UIWindow?
    private var session: ExactSession?

    override func tearDown() {
        if let p = session?.presenter, let controller = window?.rootViewController {
            waitFor("menus settled before tearDown") { !p.menus.inTransition }
            p.menus.reset()
            waitFor("modal presentations dismissed") { controller.presentedViewController == nil && !p.menus.inTransition }
        }
        session?.destroy()
        session = nil
        window?.isHidden = true
        window = nil
        super.tearDown()
    }

    private func mount(_ ops: [[String: Any]], in scene: UIWindowScene) -> (Agent, Presenter) {
        let session = ExactApp.shared.makeSession(label: "agent-check-dialog")
        self.session = session
        let p = session.presenter
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 800)
        let root = UIViewController()
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window
        p.viewport.frame = root.view.bounds
        root.view.addSubview(p.viewport)
        p.apply(wireBatch(ops))
        p.viewport.layoutIfNeeded()
        return (Agent(session: session), p)
    }

    func testCheckExcludesBackgroundBehindPaintedAndSheetModalDialogsAndStacks() throws {
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "modal dialog presentation completes in a scene's window")
        }
        let painted: [String: Any] = ["background_color": [0, 0, 0, 0], "written": ["background_color"]]
        let surface: [String: Any] = ["background_color": [255, 255, 255, 255], "written": ["background_color"]]
        let (agent, p) = mount([
            ["op": "create", "id": 1, "kind": "view", "props": ["id": "page"]],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "Background heading"]],
            ["op": "create", "id": 3, "kind": "button", "handlers": ["press"], "props": ["id": "bg-btn"]],
            ["op": "create", "id": 4, "kind": "control", "handlers": ["press"],
             "props": ["type": "button", "accessibilityRole": "button", "id": "bg-native"], "style": ["appearance": "auto"]],
            // Painted full-screen modal dialog (top-layer, like a custom bottom sheet overlay).
            ["op": "create", "id": 10, "kind": "view", "props": ["id": "tour", "semanticTag": "dialog"], "style": painted],
            ["op": "create", "id": 11, "kind": "view", "style": surface],
            ["op": "create", "id": 12, "kind": "text", "props": ["text": "Tour title"]],
            ["op": "create", "id": 13, "kind": "button", "handlers": ["press"], "props": ["id": "tour-ok"]],
            ["op": "create", "id": 14, "kind": "button", "handlers": ["press"], "props": ["id": "tour-tiny"]],
            // Unpainted modal dialog (UIKit sheet).
            ["op": "create", "id": 20, "kind": "view", "props": ["id": "sheet", "semanticTag": "dialog"]],
            ["op": "create", "id": 21, "kind": "text", "props": ["text": "Sheet title"]],
            ["op": "create", "id": 22, "kind": "button", "handlers": ["press"], "props": ["id": "sheet-ok"]],
            ["op": "create", "id": 23, "kind": "input", "handlers": ["input"], "props": ["id": "sheet-field"]],
            // Popover owned by the sheet dialog.
            ["op": "create", "id": 24, "kind": "view", "props": ["id": "sheet-pop", "popover": "manual"]],
            ["op": "create", "id": 25, "kind": "button", "handlers": ["press"], "props": ["id": "sheet-pop-btn"]],
            // Non-modal popover on the page.
            ["op": "create", "id": 30, "kind": "view", "props": ["id": "page-pop", "popover": "manual"]],
            ["op": "create", "id": 31, "kind": "text", "props": ["text": "Hint"]],
            ["op": "children", "id": 11, "ids": [12, 13, 14]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 24, "ids": [25]],
            ["op": "children", "id": 20, "ids": [21, 22, 23, 24]],
            ["op": "children", "id": 30, "ids": [31]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 10, 20, 30]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 800],
            ["op": "frame", "id": 2, "x": 20, "y": 80, "w": 360, "h": 30],
            ["op": "frame", "id": 3, "x": 20, "y": 140, "w": 160, "h": 44],
            ["op": "frame", "id": 4, "x": 20, "y": 210, "w": 160, "h": 44],
            ["op": "frame", "id": 10, "x": 0, "y": 0, "w": 400, "h": 800],
            ["op": "frame", "id": 11, "x": 0, "y": 400, "w": 400, "h": 400],
            ["op": "frame", "id": 12, "x": 20, "y": 20, "w": 360, "h": 30],
            ["op": "frame", "id": 13, "x": 20, "y": 80, "w": 160, "h": 44],
            ["op": "frame", "id": 14, "x": 20, "y": 140, "w": 16, "h": 16],
            ["op": "frame", "id": 20, "x": 0, "y": 0, "w": 400, "h": 260],
            ["op": "frame", "id": 21, "x": 20, "y": 20, "w": 360, "h": 30],
            ["op": "frame", "id": 22, "x": 20, "y": 70, "w": 160, "h": 44],
            ["op": "frame", "id": 23, "x": 20, "y": 130, "w": 200, "h": 44],
            ["op": "frame", "id": 24, "x": 20, "y": 180, "w": 160, "h": 60],
            ["op": "frame", "id": 25, "x": 8, "y": 8, "w": 120, "h": 44],
            ["op": "frame", "id": 30, "x": 200, "y": 300, "w": 160, "h": 60],
            ["op": "frame", "id": 31, "x": 8, "y": 8, "w": 120, "h": 30],
        ], in: scene)
        p.buttonFace = { id in var f = ButtonFace(); f.title = id == 4 ? "Background native" : nil; return f }
        p.apply(wireBatch([["op": "props", "id": 4, "props": ["type": "button", "accessibilityRole": "button", "id": "bg-native"]]]))

        func ids() throws -> Set<Int> {
            let items = try XCTUnwrap(agent.check([:])["items"] as? [[String: Any]])
            return Set(items.compactMap { $0["id"] as? Int })
        }

        // 1. Non-modal popover leaves the background page judged.
        p.menus.action("showPopover", ["page-pop"])
        let withPopover = try ids()
        XCTAssertTrue(withPopover.contains(2) && withPopover.contains(3), "non-modal popover must leave page judged: \(withPopover)")
        XCTAssertTrue(withPopover.contains(31), "open non-modal popover is judged: \(withPopover)")
        p.menus.action("hidePopover", ["page-pop"])

        // 2. Top-layer painted modal dialog: background is excluded (including UIButton's native label), dialog is judged.
        p.dialogCommand("showModal", "tour")
        waitFor("painted modal dialog presented") { p.dialogs.top != nil && !p.menus.inTransition }
        let tourItems = try XCTUnwrap(agent.check([:])["items"] as? [[String: Any]])
        let tourIds = Set(tourItems.compactMap { $0["id"] as? Int })
        XCTAssertTrue(tourIds.isDisjoint(with: [2, 3, 4]), "background behind painted modal dialog must not be observed: \(tourIds)")
        XCTAssertFalse(tourItems.contains { $0["of"] as? Int == 4 }, "background native button label must not be observed")
        XCTAssertTrue(tourIds.contains(12) && tourIds.contains(13) && tourIds.contains(14), "dialog content stays judged: \(tourIds)")
        XCTAssertNil(tourItems.first { $0["id"] as? Int == 13 }?["cover"], "dialog button must not be covered")
        XCTAssertEqual(tourItems.first { $0["id"] as? Int == 14 }?["w"] as? Double, 16, "real defect inside dialog stays observed")

        // Closing the modal dialog restores background observation.
        p.dialogCommand("close", "tour")
        waitFor("painted modal dialog dismissed") { p.dialogs.top == nil && !p.menus.inTransition }
        let afterClose = try ids()
        XCTAssertTrue(afterClose.contains(2) && afterClose.contains(3), "closing dialog restores page check: \(afterClose)")

        // 3. UIKit sheet modal dialog + popover lifted over it.
        p.dialogCommand("showModal", "sheet")
        waitFor("sheet modal dialog presented") { p.dialogs.top != nil && !p.menus.inTransition }
        p.menus.action("showPopover", ["sheet-pop"])
        let sheetItems = try XCTUnwrap(agent.check([:])["items"] as? [[String: Any]])
        let sheetIds = Set(sheetItems.compactMap { $0["id"] as? Int })
        XCTAssertTrue(sheetIds.isDisjoint(with: [2, 3, 4]), "background behind sheet dialog must not be observed: \(sheetIds)")
        XCTAssertTrue(sheetIds.contains(21) && sheetIds.contains(22), "sheet dialog content stays judged: \(sheetIds)")
        let popBtn = try XCTUnwrap(sheetItems.first { $0["id"] as? Int == 25 }, "popover over active modal dialog stays judged: \(sheetIds)")
        XCTAssertEqual(popBtn["layer"] as? Int, 24)

        // 4. Second modal dialog stacked over the first makes the first dialog and its popover inert too.
        p.dialogCommand("showModal", "tour")
        waitFor("stacked modal dialog presented") { p.dialogs.topDialog?.id == 10 && !p.menus.inTransition }
        let stackedItems = try XCTUnwrap(agent.check([:])["items"] as? [[String: Any]])
        let stackedIds = Set(stackedItems.compactMap { $0["id"] as? Int })
        XCTAssertTrue(stackedIds.isDisjoint(with: [2, 3, 4, 21, 22, 23, 25]), "earlier dialog, its popover and page must not be observed: \(stackedIds)")
        XCTAssertTrue(stackedIds.contains(12) && stackedIds.contains(13), "topmost modal dialog stays judged: \(stackedIds)")
    }
}
#endif
