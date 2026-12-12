#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactGroupedLists
@testable import ExactCollections

/// Issue #3900: `layout` and `tap <grip> drag to <grip>` on an authored `reorderFor` grip in a
/// grouped list must resolve to UIKit's live reorder control (public API only, with or without
/// UIKit's accessibility runtime loaded), refuse when off-screen, reveal cleanly, and reorder rows.
final class GroupedReorderAgentIOSTests: GroupedListFixture {
    private func bootPlan(_ envKey: String, label: String, frame: CGRect = CGRect(x: 0, y: 0, width: 393, height: 852), scene: UIWindowScene? = nil) throws -> (ExactSession, Agent, UIWindow) {
        ExactCollections.install()
        ExactGroupedLists.install()
        let path = try XCTUnwrap(ProcessInfo.processInfo.environment[envKey], envKey)
        let session = ExactApp.shared.makeSession(label: label)
        let view = ExactView(session: session), root = UIViewController()
        let win = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: frame)
        if scene == nil { win.frame = frame }
        win.rootViewController = root
        win.makeKeyAndVisible()
        view.frame = root.view.bounds
        root.view.addSubview(view)
        XCTAssertNil(session.boot(plan: try Data(contentsOf: URL(fileURLWithPath: path)), size: view.bounds.size).error)
        view.layoutIfNeeded()
        let agent = Agent(session: session)
        XCTAssertEqual(agent.clock(["settle": true])["settled"] as? Bool, true)
        win.layoutIfNeeded()
        return (session, agent, win)
    }

    private func node(_ testId: String, in p: Presenter) throws -> NodeView {
        try XCTUnwrap(p.views.values.first { $0.props["testId"] == testId }, testId)
    }

    private func rowsState(of session: ExactSession) throws -> [String] {
        let state = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(session.agent(#"{"op":"state"}"#).utf8)) as? [String: Any])
        return try XCTUnwrap((state["slots"] as? [String: Any])?["rows"] as? [String])
    }

    private func layoutEntry(for id: UInt32, in layout: [String: Any]) -> [String: Any]? {
        (layout["nodes"] as? [[String: Any]])?.first { ($0["id"] as? Int) == Int(id) }
    }

    func testDrawnReorderControlResolvesAcrossAllAccessoriesWithoutAccessibilityRuntime() throws {
        ExactCollections.install()
        ExactGroupedLists.install()
        let rows: [Row] = [
            Row(view: 10, reorderKey: "a", reorderGrip: 110, title: "Plain", accessory: "none"),
            Row(view: 11, reorderKey: "b", reorderGrip: 111, title: "Disclosure", accessory: "disclosure", pressable: true),
            Row(view: 12, reorderKey: "c", reorderGrip: 112, title: "Checkmark", accessory: "checkmark"),
            Row(view: 13, reorderKey: "d", reorderGrip: 113, title: "Toggle", accessory: "toggle", target: 213),
            Row(view: 14, reorderKey: "e", reorderGrip: 114, title: "Detail", accessory: "detail", target: 214),
        ]
        let p = presenter { GroupedListModel(sections: [GroupedListModel.Section(view: 2, rows: rows)]) }
        p.apply(wireBatch([
            ["op": "create", "id": 110, "kind": "view", "props": ["reorderFor": "items", "testId": "grip-a"]],
            ["op": "create", "id": 111, "kind": "view", "props": ["reorderFor": "items", "testId": "grip-b"]],
            ["op": "create", "id": 112, "kind": "view", "props": ["reorderFor": "items", "testId": "grip-c"]],
            ["op": "create", "id": 113, "kind": "view", "props": ["reorderFor": "items", "testId": "grip-d"]],
            ["op": "create", "id": 114, "kind": "view", "props": ["reorderFor": "items", "testId": "grip-e"]],
            ["op": "create", "id": 213, "kind": "control", "props": ["type": "checkbox", "checked": "true"]],
            ["op": "create", "id": 214, "kind": "button", "handlers": ["press"]],
            ["op": "props", "id": 1, "set": ["id": "items"]],
            ["op": "create", "id": 13, "kind": "view"],
            ["op": "create", "id": 14, "kind": "view"],
            ["op": "children", "id": 10, "ids": [110]],
            ["op": "children", "id": 11, "ids": [111]],
            ["op": "children", "id": 12, "ids": [112]],
            ["op": "children", "id": 13, "ids": [113, 213]],
            ["op": "children", "id": 14, "ids": [114, 214]],
            ["op": "children", "id": 2, "ids": [10, 11, 12, 13, 14]],
        ]))
        let list = try list(p)
        list.update(GroupedListModel(sections: [GroupedListModel.Section(view: 2, rows: rows)]))
        var snap = list.source.snapshot()
        snap.reconfigureItems(rows.map(\.view))
        list.source.apply(snap, animatingDifferences: false)
        list.collection.layoutIfNeeded()

        for row in rows {
            let grip = try XCTUnwrap(p.views[try XCTUnwrap(row.reorderGrip)])
            let cell = try XCTUnwrap(list.cell(row.view) as? GroupedCell)
            cell.layoutIfNeeded()
            let control = try XCTUnwrap(cell.drawnReorderControl, "row \(row.title ?? "")")
            XCTAssertTrue(control is UIControl)
            XCTAssertTrue(control.isUserInteractionEnabled)
            XCTAssertGreaterThan(control.bounds.width, 0)
            XCTAssertGreaterThan(control.bounds.height, 0)
            XCTAssertFalse(control === cell.toggle)
            XCTAssertFalse(control === list.accessory(row.view))
            guard case .view(let shown, let port)? = host(p).shown(grip) else {
                return XCTFail("shown(grip) must resolve to reorder control for \(row.title ?? "")")
            }
            XCTAssertTrue(shown === control)
            XCTAssertTrue(port === list.collection)
            let part = try XCTUnwrap(GroupedListHost.part(control))
            XCTAssertEqual(part["row"] as? Int, Int(row.view))
            XCTAssertEqual(part["part"] as? String, "reorder")
            XCTAssertEqual(part["target"] as? Int, Int(grip.id))
            if row.accessory == "toggle" {
                let togglePart = try XCTUnwrap(GroupedListHost.part(cell.toggle))
                XCTAssertEqual(togglePart["part"] as? String, "switch")
            } else if row.accessory == "detail" {
                let detailPart = try XCTUnwrap(GroupedListHost.part(list.accessory(row.view)))
                XCTAssertEqual(detailPart["part"] as? String, "detail")
            }
        }
    }

    func testCustomAndStandardGroupedGripLayoutAndAimResolveToReorderControl() throws {
        // Custom rows with input + reorderFor grip (exact #3900 repro).
        do {
            let (session, agent, win) = try bootPlan("EXACT_GROUPED_REORDER_GRIP_PLAN", label: "grip-custom-layout")
            defer { session.destroy(); win.isHidden = true }
            let p = session.presenter
            let gripA = try node("grip-a", in: p), gripC = try node("grip-c", in: p), rowA = try node("row-a", in: p)
            XCTAssertTrue(gripA.isHidden, "authored grip stays hidden in custom row")
            XCTAssertEqual(gripA.bounds.size, .zero, "authored grip takes no layout room")

            let layout = agent.layout()
            let boxA = try XCTUnwrap(layoutEntry(for: gripA.id, in: layout))
            let boxC = try XCTUnwrap(layoutEntry(for: gripC.id, in: layout))
            let wA = try XCTUnwrap(boxA["w"] as? Double), hA = try XCTUnwrap(boxA["h"] as? Double)
            let yA = try XCTUnwrap(boxA["y"] as? Double), yC = try XCTUnwrap(boxC["y"] as? Double)
            XCTAssertGreaterThan(wA, 10)
            XCTAssertGreaterThan(hA, 20)
            XCTAssertGreaterThan(yC, yA + 40, "third grip sits two rows below first")

            let detail = agent.layout(["id": Int(gripA.id)])
            let detailNode = try XCTUnwrap(detail["node"] as? [String: Any])
            let visible = try XCTUnwrap(detailNode["visible"] as? [String: Any])
            let native = try XCTUnwrap(detailNode["native"] as? [String: Any])
            let viewport = try XCTUnwrap((detailNode["space"] as? [String: Any])?["viewport"] as? [String: Any])
            XCTAssertEqual(visible["hidden"] as? Bool, false)
            XCTAssertEqual(visible["inViewport"] as? Bool, true)
            XCTAssertEqual(visible["clipped"] as? Bool, false)
            XCTAssertEqual(native["view"] as? String, "UICollectionViewListCell reorder control")
            XCTAssertEqual(try XCTUnwrap(viewport["w"] as? Double), wA, accuracy: 0.1)
            XCTAssertEqual(try XCTUnwrap(viewport["h"] as? Double), hA, accuracy: 0.1)

            // Aim must hit UIKit's reorder control rather than being obscured by the row's TextField.
            let aim = agent.aim(["id": Int(gripA.id), "aim": [:]])
            XCTAssertNil(aim["error"], "\(aim)")
            let aimed = try XCTUnwrap(aim["aim"] as? [String: Any])
            let projected = try XCTUnwrap(aimed["projected"] as? [String: Any])
            XCTAssertEqual(projected["row"] as? Int, Int(rowA.id))
            XCTAssertEqual(projected["part"] as? String, "reorder")
            XCTAssertEqual(projected["target"] as? Int, Int(gripA.id))
            let at = try XCTUnwrap(aimed["at"] as? [Double])
            XCTAssertEqual(at[0], try XCTUnwrap(boxA["x"] as? Double) + wA / 2, accuracy: 0.5)
            XCTAssertEqual(at[1], yA + hA / 2, accuracy: 0.5)
        }

        // Standard rows with reorderFor grip (`grouped-settings.contract`).
        do {
            let (session, agent, win) = try bootPlan("EXACT_GROUPED_SETTINGS_PLAN", label: "grip-standard-layout")
            defer { session.destroy(); win.isHidden = true }
            let p = session.presenter
            let moveAccount = try node("move-Account", in: p), rowAccount = try node("row-Account", in: p)
            let box = try XCTUnwrap(layoutEntry(for: moveAccount.id, in: agent.layout()))
            XCTAssertGreaterThan(try XCTUnwrap(box["w"] as? Double), 10)
            XCTAssertGreaterThan(try XCTUnwrap(box["h"] as? Double), 20)
            let aim = agent.aim(["id": Int(moveAccount.id), "aim": [:]])
            XCTAssertNil(aim["error"], "\(aim)")
            let projected = try XCTUnwrap((aim["aim"] as? [String: Any])?["projected"] as? [String: Any])
            XCTAssertEqual(projected["row"] as? Int, Int(rowAccount.id))
            XCTAssertEqual(projected["part"] as? String, "reorder")
        }
    }

    func testOffscreenGroupedGripRefusesAimOmitsBoxAndRevealsCleanly() throws {
        // Custom rows in a short viewport so the last row starts scrolled out of the port.
        do {
            let (session, agent, win) = try bootPlan("EXACT_GROUPED_REORDER_GRIP_PLAN", label: "grip-offscreen-custom",
                                                     frame: CGRect(x: 0, y: 0, width: 393, height: 260))
            defer { session.destroy(); win.isHidden = true }
            let p = session.presenter
            let expand = try node("expand", in: p)
            XCTAssertNil(agent.tap(["id": Int(expand.id)])["error"])
            XCTAssertEqual(agent.clock(["settle": true])["settled"] as? Bool, true)
            win.layoutIfNeeded()

            let grip0 = try node("grip-r0", in: p), grip14 = try node("grip-r14", in: p)
            XCTAssertNotNil(layoutEntry(for: grip0.id, in: agent.layout()))
            XCTAssertNil(layoutEntry(for: grip14.id, in: agent.layout()), "off-screen grip must not emit a bogus 0x0 box")
            let offDetail = try XCTUnwrap(agent.layout(["id": Int(grip14.id)])["node"] as? [String: Any])
            XCTAssertNotNil((offDetail["space"] as? [String: Any])?["unavailable"])
            XCTAssertEqual((offDetail["visible"] as? [String: Any])?["inViewport"] as? Bool, false)
            let offAim = agent.aim(["id": Int(grip14.id), "aim": [:]])
            XCTAssertTrue((offAim["error"] as? String)?.contains("outside the list's port") == true, "\(offAim)")

            let revealed = agent.reveal(["id": Int(grip14.id)])
            XCTAssertNil(revealed["error"], "\(revealed)")
            XCTAssertEqual(revealed["scrolled"] as? Bool, true)
            XCTAssertNil(revealed["from"], "off-screen grip had no on-screen box before reveal")
            XCTAssertNotNil(layoutEntry(for: grip14.id, in: agent.layout()), "revealed grip now reports its control box")
            XCTAssertNil(agent.aim(["id": Int(grip14.id), "aim": [:]])["error"])
            XCTAssertNil(layoutEntry(for: grip0.id, in: agent.layout()), "top grip scrolled off-screen is now omitted")
        }

        // Standard rows in a short viewport: reveal scrolls an off-screen standard grip into view.
        do {
            let (session, agent, win) = try bootPlan("EXACT_GROUPED_SETTINGS_PLAN", label: "grip-offscreen-standard",
                                                     frame: CGRect(x: 0, y: 0, width: 393, height: 220))
            defer { session.destroy(); win.isHidden = true }
            let p = session.presenter
            let moveStorage = try node("move-Storage", in: p)
            XCTAssertNil(layoutEntry(for: moveStorage.id, in: agent.layout()))
            XCTAssertTrue((agent.aim(["id": Int(moveStorage.id), "aim": [:]])["error"] as? String)?.contains("outside the list's port") == true)
            let revealed = agent.reveal(["id": Int(moveStorage.id)])
            XCTAssertNil(revealed["error"], "\(revealed)")
            XCTAssertEqual(revealed["scrolled"] as? Bool, true)
            XCTAssertNotNil(layoutEntry(for: moveStorage.id, in: agent.layout()))
            XCTAssertNil(agent.aim(["id": Int(moveStorage.id), "aim": [:]])["error"])
        }
    }

    func testRealTouchDragBetweenGroupedGripsReordersDownwardAndUpward() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "real touches reach UIKit") }
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "dragging a grouped-list reorder grip runs through UIKit's real touch recognizer")
        }
        let touch = try TouchRunner(self)
        defer { touch.connection.cancel() }
        let (session, agent, win) = try bootPlan("EXACT_GROUPED_REORDER_GRIP_PLAN", label: "grip-real-drag", scene: scene)
        defer { session.destroy(); win.isHidden = true }
        let p = session.presenter
        touch.waitForWindow(win)
        XCTAssertEqual(try rowsState(of: session), ["a", "b", "c"])

        func dragGrip(_ fromId: String, to toId: String) throws {
            let fromNode = try node(fromId, in: p), toNode = try node(toId, in: p)
            let layout = agent.layout()
            let fromBox = try XCTUnwrap(layoutEntry(for: fromNode.id, in: layout), fromId)
            let toBox = try XCTUnwrap(layoutEntry(for: toNode.id, in: layout), toId)
            let aim = agent.aim(["id": Int(fromNode.id), "aim": [:]])
            XCTAssertNil(aim["error"], "\(aim)")
            let aimed = try XCTUnwrap(aim["aim"] as? [String: Any])
            let projected = try XCTUnwrap(aimed["projected"] as? [String: Any])
            XCTAssertEqual(projected["part"] as? String, "reorder")
            let (fx, fy, fw, fh) = (try XCTUnwrap(fromBox["x"] as? Double), try XCTUnwrap(fromBox["y"] as? Double),
                                    try XCTUnwrap(fromBox["w"] as? Double), try XCTUnwrap(fromBox["h"] as? Double))
            let (tx, ty, tw, th) = (try XCTUnwrap(toBox["x"] as? Double), try XCTUnwrap(toBox["y"] as? Double),
                                    try XCTUnwrap(toBox["w"] as? Double), try XCTUnwrap(toBox["h"] as? Double))
            let dx = (tx + tw / 2) - (fx + fw / 2), dy = (ty + th / 2) - (fy + fh / 2)
            let winStart = try XCTUnwrap(aimed["window"] as? [Double])
            let startPt = CGPoint(x: winStart[0], y: winStart[1])
            let endPt = CGPoint(x: startPt.x + dx, y: startPt.y + dy)
            var req = try TouchRunner.aim(startPt, in: win)
            let endReq = try TouchRunner.aim(endPt, in: win)
            let distance = hypot(dx, dy)
            req.merge(["op": "drag", "to": endReq["point"]!, "screenTo": endReq["screen"]!,
                       "velocity": max(100, distance / 0.25), "press": 0.02, "hold": 0.05]) { _, new in new }
            XCTAssertEqual(try touch.ask(req)["done"] as? Bool, true)
        }

        // Downward drag: first grip to third -> ["b", "c", "a"]
        try dragGrip("grip-a", to: "grip-c")
        waitFor("downward grip drag reorders rows", cap: 5) {
            (try? self.rowsState(of: session)) == ["b", "c", "a"]
        }
        XCTAssertEqual(try rowsState(of: session), ["b", "c", "a"])
        XCTAssertEqual(agent.clock(["settle": true])["settled"] as? Bool, true)
        waitFor("grouped list finishes reorder sync", cap: 5) {
            self.host(p).lists.values.allSatisfy { $0.movingRow == nil }
        }
        win.layoutIfNeeded()

        // Upward drag: third grip (now "a") back to first (now "b") -> ["a", "b", "c"]
        try dragGrip("grip-a", to: "grip-b")
        waitFor("upward grip drag reorders rows", cap: 5) {
            (try? self.rowsState(of: session)) == ["a", "b", "c"]
        }
        XCTAssertEqual(try rowsState(of: session), ["a", "b", "c"])
    }
}
#endif
