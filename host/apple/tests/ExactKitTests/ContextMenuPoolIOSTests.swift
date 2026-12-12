#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit

/// A virtualized list's rows with context menus park and are lent to the
/// next rows (NodePoolIOS), their interaction and long press following the
/// new node; a row whose menu is up is destroyed as before.
final class ContextMenuPoolIOSTests: XCTestCase {
    private var window: UIWindow!
    private func collections(_ rows: [Int]) -> [String: Any] {
        ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 50, "totalExtent": 2000,
            "rows": rows.map { ["view": $0, "root": $0, "epoch": 1] }, "correction": NSNull()]]]
    }
    /// A row (`base`), a button with `press` and `contextmenu`, naming popover
    /// `m` when `menu`, holding a text (`base + 1`).
    private func row(_ base: Int, menu: Bool = true, handlers: [String] = ["press", "contextmenu"]) -> [[String: Any]] {
        [["op": "create", "id": base, "kind": "button", "handlers": handlers,
          "props": menu ? ["testId": "row-\(base)", "contextPopover": "m"] : ["testId": "row-\(base)"]],
         ["op": "create", "id": base + 1, "kind": "text", "props": ["text": "Chat \(base)"]],
         ["op": "children", "id": base, "ids": [base + 1]],
         ["op": "frame", "id": base, "x": 0.0, "y": 0.0, "w": 300.0, "h": 60.0],
         ["op": "frame", "id": base + 1, "x": 8.0, "y": 8.0, "w": 200.0, "h": 20.0]]
    }
    private func presenter() -> Presenter {
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        p.apply(wireBatch([collections([10]),
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["popover": "auto", "id": "m"]],
            ["op": "create", "id": 3, "kind": "button", "handlers": ["press"], "props": ["accessibilityLabel": "Pin"]],
            ["op": "create", "id": 9, "kind": "view"]]
            + row(10)
            + [["op": "children", "id": 1, "ids": [10]], ["op": "children", "id": 2, "ids": [3]],
               ["op": "children", "id": 9, "ids": [1, 2]], ["op": "roots", "ids": [9]],
               ["op": "frame", "id": 9, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
               ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 600.0],
               ["op": "content", "id": 1, "w": 300.0, "h": 2000.0],
               ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 220.0, "h": 60.0],
               ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 220.0, "h": 44.0]]))
        return p
    }
    private func menus(_ v: UIView) -> [UIContextMenuInteraction] { v.interactions.compactMap { $0 as? UIContextMenuInteraction } }

    func testARowWithAContextMenuIsLentToTheNextRow() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let p = presenter()
        let view = try XCTUnwrap(p.views[10])
        XCTAssertEqual(menus(view).count, 1)
        XCTAssertEqual(view.contextRecognizer?.isEnabled, false)
        let kept = try XCTUnwrap(menus(view).first)
        // Retired, and the next row of its shape takes its views.
        p.apply(wireBatch([collections([20]), ["op": "destroy", "id": 10], ["op": "destroy", "id": 11]] + row(20)
            + [["op": "children", "id": 1, "ids": [20]]]))
        XCTAssertTrue(p.views[20] === view, "the same view, lent to the next row")
        XCTAssertEqual(p.pool.takes, 1)
        XCTAssertEqual(menus(view).count, 1, "one interaction, the new node's")
        XCTAssertTrue(menus(view).first === kept, "the same one, kept through the park: UIKit's eight recognizers are not made again")
        XCTAssertEqual(view.contextRecognizer?.isEnabled, false)
        let interaction = try XCTUnwrap(menus(view).first)
        let configuration = try XCTUnwrap(p.menus.context.contextMenuInteraction(interaction, configurationForMenuAtLocation: .zero), "and it opens the new node's menu")
        XCTAssertTrue(p.menus.context.open?.source === view)
        p.menus.context.contextMenuInteraction(interaction, willEndFor: configuration, animator: nil)
        // Lent to a row that names no popover: no interaction, its long press on.
        p.apply(wireBatch([collections([30]), ["op": "destroy", "id": 20], ["op": "destroy", "id": 21]] + row(30, menu: false)
            + [["op": "children", "id": 1, "ids": [30]]]))
        XCTAssertTrue(p.views[30] === view)
        XCTAssertEqual(menus(view).count, 0)
        XCTAssertEqual(view.contextRecognizer?.isEnabled, true)
        XCTAssertTrue(view.interactions.isEmpty, "nothing UIKit added with the menu is left behind")
        // Lent again to a row with neither a popover nor a `contextmenu`: no long press either.
        p.apply(wireBatch([collections([40]), ["op": "destroy", "id": 30], ["op": "destroy", "id": 31]] + row(40, menu: false, handlers: ["press"])
            + [["op": "children", "id": 1, "ids": [40]]]))
        XCTAssertTrue(p.views[40] === view)
        XCTAssertNil(view.contextRecognizer)
        XCTAssertTrue(menus(view).isEmpty)
    }

    /// Only the menu's own are admitted: a recognizer anything else added
    /// keeps the row out of the pool, as before.
    func testAForeignRecognizerStillKeepsTheRowOut() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let p = presenter()
        let view = try XCTUnwrap(p.views[10])
        view.addGestureRecognizer(UITapGestureRecognizer())
        p.apply(wireBatch([collections([20]), ["op": "destroy", "id": 10], ["op": "destroy", "id": 11]] + row(20)
            + [["op": "children", "id": 1, "ids": [20]]]))
        XCTAssertFalse(p.views[20] === view, "destroyed as before, not lent")
        XCTAssertEqual(p.pool.takes, 0)
    }

    func testAParkedRowThatLeavesThePoolTakesItsInteractionWithIt() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let p = presenter()
        let view = try XCTUnwrap(p.views[10])
        // Retired with nothing to take it: parked, its interaction kept.
        p.apply(wireBatch([collections([]), ["op": "destroy", "id": 10], ["op": "destroy", "id": 11],
                           ["op": "children", "id": 1, "ids": []]]))
        XCTAssertTrue(p.pool.isParked(view))
        XCTAssertEqual(menus(view).count, 1)
        p.pool.reset() // memory pressure's path
        XCTAssertTrue(view.interactions.isEmpty, "gone with the view, UIKit's beside it too")
        // The presenter's reset (a reload, the session's end): the host first.
        let q = presenter()
        let other = try XCTUnwrap(q.views[10])
        q.apply(wireBatch([collections([]), ["op": "destroy", "id": 10], ["op": "destroy", "id": 11],
                           ["op": "children", "id": 1, "ids": []]]))
        XCTAssertTrue(q.pool.isParked(other))
        q.reset()
        XCTAssertTrue(other.interactions.isEmpty, "nothing of the menu's left on a parked view")
    }

    /// A focus a menu set aside is not given to the node a parked view is
    /// lent to: row 10 holds the focus, row 20's menu sets it aside, row 10
    /// is retired and lent to row 30, and row 20's menu ends.
    func testASetAsideFocusIsNotGivenToTheNodeItsViewIsLentTo() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let p = presenter()
        p.apply(wireBatch([collections([10, 20])] + row(20) + [["op": "children", "id": 1, "ids": [10, 20]],
                           ["op": "frame", "id": 20, "x": 0.0, "y": 60.0, "w": 300.0, "h": 60.0]]))
        let first = try XCTUnwrap(p.views[10]), second = try XCTUnwrap(p.views[20])
        XCTAssertTrue(first.becomeFirstResponder())
        let interaction = try XCTUnwrap(menus(second).first)
        let configuration = try XCTUnwrap(p.menus.context.contextMenuInteraction(interaction, configurationForMenuAtLocation: .zero))
        p.menus.context.contextMenuInteraction(interaction, willDisplayMenuFor: configuration, animator: nil)
        XCTAssertFalse(first.isFirstResponder)
        p.apply(wireBatch([collections([30, 20]), ["op": "destroy", "id": 10], ["op": "destroy", "id": 11]] + row(30)
            + [["op": "children", "id": 1, "ids": [30, 20]]]))
        XCTAssertTrue(p.views[30] === first, "lent to row 30")
        p.menus.context.contextMenuInteraction(interaction, willEndFor: configuration, animator: nil)
        XCTAssertFalse(first.isFirstResponder, "row 30 never had the focus")
    }

    func testARowWhoseMenuIsUpIsDestroyedAndItsMenuEnds() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let p = presenter()
        let view = try XCTUnwrap(p.views[10])
        let interaction = try XCTUnwrap(menus(view).first)
        let configuration = try XCTUnwrap(p.menus.context.contextMenuInteraction(interaction, configurationForMenuAtLocation: .zero))
        _ = p.menus.context.menu(try XCTUnwrap(p.menus.context.open))
        XCTAssertNotNil(p.menus.observation(), "showing")
        p.apply(wireBatch([collections([20]), ["op": "destroy", "id": 10], ["op": "destroy", "id": 11]] + row(20)
            + [["op": "children", "id": 1, "ids": [20]]]))
        XCTAssertFalse(p.views[20] === view, "not parked while its menu is up")
        XCTAssertNil(p.menus.context.open, "and the menu ended with its source")
        p.menus.context.contextMenuInteraction(interaction, willEndFor: configuration, animator: nil)
    }

    func testARowWithSwipeAndContextMenuRecyclesAndCachesListRowDependencies() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let p = presenter()
        p.apply(wireBatch([collections([10])]
            + row(10, menu: true, handlers: ["press", "contextmenu", "swiperight"])
            + [["op": "children", "id": 1, "ids": [10]]]))
        let view = try XCTUnwrap(p.views[10])
        XCTAssertNotNil(view.swipeRecognizer)
        XCTAssertNotNil(p.listRowDependencies)
        let buildsBefore = p.listRowDependencyBuilds
        // Two scroll fills of rows with a context menu and a swipe reuse the row and the rows' dependencies
        p.apply(wireBatch([collections([20]), ["op": "destroy", "id": 10], ["op": "destroy", "id": 11]]
            + row(20, menu: true, handlers: ["press", "contextmenu", "swiperight"])
            + [["op": "children", "id": 1, "ids": [20]]]))
        XCTAssertTrue(p.views[20] === view, "swipe + contextPopover row recycles")
        XCTAssertEqual(p.pool.takes, 1)
        p.apply(wireBatch([collections([30]), ["op": "destroy", "id": 20], ["op": "destroy", "id": 21]]
            + row(30, menu: true, handlers: ["press", "contextmenu", "swiperight"])
            + [["op": "children", "id": 1, "ids": [30]]]))
        XCTAssertTrue(p.views[30] === view)
        XCTAssertEqual(p.pool.takes, 2)
        XCTAssertEqual(p.listRowDependencyBuilds, buildsBefore, "the rows' dependencies are not built again")
        // Idle parked rows with kept interactions do not force needsBatchSync on unrelated batches.
        p.apply(wireBatch([collections([]), ["op": "destroy", "id": 30], ["op": "destroy", "id": 31],
                           ["op": "children", "id": 1, "ids": []]]))
        XCTAssertTrue(p.pool.isParked(view))
        XCTAssertFalse(p.menus.context.needsBatchSync, "idle parked views do not demand a menu sync")
    }

    /// #3312: opening a shared custom menu via `agentShow(from:)` marks only that invoking row's
    /// `MenuButton` touched; an untouched sibling row targeting the same popover still parks and recycles.
    func testAgentShowWithFromMarksOnlyTheInvokingRowsMenuButton() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        func customRow(_ base: Int, y: Double) -> [[String: Any]] {
            [["op": "create", "id": base, "kind": "view", "props": ["testId": "r-\(base)"]],
             ["op": "create", "id": base + 1, "kind": "button", "handlers": ["press"],
              "props": ["testId": "inv-\(base)", "popovertarget": "shared", "accessibilityLabel": "More"]],
             ["op": "children", "id": base, "ids": [base + 1]],
             ["op": "frame", "id": base, "x": 0.0, "y": y, "w": 300.0, "h": 44.0],
             ["op": "frame", "id": base + 1, "x": 0.0, "y": 0.0, "w": 44.0, "h": 44.0]]
        }
        p.apply(wireBatch([collections([10, 20]),
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["popover": "auto", "id": "shared", "accessibilityRole": "menu"]],
            ["op": "create", "id": 3, "kind": "button", "handlers": ["press"], "props": ["accessibilityLabel": "Copy"]],
            ["op": "create", "id": 9, "kind": "view"]]
            + customRow(10, y: 0) + customRow(20, y: 44)
            + [["op": "children", "id": 1, "ids": [10, 20]], ["op": "children", "id": 2, "ids": [3]],
               ["op": "children", "id": 9, "ids": [1, 2]], ["op": "roots", "ids": [9]],
               ["op": "frame", "id": 9, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
               ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 600.0],
               ["op": "content", "id": 1, "w": 300.0, "h": 2000.0],
               ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 180.0, "h": 60.0],
               ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 180.0, "h": 44.0]]))
        let pop = try XCTUnwrap(p.views[2]), row10 = try XCTUnwrap(p.views[10]), row20 = try XCTUnwrap(p.views[20])
        p.menus.agentShow(pop, named: "shared", from: 11, invoked: true)
        p.menus.drop(pop.id)
        // Untouched row 20 stays eligible to park and recycle to row 30; touched row 10 does not.
        p.apply(wireBatch([collections([10, 30]), ["op": "destroy", "id": 20], ["op": "destroy", "id": 21]]
            + customRow(30, y: 44) + [["op": "children", "id": 1, "ids": [10, 30]]]))
        XCTAssertTrue(p.views[30] === row20, "untouched sibling row 20 must still recycle after agentShow(from: 11)")
        p.apply(wireBatch([collections([40, 30]), ["op": "destroy", "id": 10], ["op": "destroy", "id": 11]]
            + customRow(40, y: 0) + [["op": "children", "id": 1, "ids": [40, 30]]]))
        XCTAssertFalse(p.views[40] === row10, "invoked row 10's MenuButton was marked touched")
        // With `from: nil`, fall back to marking every overlay targeting `pop`.
        p.menus.agentShow(pop, named: "shared", from: nil, invoked: true)
        p.menus.drop(pop.id)
        let row30 = try XCTUnwrap(p.views[30])
        p.apply(wireBatch([collections([40, 50]), ["op": "destroy", "id": 30], ["op": "destroy", "id": 31]]
            + customRow(50, y: 44) + [["op": "children", "id": 1, "ids": [40, 50]]]))
        XCTAssertFalse(p.views[50] === row30, "nil `from:` marks all overlays targeting the popover")
    }

    /// #3312: VoiceOver `adjustKeys` revalidates incarnation after `keyDown`, so replacing a pooled
    /// spinbutton row during `keyDown` never runs `step()` or delivers `keyUp` to the replacement row.
    func testAdjustKeysSkipsStepAndKeyUpWhenKeyDownReplacesRow() throws {
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        func spinRow(_ base: Int) -> [[String: Any]] {
            [["op": "create", "id": base, "kind": "view"],
             ["op": "create", "id": base + 1, "kind": "view", "handlers": ["key", "keyup"],
              "props": ["accessibilityRole": "spinbutton", "accessibilityValueNow": "1"]],
             ["op": "children", "id": base, "ids": [base + 1]],
             ["op": "frame", "id": base, "x": 0.0, "y": 0.0, "w": 300.0, "h": 44.0],
             ["op": "frame", "id": base + 1, "x": 0.0, "y": 0.0, "w": 120.0, "h": 44.0]]
        }
        p.apply(wireBatch([collections([10]),
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 9, "kind": "view"]]
            + spinRow(10)
            + [["op": "children", "id": 1, "ids": [10]], ["op": "children", "id": 9, "ids": [1]], ["op": "roots", "ids": [9]],
               ["op": "frame", "id": 9, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
               ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 600.0],
               ["op": "content", "id": 1, "w": 300.0, "h": 2000.0]]))
        let spin = try XCTUnwrap(p.views[11])
        var keyDowns: [UInt32] = [], keyUps: [UInt32] = [], steps = 0
        p.onKey = { id, press in
            if press.up {
                keyUps.append(id)
                return
            }
            keyDowns.append(id)
            if id == 11 {
                p.apply(wireBatch([self.collections([20]), ["op": "destroy", "id": 10], ["op": "destroy", "id": 11]]
                    + spinRow(20) + [["op": "children", "id": 1, "ids": [20]]]))
            }
        }
        spin.adjustKeys(up: true, vertical: true) { steps += 1 }
        XCTAssertTrue(p.views[21] === spin, "pooled spinbutton view was reused by row 20")
        XCTAssertEqual(keyDowns, [11])
        XCTAssertEqual(steps, 0, "step() must not run for replacement row 20")
        XCTAssertEqual(keyUps, [], "keyup must not fire on replacement row 20")

        // An unreplaced row still receives keyDown, step(), and keyUp.
        spin.adjustKeys(up: true, vertical: true) { steps += 1 }
        XCTAssertEqual(keyDowns, [11, 21])
        XCTAssertEqual(steps, 1)
        XCTAssertEqual(keyUps, [21])
    }

    /// #3312: an addressed agent `tap` captures `NodeRef` before `awaitAppOverlay` and refuses the
    /// tap if the target row is recycled while waiting; and a `type` shortcut receipt reports the
    /// invoked button's id even when `pressShortcut` recycles its row.
    func testAddressedTapRefusesRecycledTargetAfterOverlayWaitAndShortcutReceiptKeepsOriginalID() throws {
        let session = ExactApp.shared.makeSession(label: "agent-pool-guards")
        defer { session.destroy(); window?.isHidden = true }
        let p = session.presenter
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
        window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 800)
        window.rootViewController = UIViewController()
        window.makeKeyAndVisible()
        p.viewport.frame = window.bounds
        window.rootViewController?.view.addSubview(p.viewport)
        let agent = Agent(session: session)
        func btnRow(_ base: Int) -> [[String: Any]] {
            [["op": "create", "id": base, "kind": "view"],
             ["op": "create", "id": base + 1, "kind": "button", "handlers": ["press"],
              "props": ["testId": "btn-\(base)", "accessibilityLabel": "Go", "accessibilityKeyShortcuts": "k"]],
             ["op": "children", "id": base, "ids": [base + 1]],
             ["op": "frame", "id": base, "x": 0.0, "y": 0.0, "w": 300.0, "h": 44.0],
             ["op": "frame", "id": base + 1, "x": 0.0, "y": 0.0, "w": 120.0, "h": 44.0]]
        }
        p.apply(wireBatch([collections([10]),
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 8, "kind": "view", "props": ["testId": "outside"]],
            ["op": "create", "id": 9, "kind": "view"]]
            + btnRow(10)
            + [["op": "children", "id": 1, "ids": [10]], ["op": "children", "id": 9, "ids": [8, 1]], ["op": "roots", "ids": [9]],
               ["op": "frame", "id": 9, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
               ["op": "frame", "id": 8, "x": 0.0, "y": 700.0, "w": 100.0, "h": 44.0],
               ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 600.0],
               ["op": "content", "id": 1, "w": 300.0, "h": 2000.0]]))

        // 1. Addressed tap across `awaitAppOverlay`: an animating overlay covers row 10; while waiting,
        // row 10 is recycled into row 20 and the overlay leaves. The tap must refuse instead of pressing 21.
        let btn11 = try XCTUnwrap(p.views[11])
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }
        let overlay = UIView(frame: window.bounds)
        window.addSubview(overlay)
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = 1.0; fade.toValue = 0.0; fade.duration = 0.5
        overlay.layer.add(fade, forKey: "fade")
        let swap = Timer(timeInterval: 0.04, repeats: false) { _ in
            p.apply(wireBatch([self.collections([20]), ["op": "destroy", "id": 10], ["op": "destroy", "id": 11]]
                + btnRow(20) + [["op": "children", "id": 1, "ids": [20]]]))
            overlay.layer.removeAllAnimations()
            overlay.removeFromSuperview()
        }
        RunLoop.main.add(swap, forMode: .common)
        let tapReply = agent.tap(["id": 11])
        XCTAssertTrue(p.views[21] === btn11, "pooled button view was reused by row 20 during overlay wait")
        XCTAssertNotNil(tapReply["error"], "tap must refuse after target incarnation changed: \(tapReply)")
        XCTAssertEqual(pressed, [], "replacement row 20 must not be pressed")

        // 2. `type` shortcut receipt: shortcut on 21 replaces row 20 with row 30 (reusing the same NodeView).
        p.onPress = { id in
            pressed.append(id)
            if id == 21 {
                p.apply(wireBatch([self.collections([30]), ["op": "destroy", "id": 20], ["op": "destroy", "id": 21]]
                    + btnRow(30) + [["op": "children", "id": 1, "ids": [30]]]))
            }
        }
        let typeReply = agent.type(["id": 8, "key": "k"])
        XCTAssertTrue(p.views[31] === btn11, "pooled button view was reused by row 30 during pressShortcut")
        XCTAssertEqual(pressed, [21])
        XCTAssertEqual(typeReply["shortcut"] as? Int, 21, "receipt must report original button id 21, not reused 31: \(typeReply)")
    }
}
#endif
