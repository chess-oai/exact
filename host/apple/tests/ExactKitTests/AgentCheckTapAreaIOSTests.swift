#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit

/// `check` on UIKit (LLP 1116.003 D8) observes a control where it takes a touch
/// in the window: by slop alone when its box is off the screen or empty. The
/// boxes and the answers are those of the tap-area fixture in
/// `host/web/agent-check.test.mjs`.
final class AgentCheckTapAreaIOSTests: XCTestCase {
    private final class Touch: UITouch {
        let target: UIView
        let point: CGPoint?
        init(_ target: UIView, at point: CGPoint? = nil) { self.target = target; self.point = point; super.init() }
        override var view: UIView? { target }
        override func location(in view: UIView?) -> CGPoint {
            target.convert(point ?? CGPoint(x: target.bounds.midX, y: target.bounds.midY), to: view)
        }
    }
    private final class TouchConsumingView: UIView {
        var touches = 0
        override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) { self.touches += 1 }
        override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {}
    }
    private var window: UIWindow?
    private var session: ExactSession?
    private func resetMounted() {
        session?.presenter.menus.reset()
        session?.destroy(); session = nil; window?.isHidden = true; window = nil
    }
    private func withAgentPaints(_ painted: Bool, _ body: () throws -> Void) rethrows {
        let saved = ExactEnv.agentPaints
        ExactEnv.agentPaints = painted
        defer { ExactEnv.agentPaints = saved }
        try body()
    }
    override func tearDown() {
        resetMounted(); super.tearDown()
    }

    func testAControlWhoseTapAreaAloneIsInTheWindowIsObserved() throws {
        let session = ExactApp.shared.makeSession(label: "agent-check-tap-area")
        self.session = session
        let p = session.presenter
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
        let window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 800)
        window.rootViewController = UIViewController()
        window.makeKeyAndVisible()
        self.window = window
        p.viewport.frame = window.bounds
        window.rootViewController?.view.addSubview(p.viewport)
        let right: [String: Any] = ["hit_slop_right": 12]
        let around: [String: Any] = ["hit_slop_top": 22, "hit_slop_right": 22, "hit_slop_bottom": 22, "hit_slop_left": 22]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "handlers": ["press"], "style": right],
            ["op": "create", "id": 3, "kind": "view", "handlers": ["press"]],
            ["op": "create", "id": 4, "kind": "view", "handlers": ["press"], "style": around],
            ["op": "create", "id": 5, "kind": "view", "handlers": ["press"], "style": right],
            ["op": "create", "id": 6, "kind": "view", "style": ["overflow_x": "hidden", "overflow_y": "hidden"]],
            ["op": "create", "id": 7, "kind": "view", "handlers": ["press"], "style": right],
            ["op": "create", "id": 8, "kind": "view"],
            ["op": "create", "id": 9, "kind": "view", "handlers": ["press"], "style": right],
            ["op": "create", "id": 10, "kind": "text", "props": ["text": "Tap"], "handlers": ["press"], "style": around],
            ["op": "children", "id": 6, "ids": [7]], ["op": "children", "id": 8, "ids": [9]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5, 6, 8, 10]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 800],
            ["op": "frame", "id": 2, "x": -16, "y": 20, "w": 16, "h": 16],
            ["op": "frame", "id": 3, "x": 14, "y": 20, "w": 16, "h": 16],
            ["op": "frame", "id": 4, "x": 100, "y": 100, "w": 0, "h": 0],
            ["op": "frame", "id": 5, "x": -40, "y": 60, "w": 16, "h": 16],
            ["op": "frame", "id": 6, "x": -16, "y": 140, "w": 16, "h": 16],
            ["op": "frame", "id": 7, "x": 0, "y": 0, "w": 16, "h": 16],
            ["op": "frame", "id": 8, "x": -200, "y": 160, "w": 188, "h": 16],
            ["op": "frame", "id": 9, "x": 0, "y": 0, "w": 200, "h": 16],
            ["op": "frame", "id": 10, "x": 300, "y": 100, "w": 0, "h": 16],
        ]))
        p.viewport.layoutIfNeeded()
        let items = try XCTUnwrap(Agent(session: session).check([:])["items"] as? [[String: Any]])
        let controls = items.filter { $0["control"] != nil }
        XCTAssertEqual(controls.compactMap { $0["id"] as? Int }, [2, 3, 4, 9, 10], "5's slop ends before the window, and 6 clips 7's")
        guard controls.count == 5 else { return }
        let press: [String: Any] = ["control": "press", "sized": "author", "tapAreaOnly": true]
        XCTAssertEqual(controls[0] as NSDictionary, press.merging(["id": 2, "x": -16, "y": 20, "w": 16, "h": 16, "reach": [[0, 20, 12, 36]]]) { x, _ in x } as NSDictionary)
        XCTAssertEqual(["x", "y", "w", "h"].map { controls[1][$0] as? Double }, [14, 20, 16, 16])
        XCTAssertNil(controls[1]["reach"])
        XCTAssertNil(controls[1]["tapAreaOnly"])
        XCTAssertEqual(controls[2] as NSDictionary, press.merging(["id": 4, "x": 100, "y": 100, "w": 0, "h": 0, "reach": [[78, 78, 122, 122]]]) { x, _ in x } as NSDictionary)
        XCTAssertEqual(controls[3] as NSDictionary, press.merging(["id": 9, "x": -200, "y": 160, "w": 200, "h": 16, "reach": [[0, 160, 12, 176]]]) { x, _ in x } as NSDictionary)
        // A paragraph squeezed to no width keeps that item beside its control's.
        XCTAssertEqual(controls[4] as NSDictionary, press.merging(["id": 10, "x": 300, "y": 100, "w": 0, "h": 16, "reach": [[278, 78, 322, 138]]]) { x, _ in x } as NSDictionary)
        XCTAssertTrue(items.contains { $0["id"] as? Int == 10 && $0["squeezed"] as? Bool == true && $0["control"] == nil })
        XCTAssertTrue(window.hitTest(CGPoint(x: 6, y: 28), with: nil) === p.views[2])
        XCTAssertTrue(window.hitTest(CGPoint(x: 110, y: 90), with: nil) === p.views[4])
    }

    private func mounted(_ ops: [[String: Any]], configure: ((Presenter) -> Void)? = nil) -> (Presenter, UIWindow, Agent) {
        let session = ExactApp.shared.makeSession(label: "agent-check-tap-area")
        self.session = session
        let p = session.presenter
        configure?(p)
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
        let window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 800)
        window.rootViewController = UIViewController()
        window.makeKeyAndVisible()
        self.window = window
        p.viewport.frame = window.bounds
        window.rootViewController?.view.addSubview(p.viewport)
        p.apply(wireBatch(ops))
        p.viewport.layoutIfNeeded()
        return (p, window, Agent(session: session))
    }

    private func menuOps(rootChildren: [Int], extra: [[String: Any]] = []) -> [[String: Any]] {
        [
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 90, "kind": "view", "props": ["id": "m", "popover": "auto", "accessibilityRole": "menu", "accessibilityLabel": "Actions"]],
            ["op": "create", "id": 91, "kind": "button", "handlers": ["press"], "props": ["popovertarget": "m", "popovertargetaction": "hide"]],
            ["op": "create", "id": 92, "kind": "text", "props": ["text": "One"]],
            ["op": "children", "id": 91, "ids": [92]],
            ["op": "children", "id": 90, "ids": [91]],
        ] + extra + [
            ["op": "children", "id": 1, "ids": rootChildren + [90]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 800],
            ["op": "frame", "id": 90, "x": 0, "y": 0, "w": 180, "h": 88],
            ["op": "frame", "id": 91, "x": 0, "y": 0, "w": 180, "h": 44],
            ["op": "frame", "id": 92, "x": 0, "y": 0, "w": 180, "h": 44],
        ]
    }

    func testCustomMenuInvokerMatchesPressButtonReachInBothPresentationModes() throws {
        let ops = menuOps(rootChildren: [2, 4, 6], extra: [
            ["op": "create", "id": 2, "kind": "button", "props": ["popovertarget": "m", "accessibilityLabel": "More", "testId": "menu-button"],
             "style": ["appearance": "none", "background_color": [221, 221, 221, 255]]],
            ["op": "create", "id": 3, "kind": "image", "props": ["src": "symbol:more"]],
            ["op": "create", "id": 4, "kind": "button", "handlers": ["press"], "props": ["accessibilityLabel": "Plain", "testId": "plain-button"],
             "style": ["appearance": "none", "background_color": [221, 221, 221, 255]]],
            ["op": "create", "id": 5, "kind": "image", "props": ["src": "symbol:more"]],
            ["op": "create", "id": 6, "kind": "button", "handlers": ["press"], "props": ["popovertarget": "m", "accessibilityLabel": "Both", "testId": "both-button"],
             "style": ["appearance": "none", "background_color": [221, 221, 221, 255]]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 4, "ids": [5]],
            ["op": "frame", "id": 2, "x": 16, "y": 142, "w": 47, "h": 47],
            ["op": "frame", "id": 3, "x": 11, "y": 11, "w": 24, "h": 24],
            ["op": "frame", "id": 4, "x": 75, "y": 142, "w": 47, "h": 47],
            ["op": "frame", "id": 5, "x": 11, "y": 11, "w": 24, "h": 24],
            ["op": "frame", "id": 6, "x": 134, "y": 142, "w": 47, "h": 47],
        ])
        for painted in [false, true] {
            let mode = painted ? "agentPaints" : "platform"
            try withAgentPaints(painted) {
                defer { resetMounted() }
                let (p, _, agent) = mounted(ops) {
                    $0.session = nil
                    $0.onIntrinsic = nil
                    $0.onCovers = nil
                }
                let menuButton = try XCTUnwrap(p.views[2]), bothButton = try XCTUnwrap(p.views[6])
                XCTAssertEqual(menuButton.subviews.contains { $0 is MenuButton }, !painted, "\(mode): MenusIOS manages MenuButton on #2")
                XCTAssertEqual(bothButton.subviews.contains { $0 is MenuButton }, !painted, "\(mode): MenusIOS manages MenuButton on #6")
                let items = try XCTUnwrap(agent.check([:])["items"] as? [[String: Any]])
                XCTAssertEqual(menuButton.subviews.contains { $0 is MenuButton }, !painted, "\(mode): check keeps MenusIOS's overlay state")
                func control(_ id: Int) throws -> [String: Any] {
                    try XCTUnwrap(items.first { $0["id"] as? Int == id && $0["control"] != nil }, "\(mode): #\(id) in \(items)")
                }
                let menu = try control(2), plain = try control(4), both = try control(6)
                for (label, item) in [("menu", menu), ("plain", plain), ("both", both)] {
                    XCTAssertEqual(item["control"] as? String, "button", "\(mode) \(label): \(item)")
                    XCTAssertEqual(item["sized"] as? String, "author", "\(mode) \(label): \(item)")
                    XCTAssertEqual(item["w"] as? Double, 47, "\(mode) \(label)")
                    XCTAssertEqual(item["h"] as? Double, 47, "\(mode) \(label)")
                    XCTAssertNil(item["reach"], "\(mode) \(label) reaches its full 47x47 box: \(item)")
                }
                if painted {
                    let menuPopover = try XCTUnwrap(p.views[90])
                    let t = Touch(menuButton)
                    menuButton.touchesBegan([t], with: nil); menuButton.touchesEnded([t], with: nil)
                    XCTAssertTrue(p.menus.isOpen(menuPopover), "agentPaints: tapping #2 opens the painted menu")
                }
            }
        }
    }

    func testSmallCustomMenuInvokerReportsOwnSizeAndHonoursHitSlop() throws {
        let ops = menuOps(rootChildren: [2], extra: [
            ["op": "create", "id": 2, "kind": "button", "props": ["popovertarget": "m", "testId": "small-menu"],
             "style": ["appearance": "none"]],
            ["op": "frame", "id": 2, "x": 20, "y": 100, "w": 30, "h": 30],
        ])
        let slop: [String: Any] = ["appearance": "none", "hit_slop_top": 7, "hit_slop_right": 7, "hit_slop_bottom": 7, "hit_slop_left": 7]
        for painted in [false, true] {
            let mode = painted ? "agentPaints" : "platform"
            try withAgentPaints(painted) {
                defer { resetMounted() }
                let (p, _, agent) = mounted(ops)
                let menuButton = try XCTUnwrap(p.views[2])
                XCTAssertEqual(menuButton.subviews.contains { $0 is MenuButton }, !painted, mode)
                let smallItems = try XCTUnwrap(agent.check([:])["items"] as? [[String: Any]])
                let small = try XCTUnwrap(smallItems.first { $0["id"] as? Int == 2 && $0["control"] != nil })
                XCTAssertEqual(small["control"] as? String, "button", "\(mode): \(small)")
                XCTAssertEqual(small["sized"] as? String, "author", "\(mode): author-sized menu button must be judged as author")
                XCTAssertEqual(small["w"] as? Double, 30, mode)
                XCTAssertEqual(small["h"] as? Double, 30, mode)
                XCTAssertNil(small["reach"], "\(mode): 30x30 reach equals its box (not 0x0): \(small)")

                p.apply(wireBatch([["op": "style", "id": 2, "style": slop]]))
                XCTAssertEqual(menuButton.subviews.contains { $0 is MenuButton }, !painted, mode)
                let sloppedItems = try XCTUnwrap(agent.check([:])["items"] as? [[String: Any]])
                let slopped = try XCTUnwrap(sloppedItems.first { $0["id"] as? Int == 2 && $0["control"] != nil })
                XCTAssertEqual(slopped["sized"] as? String, "author", mode)
                XCTAssertEqual(slopped["reach"] as? [[Double]], [[13, 93, 57, 137]], "\(mode): 7pt slop expands 30x30 to 44x44")
            }
        }
    }

    func testCustomInvokerHalfCoveredByFrontPressSiblingMatchesPressButton() throws {
        let ops = menuOps(rootChildren: [2, 3, 4, 5, 6], extra: [
            ["op": "create", "id": 2, "kind": "button", "props": ["popovertarget": "m"], "style": ["appearance": "none"]],
            ["op": "create", "id": 3, "kind": "view", "handlers": ["press"]],
            ["op": "create", "id": 4, "kind": "button", "handlers": ["press"], "style": ["appearance": "none"]],
            ["op": "create", "id": 5, "kind": "view", "handlers": ["press"]],
            // Custom invoker holding a native input and an inline link: each keeps its own hit.
            ["op": "create", "id": 6, "kind": "button", "props": ["popovertarget": "m"], "style": ["appearance": "none"]],
            ["op": "create", "id": 7, "kind": "input", "props": ["value": "x"]],
            ["op": "create", "id": 8, "kind": "text", "style": ["font_size": 16]],
            ["op": "paragraph", "id": 8, "runs": [
                ["id": 9, "parent": 8, "paint": true, "props": ["text": "Link", "href": "https://example.com"], "style": [:], "handlers": []],
            ]],
            ["op": "children", "id": 6, "ids": [7, 8]],
            ["op": "frame", "id": 2, "x": 20, "y": 100, "w": 60, "h": 44],
            ["op": "frame", "id": 3, "x": 50, "y": 100, "w": 30, "h": 44],
            ["op": "frame", "id": 4, "x": 20, "y": 180, "w": 60, "h": 44],
            ["op": "frame", "id": 5, "x": 50, "y": 180, "w": 30, "h": 44],
            ["op": "frame", "id": 6, "x": 20, "y": 260, "w": 220, "h": 44],
            ["op": "frame", "id": 7, "x": 10, "y": 4, "w": 80, "h": 36],
            ["op": "frame", "id": 8, "x": 110, "y": 10, "w": 80, "h": 24],
        ])
        for painted in [false, true] {
            let mode = painted ? "agentPaints" : "platform"
            try withAgentPaints(painted) {
                defer { resetMounted() }
                let (p, win, agent) = mounted(ops)
                let items = try XCTUnwrap(agent.check([:])["items"] as? [[String: Any]])
                XCTAssertEqual(try XCTUnwrap(p.views[2]).subviews.contains { $0 is MenuButton }, !painted, mode)
                func reach(_ id: Int) -> [[Double]]? { items.first { $0["id"] as? Int == id && $0["control"] != nil }?["reach"] as? [[Double]] }
                XCTAssertEqual(reach(2), [[20, 100, 50, 144]], "\(mode): only uncovered left half of custom invoker")
                XCTAssertEqual(reach(4), [[20, 180, 50, 224]], "\(mode): matches press button in its place")

                let invoker = try XCTUnwrap(p.views[6]), field = try XCTUnwrap(p.views[7]), para = try XCTUnwrap(p.views[8])
                let fieldCenter = field.convert(CGPoint(x: field.bounds.midX, y: field.bounds.midY), to: win)
                let fieldHit = try XCTUnwrap(win.hitTest(fieldCenter, with: nil))
                XCTAssertTrue(agent.pressReach(from: fieldHit, at: fieldCenter).isOwn(field), "\(mode): native input inside invoker wins its own hit")
                XCTAssertFalse(agent.pressReach(from: fieldHit, at: fieldCenter).isOwn(invoker))
                if painted {
                    let linkRect = try XCTUnwrap(para.inlineRects(try XCTUnwrap(p.inlineText(9))).first)
                    let linkPoint = para.convert(CGPoint(x: linkRect.midX, y: linkRect.midY), to: win)
                    let linkHit = try XCTUnwrap(win.hitTest(linkPoint, with: nil))
                    if case .part(let owner, _, _) = agent.pressReach(from: linkHit, at: linkPoint) {
                        XCTAssertTrue(owner === para, "inline link inside invoker wins its own hit")
                    } else { XCTFail("expected inline link part reach") }
                }
            }
        }
    }

    func testAllInvokerKindsDisabledInertDeadClippedAndAddressedTap() throws {
        var face = ButtonFace()
        face.title = "Menu"
        try withAgentPaints(false) {
        let (p, win, agent) = mounted(menuOps(rootChildren: [2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 14, 20, 22], extra: [
            // Non-menu auto popover target (20) and modal dialog target (22)
            ["op": "create", "id": 20, "kind": "view", "props": ["id": "info", "popover": "auto"]],
            ["op": "create", "id": 21, "kind": "text", "props": ["text": "Details"]],
            ["op": "children", "id": 20, "ids": [21]],
            ["op": "create", "id": 22, "kind": "view", "props": ["id": "dlg", "semanticTag": "dialog"]],
            ["op": "create", "id": 23, "kind": "text", "props": ["text": "Dialog"]],
            ["op": "children", "id": 22, "ids": [23]],
            // 2: custom popover="auto" (non-menu) invoker
            ["op": "create", "id": 2, "kind": "button", "props": ["popovertarget": "info"], "style": ["appearance": "none"]],
            // 3: custom commandfor="dlg" show-modal dialog invoker (30x30 + 7pt slop check too)
            ["op": "create", "id": 3, "kind": "button", "props": ["commandfor": "dlg", "command": "show-modal"], "style": ["appearance": "none"]],
            // 4: default native control-kind button with popovertarget
            ["op": "create", "id": 4, "kind": "control", "props": ["type": "button", "popovertarget": "m"], "style": ["appearance": "auto"]],
            // 5: disabled custom menu invoker
            ["op": "create", "id": 5, "kind": "button", "props": ["popovertarget": "m", "disabled": "true"], "style": ["appearance": "none"]],
            // 6: inert custom menu invoker
            ["op": "create", "id": 6, "kind": "button", "props": ["popovertarget": "m", "inert": "true"], "style": ["appearance": "none"]],
            // 7: dead invoker (missing target id)
            ["op": "create", "id": 7, "kind": "button", "props": ["popovertarget": "missing"], "style": ["appearance": "none"]],
            // 8: non-button view carrying popovertarget
            ["op": "create", "id": 8, "kind": "view", "props": ["popovertarget": "m"]],
            // 9: ancestor-clipped live invoker (11) inside 24x47 overflow=hidden clip
            ["op": "create", "id": 9, "kind": "view", "style": ["overflow_x": "hidden", "overflow_y": "hidden"]],
            ["op": "create", "id": 11, "kind": "button", "props": ["popovertarget": "m"], "style": ["appearance": "none"]],
            ["op": "children", "id": 9, "ids": [11]],
            // 10: ancestor-clipped dead invoker (13) inside overflow=hidden clip
            ["op": "create", "id": 10, "kind": "view", "style": ["overflow_x": "hidden", "overflow_y": "hidden"]],
            ["op": "create", "id": 13, "kind": "button", "props": ["popovertarget": "missing"], "style": ["appearance": "none"]],
            ["op": "children", "id": 10, "ids": [13]],
            // 12: press row holding custom invoker (15) at its middle for addressedPoint
            ["op": "create", "id": 12, "kind": "view", "handlers": ["press"]],
            ["op": "create", "id": 15, "kind": "button", "props": ["popovertarget": "info"], "style": ["appearance": "none"]],
            ["op": "children", "id": 12, "ids": [15]],
            // 14: off-window custom invoker whose slop is clipped by overflow=hidden
            ["op": "create", "id": 14, "kind": "view", "style": ["overflow_x": "hidden", "overflow_y": "hidden"]],
            ["op": "create", "id": 16, "kind": "button", "props": ["popovertarget": "m"], "style": ["appearance": "none", "hit_slop_right": 12]],
            ["op": "children", "id": 14, "ids": [16]],
            ["op": "frame", "id": 20, "x": 0, "y": 0, "w": 160, "h": 80],
            ["op": "frame", "id": 21, "x": 0, "y": 0, "w": 160, "h": 40],
            ["op": "frame", "id": 22, "x": 0, "y": 0, "w": 200, "h": 120],
            ["op": "frame", "id": 23, "x": 0, "y": 0, "w": 200, "h": 40],
            ["op": "frame", "id": 2, "x": 16, "y": 40, "w": 47, "h": 47],
            ["op": "frame", "id": 3, "x": 80, "y": 40, "w": 30, "h": 30],
            ["op": "frame", "id": 4, "x": 140, "y": 40, "w": 80, "h": 44],
            ["op": "frame", "id": 5, "x": 16, "y": 110, "w": 47, "h": 47],
            ["op": "frame", "id": 6, "x": 80, "y": 110, "w": 47, "h": 47],
            ["op": "frame", "id": 7, "x": 140, "y": 110, "w": 47, "h": 47],
            ["op": "frame", "id": 8, "x": 200, "y": 110, "w": 47, "h": 47],
            ["op": "frame", "id": 9, "x": 16, "y": 180, "w": 24, "h": 47],
            ["op": "frame", "id": 11, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 10, "x": 80, "y": 180, "w": 24, "h": 47],
            ["op": "frame", "id": 13, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 12, "x": 16, "y": 260, "w": 200, "h": 60],
            ["op": "frame", "id": 15, "x": 75, "y": 8, "w": 50, "h": 44],
            ["op": "frame", "id": 14, "x": -16, "y": 340, "w": 16, "h": 16],
            ["op": "frame", "id": 16, "x": 0, "y": 0, "w": 16, "h": 16],
        ])) {
            $0.session = nil
            $0.buttonFace = { _ in face }
            $0.onIntrinsic = nil
            $0.onCovers = nil
        }

        // Confirm isButton and invocation(of:) across all kinds.
        for id: UInt32 in [2, 3, 4] {
            let n = try XCTUnwrap(p.views[id])
            XCTAssertTrue(n.isButton, "#\(id) is a button")
            XCTAssertNotNil(p.invocation(of: n), "#\(id) resolves an invocation")
        }
        XCTAssertTrue(try XCTUnwrap(p.views[7]).isButton)
        XCTAssertNil(p.invocation(of: try XCTUnwrap(p.views[7])), "missing target resolves no invocation")
        XCTAssertFalse(try XCTUnwrap(p.views[8]).isButton, "non-button view is not a button")
        XCTAssertNil(p.invocation(of: try XCTUnwrap(p.views[8])))
        XCTAssertTrue(try XCTUnwrap(p.views[3]).subviews.contains { $0 is InvokerButton }, "dialog invoker mounts InvokerButton")

        // Verify pressReach on disabled invoker while MenusIOS holds its MenuButton overlay in native mode.
        let disabledNode = try XCTUnwrap(p.views[5])
        let disabledPt = disabledNode.convert(CGPoint(x: 23, y: 23), to: win)
        let disabledOverlay = try XCTUnwrap(disabledNode.subviews.compactMap { $0 as? MenuButton }.first)
        XCTAssertFalse(disabledOverlay.isEnabled)
        if case .blocked(let blocked) = agent.pressReach(from: disabledOverlay, at: disabledPt) {
            XCTAssertTrue(blocked === disabledNode)
        } else { XCTFail("disabled invoker overlay must return .blocked") }

        // Switch to actual painted mode and let MenusIOS drop MenuButton overlays.
        try withAgentPaints(true) {
        p.menus.sync()
        let items = try XCTUnwrap(agent.check([:])["items"] as? [[String: Any]])
        XCTAssertFalse(try XCTUnwrap(p.views[11]).subviews.contains { $0 is MenuButton })
        func control(_ id: Int) -> [String: Any]? { items.first { $0["id"] as? Int == id && $0["control"] != nil } }

        // 2: popover="auto" non-menu — full reach
        let autoPop = try XCTUnwrap(control(2))
        XCTAssertEqual(autoPop["control"] as? String, "button")
        XCTAssertEqual(autoPop["sized"] as? String, "author")
        XCTAssertNil(autoPop["reach"], "non-menu popover invoker reaches full box: \(autoPop)")

        // 3: commandfor show-modal dialog — author-sized full reach (not misclassified as platform)
        let dialogBtn = try XCTUnwrap(control(3))
        XCTAssertEqual(dialogBtn["control"] as? String, "button")
        XCTAssertEqual(dialogBtn["sized"] as? String, "author")
        XCTAssertNil(dialogBtn["reach"], "dialog invoker reaches full box: \(dialogBtn)")
        // Dialog invoker with 7pt slop expands its 30x30 reach to 44x44 despite InvokerButton covering only bounds.
        p.apply(wireBatch([["op": "style", "id": 3, "style": ["appearance": "none", "hit_slop_top": 7, "hit_slop_right": 7, "hit_slop_bottom": 7, "hit_slop_left": 7]]]))
        let sloppedDialog = try XCTUnwrap((agent.check([:])["items"] as? [[String: Any]])?.first { $0["id"] as? Int == 3 && $0["control"] != nil })
        XCTAssertEqual(sloppedDialog["sized"] as? String, "author")
        XCTAssertEqual(sloppedDialog["reach"] as? [[Double]], [[73, 33, 117, 77]], "dialog invoker honours hit slop")

        // 4: native control-kind button with popovertarget — full reach
        let nativeBtn = try XCTUnwrap(control(4))
        XCTAssertEqual(nativeBtn["control"] as? String, "NativeButtonIOS")
        XCTAssertNil(nativeBtn["reach"], "native invoker reaches full box: \(nativeBtn)")

        // 5: disabled invoker — marked disabled (excluded from targets), pressReach returns .blocked
        let disabledBtn = try XCTUnwrap(control(5))
        XCTAssertEqual(disabledBtn["disabled"] as? Bool, true)
        if case .blocked(let blocked) = agent.pressReach(from: disabledNode, at: disabledPt) {
            XCTAssertTrue(blocked === disabledNode)
        } else { XCTFail("disabled invoker must return .blocked") }

        // 6: inert invoker — omitted from check items, pressReach returns .nothing
        XCTAssertNil(control(6), "inert invoker is not observed")
        let inertNode = try XCTUnwrap(p.views[6])
        if case .nothing = agent.pressReach(from: inertNode, at: inertNode.convert(CGPoint(x: 23, y: 23), to: win)) {}
        else { XCTFail("inert invoker must return .nothing") }

        // 7: dead invoker (missing id) — empty reach, pressReach returns .nothing
        let deadBtn = try XCTUnwrap(control(7))
        XCTAssertEqual(deadBtn["reach"] as? [[Double]], [], "dead invoker has empty reach: \(deadBtn)")

        // 8: non-button view with popovertarget — not a control, pressReach returns .nothing
        XCTAssertNil(control(8))
        let nonButton = try XCTUnwrap(p.views[8])
        if case .nothing = agent.pressReach(from: nonButton, at: nonButton.convert(CGPoint(x: 23, y: 23), to: win)) {}
        else { XCTFail("non-button view must return .nothing") }

        // 11: ancestor-clipped live invoker — reach clipped to 24x47 parent; 13: clipped dead invoker — empty reach; 16: clipped off-window slop — omitted
        let clippedLive = try XCTUnwrap(control(11))
        XCTAssertEqual(clippedLive["reach"] as? [[Double]], [[16, 180, 40, 227]])
        let clippedDead = try XCTUnwrap(control(13))
        XCTAssertEqual(clippedDead["reach"] as? [[Double]], [])
        XCTAssertNil(control(16), "overflow=hidden clips off-window invoker's slop")

        // Addressed tap: tapping the custom invoker aims at its middle; tapping the press row avoids the invoker at its middle.
        let row = try XCTUnwrap(p.views[12]), innerInvoker = try XCTUnwrap(p.views[15])
        switch agent.addressedPoint(innerInvoker, box: agent.box(innerInvoker), in: win) {
        case .at(_, let avoided): XCTAssertNil(avoided, "custom invoker aims straight at its middle")
        case .refused(let r): XCTFail("unexpected refusal: \(r)")
        }
        switch agent.addressedPoint(row, box: agent.box(row), in: win) {
        case .at(let pt, let avoided):
            XCTAssertEqual(avoided?.pressing, 15, "press row avoids custom invoker at its middle")
            XCTAssertFalse(agent.box(innerInvoker).contains(pt), "chosen point lies outside the invoker")
        case .refused(let r): XCTFail("unexpected refusal: \(r)")
        }
        }
        }
    }

    func testInnerButtonAndDisabledAncestorDoNotCreditInvokerReach() throws {
        try withAgentPaints(false) {
        let (p, win, agent) = mounted(menuOps(rootChildren: [2, 4, 7, 10, 20, 22], extra: [
            // Non-menu auto popover (20) and modal dialog (22) targets.
            ["op": "create", "id": 20, "kind": "view", "props": ["id": "info", "popover": "auto"]],
            ["op": "create", "id": 21, "kind": "text", "props": ["text": "Details"]],
            ["op": "children", "id": 20, "ids": [21]],
            ["op": "create", "id": 22, "kind": "view", "props": ["id": "dlg", "semanticTag": "dialog"]],
            ["op": "create", "id": 23, "kind": "text", "props": ["text": "Dialog"]],
            ["op": "children", "id": 22, "ids": [23]],
            // 2: 47x47 menu invoker entirely filled by inner button 3 with no handler or target.
            ["op": "create", "id": 2, "kind": "button", "props": ["popovertarget": "m"], "style": ["appearance": "none"]],
            ["op": "create", "id": 3, "kind": "button", "style": ["appearance": "none"]],
            ["op": "children", "id": 2, "ids": [3]],
            // 4: press ancestor -> 5: menu invoker -> 6: inner handlerless button (bubbling still reaches 4, not 5).
            ["op": "create", "id": 4, "kind": "view", "handlers": ["press"]],
            ["op": "create", "id": 5, "kind": "button", "props": ["popovertarget": "m"], "style": ["appearance": "none"]],
            ["op": "create", "id": 6, "kind": "button", "style": ["appearance": "none"]],
            ["op": "children", "id": 5, "ids": [6]],
            ["op": "children", "id": 4, "ids": [5]],
            // 7: 60x44 menu invoker half-filled on the right by inner handlerless button 8.
            ["op": "create", "id": 7, "kind": "button", "props": ["popovertarget": "m"], "style": ["appearance": "none"]],
            ["op": "create", "id": 8, "kind": "button", "style": ["appearance": "none"]],
            ["op": "children", "id": 7, "ids": [8]],
            // 10: disabled ancestor holding handlerless menu (11), auto popover (12), dialog (13), and press-handler (14) buttons.
            ["op": "create", "id": 10, "kind": "view", "props": ["disabled": "true"]],
            ["op": "create", "id": 11, "kind": "button", "props": ["popovertarget": "m"], "style": ["appearance": "none"]],
            ["op": "create", "id": 12, "kind": "button", "props": ["popovertarget": "info"], "style": ["appearance": "none"]],
            ["op": "create", "id": 13, "kind": "button", "props": ["commandfor": "dlg", "command": "show-modal"], "style": ["appearance": "none"]],
            ["op": "create", "id": 14, "kind": "button", "handlers": ["press"], "props": ["popovertarget": "m"], "style": ["appearance": "none"]],
            ["op": "children", "id": 10, "ids": [11, 12, 13, 14]],
            ["op": "frame", "id": 20, "x": 0, "y": 0, "w": 160, "h": 80],
            ["op": "frame", "id": 21, "x": 0, "y": 0, "w": 160, "h": 40],
            ["op": "frame", "id": 22, "x": 0, "y": 0, "w": 200, "h": 120],
            ["op": "frame", "id": 23, "x": 0, "y": 0, "w": 200, "h": 40],
            ["op": "frame", "id": 2, "x": 16, "y": 40, "w": 47, "h": 47],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 4, "x": 80, "y": 40, "w": 47, "h": 47],
            ["op": "frame", "id": 5, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 6, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 7, "x": 16, "y": 110, "w": 60, "h": 44],
            ["op": "frame", "id": 8, "x": 30, "y": 0, "w": 30, "h": 44],
            ["op": "frame", "id": 10, "x": 16, "y": 180, "w": 320, "h": 80],
            ["op": "frame", "id": 11, "x": 0, "y": 10, "w": 47, "h": 47],
            ["op": "frame", "id": 12, "x": 60, "y": 10, "w": 47, "h": 47],
            ["op": "frame", "id": 13, "x": 120, "y": 10, "w": 47, "h": 47],
            ["op": "frame", "id": 14, "x": 180, "y": 10, "w": 47, "h": 47],
        ]))

        let inner3 = try XCTUnwrap(p.views[3]), pressParent4 = try XCTUnwrap(p.views[4]), inner6 = try XCTUnwrap(p.views[6])
        let disabled10 = try XCTUnwrap(p.views[10]), menuInDisabled11 = try XCTUnwrap(p.views[11])
        let autoInDisabled12 = try XCTUnwrap(p.views[12]), dlgInDisabled13 = try XCTUnwrap(p.views[13])
        let pressInDisabled14 = try XCTUnwrap(p.views[14])

        XCTAssertFalse(p.menus.eligible(menuInDisabled11))
        XCTAssertFalse(p.menus.eligible(autoInDisabled12))
        XCTAssertFalse(p.menus.eligible(dlgInDisabled13))
        XCTAssertTrue(menuInDisabled11.subviews.contains { $0 is MenuButton }, "native mode mounts MenuButton over #11")
        XCTAssertTrue(dlgInDisabled13.subviews.contains { $0 is InvokerButton }, "dialog invoker mounts InvokerButton over #13")

        for painted in [false, true] {
            let mode = painted ? "agentPaints" : "platform"
            try withAgentPaints(painted) {
            p.menus.sync()
            XCTAssertEqual(menuInDisabled11.subviews.contains { $0 is MenuButton }, !painted, mode)
            let items = try XCTUnwrap(agent.check([:])["items"] as? [[String: Any]])
            func control(_ id: Int) throws -> [String: Any] {
                try XCTUnwrap(items.first { $0["id"] as? Int == id && $0["control"] != nil }, "\(mode): #\(id)")
            }

            // Inner handlerless button shadows outer menu invoker, while bubbling still reaches press ancestor #4.
            XCTAssertEqual(try control(2)["reach"] as? [[Double]], [], "\(mode): inner button #3 shadows invoker #2")
            XCTAssertEqual(try control(5)["reach"] as? [[Double]], [], "\(mode): inner button #6 shadows invoker #5")
            XCTAssertNil(try control(4)["reach"], "\(mode): press ancestor #4 still receives bubbled reach through #6")
            XCTAssertEqual(try control(7)["reach"] as? [[Double]], [[16, 110, 46, 154]], "\(mode): only uncovered left half of #7")

            let p3 = inner3.convert(CGPoint(x: 23, y: 23), to: win)
            let hit3 = try XCTUnwrap(win.hitTest(p3, with: nil))
            if case .nothing = agent.pressReach(from: hit3, at: p3) {}
            else { XCTFail("\(mode): inner button #3 without handler/target must resolve to .nothing") }

            let p6 = inner6.convert(CGPoint(x: 23, y: 23), to: win)
            let hit6 = try XCTUnwrap(win.hitTest(p6, with: nil))
            if case .node(let reached) = agent.pressReach(from: hit6, at: p6) {
                XCTAssertTrue(reached === pressParent4, "\(mode): press bubbles past #6 and #5 to #4")
            } else { XCTFail("\(mode): expected bubbled press to reach #4") }

            // Handlerless invokers under a disabled ancestor are blocked (ineligible), while a press-handler button keeps reach.
            for (id, node) in [(11, menuInDisabled11), (12, autoInDisabled12), (13, dlgInDisabled13)] {
                XCTAssertEqual(try control(id)["reach"] as? [[Double]], [], "\(mode): invoker #\(id) under disabled ancestor has empty reach")
                let pt = node.convert(CGPoint(x: 23, y: 23), to: win)
                let hit = try XCTUnwrap(win.hitTest(pt, with: nil))
                if case .blocked(let blocked) = agent.pressReach(from: hit, at: pt) {
                    XCTAssertTrue(blocked === disabled10, "\(mode): invoker #\(id) is blocked by disabled ancestor #10")
                } else { XCTFail("\(mode): invoker #\(id) under disabled ancestor must return .blocked(#10)") }
            }
            // Press-handler menu button #14 under disabled ancestor #10: blocked by its MenuButton overlay in
            // platform mode (where UIKit gates on `eligible`), keeps reach without the overlay in agentPaints.
            let p14 = pressInDisabled14.convert(CGPoint(x: 23, y: 23), to: win)
            let hit14 = try XCTUnwrap(win.hitTest(p14, with: nil))
            if !painted {
                XCTAssertEqual(try control(14)["reach"] as? [[Double]], [], "platform: ineligible MenuButton #14 blocks its own press reach")
                if case .blocked(let blocked) = agent.pressReach(from: hit14, at: p14) {
                    XCTAssertTrue(blocked === disabled10, "platform: #14 overlay is blocked by disabled ancestor #10")
                } else { XCTFail("platform: #14 overlay under disabled ancestor must return .blocked(#10)") }
            } else {
                XCTAssertNil(try control(14)["reach"], "agentPaints: press-handler button #14 keeps reach without MenuButton")
                XCTAssertTrue(agent.pressReach(from: hit14, at: p14).isOwn(pressInDisabled14))
            }
            }
        }
        }
    }

    func testIneligibleOverlayUnderDisabledGrandparentMatchesWhetherRowHandlerFires() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "native menus need a window scene") }
        guard #available(iOS 17.4, *) else { throw missing("iOS 17.4", "public primary action delivery") }
        try withAgentPaints(false) {
        let (p, win, agent) = mounted(menuOps(rootChildren: [10, 20, 22], extra: [
            ["op": "create", "id": 22, "kind": "view", "props": ["id": "dlg", "semanticTag": "dialog"]],
            ["op": "create", "id": 23, "kind": "text", "props": ["text": "Dialog"]],
            ["op": "children", "id": 22, "ids": [23]],
            // 10: disabled grandparent holding enabled press rows (11, 13) and press+menu button (15).
            ["op": "create", "id": 10, "kind": "view", "props": ["disabled": "true"]],
            ["op": "create", "id": 11, "kind": "view", "handlers": ["press"]],
            ["op": "create", "id": 12, "kind": "button", "props": ["popovertarget": "m"], "style": ["appearance": "none"]],
            ["op": "children", "id": 11, "ids": [12]],
            ["op": "create", "id": 13, "kind": "view", "handlers": ["press"]],
            ["op": "create", "id": 14, "kind": "button", "props": ["commandfor": "dlg", "command": "show-modal"], "style": ["appearance": "none"]],
            ["op": "children", "id": 13, "ids": [14]],
            ["op": "create", "id": 15, "kind": "button", "handlers": ["press"], "props": ["popovertarget": "m"], "style": ["appearance": "none"]],
            ["op": "children", "id": 10, "ids": [11, 13, 15]],
            // 20: enabled control row (no disabled grandparent) holding handlerless menu button (21).
            ["op": "create", "id": 20, "kind": "view", "handlers": ["press"]],
            ["op": "create", "id": 21, "kind": "button", "props": ["popovertarget": "m"], "style": ["appearance": "none"]],
            ["op": "children", "id": 20, "ids": [21]],
            ["op": "frame", "id": 22, "x": 0, "y": 0, "w": 200, "h": 120],
            ["op": "frame", "id": 23, "x": 0, "y": 0, "w": 200, "h": 40],
            ["op": "frame", "id": 10, "x": 16, "y": 40, "w": 320, "h": 220],
            ["op": "frame", "id": 11, "x": 0, "y": 0, "w": 120, "h": 47],
            ["op": "frame", "id": 12, "x": 60, "y": 0, "w": 60, "h": 47],
            ["op": "frame", "id": 13, "x": 0, "y": 60, "w": 120, "h": 47],
            ["op": "frame", "id": 14, "x": 60, "y": 0, "w": 60, "h": 47],
            ["op": "frame", "id": 15, "x": 0, "y": 120, "w": 60, "h": 47],
            ["op": "frame", "id": 20, "x": 16, "y": 300, "w": 120, "h": 47],
            ["op": "frame", "id": 21, "x": 60, "y": 0, "w": 60, "h": 47],
        ])) {
            $0.session = nil
            $0.onIntrinsic = nil
            $0.onCovers = nil
        }

        var presses: [UInt32] = []
        p.onPress = { presses.append($0) }
        let disabled10 = try XCTUnwrap(p.views[10])
        let row11 = try XCTUnwrap(p.views[11]), menuNode12 = try XCTUnwrap(p.views[12])
        let row13 = try XCTUnwrap(p.views[13]), dlgNode14 = try XCTUnwrap(p.views[14])
        let pressMenu15 = try XCTUnwrap(p.views[15]), menuNode21 = try XCTUnwrap(p.views[21])
        let menu12 = try XCTUnwrap(menuNode12.subviews.compactMap { $0 as? MenuButton }.first)
        let overlay14 = try XCTUnwrap(dlgNode14.subviews.compactMap { $0 as? InvokerButton }.first)
        let menu15 = try XCTUnwrap(pressMenu15.subviews.compactMap { $0 as? MenuButton }.first)
        let menu21 = try XCTUnwrap(menuNode21.subviews.compactMap { $0 as? MenuButton }.first)

        // Positive control: eligible menu overlay fires its ancestor press row.
        menu21.performPrimaryAction()
        waitFor("eligible menu overlay fires ancestor row #20") { presses == [20] }
        menu21.dismissMenu()
        waitFor("control menu closes") { !menu21.isMenuOpen && !p.menus.focus.suspended }
        presses.removeAll()

        // Ineligible overlays under disabled grandparent #10 intercept touches without running row/button handlers.
        menu12.performPrimaryAction()
        waitFor("ineligible menu overlay #12 queried") { menu12.touched }
        waitForMainQueue()
        XCTAssertEqual(presses, [], "ineligible MenuButton #12 must not fire ancestor row #11")
        XCTAssertFalse(menu12.isMenuOpen)

        overlay14.sendActions(for: .touchUpInside)
        waitForMainQueue()
        XCTAssertEqual(presses, [], "ineligible dialog InvokerButton #14 must not fire ancestor row #13")

        menu15.performPrimaryAction()
        waitFor("ineligible press+menu overlay #15 queried") { menu15.touched }
        waitForMainQueue()
        XCTAssertEqual(presses, [], "ineligible MenuButton #15 must not fire #15's own press handler")

        // Uncovered left halves of rows #11 and #13 do fire their press handlers.
        let t11 = Touch(row11, at: CGPoint(x: 20, y: 23))
        row11.touchesBegan([t11], with: nil); row11.touchesEnded([t11], with: nil)
        let t13 = Touch(row13, at: CGPoint(x: 20, y: 23))
        row13.touchesBegan([t13], with: nil); row13.touchesEnded([t13], with: nil)
        XCTAssertEqual(presses, [11, 13])

        // Platform mode: measured reach excludes each ineligible overlay's box and matches handler delivery.
        let platformItems = try XCTUnwrap(agent.check([:])["items"] as? [[String: Any]])
        func control(_ items: [[String: Any]], _ id: Int) throws -> [String: Any] {
            try XCTUnwrap(items.first { $0["id"] as? Int == id && $0["control"] != nil }, "#\(id)")
        }
        XCTAssertEqual(try control(platformItems, 11)["reach"] as? [[Double]], [[16, 40, 76, 87]], "platform: row #11 reach excludes #12's MenuButton")
        XCTAssertEqual(try control(platformItems, 12)["reach"] as? [[Double]], [], "platform: ineligible #12 has empty reach")
        XCTAssertEqual(try control(platformItems, 13)["reach"] as? [[Double]], [[16, 100, 76, 147]], "platform: row #13 reach excludes #14's InvokerButton")
        XCTAssertEqual(try control(platformItems, 14)["reach"] as? [[Double]], [], "platform: ineligible #14 has empty reach")
        XCTAssertEqual(try control(platformItems, 15)["reach"] as? [[Double]], [], "platform: ineligible #15's MenuButton blocks its own reach")
        for node in [menuNode12, dlgNode14, pressMenu15] {
            let pt = node.convert(CGPoint(x: 30, y: 23), to: win)
            let hit = try XCTUnwrap(win.hitTest(pt, with: nil))
            XCTAssertTrue(hit is InvokerButton)
            if case .blocked(let blocked) = agent.pressReach(from: hit, at: pt) {
                XCTAssertTrue(blocked === disabled10, "#\(node.id) overlay blocked by #10")
            } else { XCTFail("#\(node.id) overlay must resolve to .blocked(#10)") }
        }

        // Agent-painted mode (MenusIOS drops MenuButton overlays, dialog InvokerButton stays): NodeView touches bubble to #11 and press #15.
        presses.removeAll()
        try withAgentPaints(true) {
        p.menus.sync()
        let t12 = Touch(menuNode12)
        menuNode12.touchesBegan([t12], with: nil); menuNode12.touchesEnded([t12], with: nil)
        let t15 = Touch(pressMenu15)
        pressMenu15.touchesBegan([t15], with: nil); pressMenu15.touchesEnded([t15], with: nil)
        XCTAssertEqual(presses, [11, 15], "agentPaints: without MenuButton, #12 bubbles to #11 and #15 fires its own press")

        let paintedItems = try XCTUnwrap(agent.check([:])["items"] as? [[String: Any]])
        XCTAssertNil(try control(paintedItems, 11)["reach"], "agentPaints: row #11 regains full reach over #12")
        XCTAssertEqual(try control(paintedItems, 12)["reach"] as? [[Double]], [])
        XCTAssertEqual(try control(paintedItems, 13)["reach"] as? [[Double]], [[16, 100, 76, 147]], "agentPaints: dialog InvokerButton #14 still blocks row #13")
        XCTAssertNil(try control(paintedItems, 15)["reach"], "agentPaints: #15 regains full reach without MenuButton")
        }
        }
    }

    func testOverflowingChildExtendsHandlerlessInvokerReachButNotPressHandler() throws {
        let (p, win, agent) = mounted(menuOps(rootChildren: [2, 4, 6, 8, 10, 20], extra: [
            ["op": "create", "id": 20, "kind": "view", "props": ["id": "info", "popover": "auto"]],
            ["op": "create", "id": 21, "kind": "text", "props": ["text": "Details"]],
            ["op": "children", "id": 20, "ids": [21]],
            // 2: 30x30 handlerless non-menu popover button with overflow=visible and 47x47 child (3).
            ["op": "create", "id": 2, "kind": "button", "props": ["popovertarget": "info"], "style": ["appearance": "none"]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "Info"]],
            ["op": "children", "id": 2, "ids": [3]],
            // 4: 30x30 handlerless menu button with overflow=visible and 47x47 child (5).
            ["op": "create", "id": 4, "kind": "button", "props": ["popovertarget": "m"], "style": ["appearance": "none"]],
            ["op": "create", "id": 5, "kind": "text", "props": ["text": "Menu"]],
            ["op": "children", "id": 4, "ids": [5]],
            // 6: 30x30 ordinary press button with overflow=visible and 47x47 child (7).
            ["op": "create", "id": 6, "kind": "button", "handlers": ["press"], "style": ["appearance": "none"]],
            ["op": "create", "id": 7, "kind": "text", "props": ["text": "Press"]],
            ["op": "children", "id": 6, "ids": [7]],
            // 8: 30x30 press + popover button with overflow=visible and 47x47 child (9).
            ["op": "create", "id": 8, "kind": "button", "handlers": ["press"], "props": ["popovertarget": "info"], "style": ["appearance": "none"]],
            ["op": "create", "id": 9, "kind": "text", "props": ["text": "Both"]],
            ["op": "children", "id": 8, "ids": [9]],
            // 10: 30x30 clipped (overflow=hidden) handlerless popover button with 47x47 child (11).
            ["op": "create", "id": 10, "kind": "button", "props": ["popovertarget": "info"],
             "style": ["appearance": "none", "overflow_x": "hidden", "overflow_y": "hidden"]],
            ["op": "create", "id": 11, "kind": "text", "props": ["text": "Clip"]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "frame", "id": 20, "x": 0, "y": 0, "w": 160, "h": 80],
            ["op": "frame", "id": 21, "x": 0, "y": 0, "w": 160, "h": 40],
            ["op": "frame", "id": 2, "x": 20, "y": 40, "w": 30, "h": 30],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 4, "x": 100, "y": 40, "w": 30, "h": 30],
            ["op": "frame", "id": 5, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 6, "x": 180, "y": 40, "w": 30, "h": 30],
            ["op": "frame", "id": 7, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 8, "x": 260, "y": 40, "w": 30, "h": 30],
            ["op": "frame", "id": 9, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 10, "x": 20, "y": 140, "w": 30, "h": 30],
            ["op": "frame", "id": 11, "x": 0, "y": 0, "w": 47, "h": 47],
        ])) {
            $0.session = nil
            $0.onIntrinsic = nil
            $0.onCovers = nil
        }

        var presses: [UInt32] = []
        p.onPress = { presses.append($0) }
        let info = try XCTUnwrap(p.views[20]), menu = try XCTUnwrap(p.views[90])
        let child3 = try XCTUnwrap(p.views[3]), child5 = try XCTUnwrap(p.views[5])
        let child7 = try XCTUnwrap(p.views[7]), child9 = try XCTUnwrap(p.views[9])

        // Real touch at (40, 40) inside the 47x47 overflowing child (outside each 30x30 button).
        let pt3 = child3.convert(CGPoint(x: 40, y: 40), to: win)
        XCTAssertTrue(win.hitTest(pt3, with: nil) === child3)
        let t3 = Touch(child3, at: CGPoint(x: 40, y: 40))
        child3.touchesBegan([t3], with: nil); child3.touchesEnded([t3], with: nil)
        XCTAssertTrue(p.menus.isOpen(info), "touch at (40, 40) on overflowing child #3 opens popover")
        p.menus.action("hidePopover", ["info"])

        let pt5 = child5.convert(CGPoint(x: 40, y: 40), to: win)
        XCTAssertTrue(win.hitTest(pt5, with: nil) === child5)
        let t5 = Touch(child5, at: CGPoint(x: 40, y: 40))
        child5.touchesBegan([t5], with: nil); child5.touchesEnded([t5], with: nil)
        XCTAssertTrue(p.menus.isOpen(menu), "touch at (40, 40) on overflowing child #5 opens menu popover")
        p.menus.action("hidePopover", ["m"])

        let t7 = Touch(child7, at: CGPoint(x: 40, y: 40))
        child7.touchesBegan([t7], with: nil); child7.touchesEnded([t7], with: nil)
        let t9 = Touch(child9, at: CGPoint(x: 40, y: 40))
        child9.touchesBegan([t9], with: nil); child9.touchesEnded([t9], with: nil)
        XCTAssertEqual(presses, [], "ordinary press handlers reject touch outside the button's 30x30 box")
        XCTAssertFalse(p.menus.isOpen(info))

        for painted in [false, true] {
            let mode = painted ? "agentPaints" : "platform"
            try withAgentPaints(painted) {
            p.menus.sync()
            let items = try XCTUnwrap(agent.check([:])["items"] as? [[String: Any]])
            func control(_ id: Int) throws -> [String: Any] {
                try XCTUnwrap(items.first { $0["id"] as? Int == id && $0["control"] != nil }, "\(mode): #\(id)")
            }
            XCTAssertEqual(try control(2)["reach"] as? [[Double]], [[20, 40, 67, 87]], "\(mode): handlerless popover button reaches 47x47 child")
            XCTAssertEqual(try control(4)["reach"] as? [[Double]], [[100, 40, 147, 87]], "\(mode): handlerless menu button reaches 47x47 child")
            XCTAssertNil(try control(6)["reach"], "\(mode): ordinary press button keeps its 30x30 bounds")
            XCTAssertNil(try control(8)["reach"], "\(mode): press+popover button keeps its 30x30 bounds")
            XCTAssertNil(try control(10)["reach"], "\(mode): overflow=hidden clips handlerless invoker to 30x30")

            let hit3 = try XCTUnwrap(win.hitTest(pt3, with: nil))
            XCTAssertTrue(agent.pressReach(from: hit3, at: pt3).isOwn(try XCTUnwrap(p.views[2])), mode)
            let pt7 = child7.convert(CGPoint(x: 40, y: 40), to: win)
            if case .nothing = agent.pressReach(from: try XCTUnwrap(win.hitTest(pt7, with: nil)), at: pt7) {}
            else { XCTFail("\(mode): ordinary press button rejects overflowing child point outside its bounds") }
            }
        }
    }

    func testForwardedPressAncestorBoundsHitSlopOnHandlerlessInvoker() throws {
        try withAgentPaints(false) {
        let (p, win, agent) = mounted(menuOps(rootChildren: [2, 4, 6, 8, 11, 13, 20], extra: [
            ["op": "create", "id": 20, "kind": "view", "props": ["id": "info", "popover": "auto"]],
            ["op": "create", "id": 21, "kind": "text", "props": ["text": "Details"]],
            ["op": "children", "id": 20, "ids": [21]],
            // 2: 30x30 press row (overflow=visible) -> 3: 30x30 handlerless popover button with 7pt slop.
            ["op": "create", "id": 2, "kind": "view", "handlers": ["press"]],
            ["op": "create", "id": 3, "kind": "button", "props": ["popovertarget": "info"],
             "style": ["appearance": "none", "hit_slop_top": 7, "hit_slop_right": 7, "hit_slop_bottom": 7, "hit_slop_left": 7]],
            ["op": "children", "id": 2, "ids": [3]],
            // 4: 30x30 press row -> 5: 30x30 handlerless menu button with 7pt slop.
            ["op": "create", "id": 4, "kind": "view", "handlers": ["press"]],
            ["op": "create", "id": 5, "kind": "button", "props": ["popovertarget": "m"],
             "style": ["appearance": "none", "hit_slop_top": 7, "hit_slop_right": 7, "hit_slop_bottom": 7, "hit_slop_left": 7]],
            ["op": "children", "id": 4, "ids": [5]],
            // 6: 60x60 press row -> 7: 30x30 handlerless popover button at (15, 15) with 7pt slop (inside #6).
            ["op": "create", "id": 6, "kind": "view", "handlers": ["press"]],
            ["op": "create", "id": 7, "kind": "button", "props": ["popovertarget": "info"],
             "style": ["appearance": "none", "hit_slop_top": 7, "hit_slop_right": 7, "hit_slop_bottom": 7, "hit_slop_left": 7]],
            ["op": "children", "id": 6, "ids": [7]],
            // 8: 30x30 press row -> 9: 30x30 handlerless popover button -> 10: 47x47 overflowing child.
            ["op": "create", "id": 8, "kind": "view", "handlers": ["press"]],
            ["op": "create", "id": 9, "kind": "button", "props": ["popovertarget": "info"], "style": ["appearance": "none"]],
            ["op": "create", "id": 10, "kind": "text", "props": ["text": "Wide"]],
            ["op": "children", "id": 9, "ids": [10]],
            ["op": "children", "id": 8, "ids": [9]],
            // 11: 60x44 handlerless popover button holding press child #12 on its right half.
            ["op": "create", "id": 11, "kind": "button", "props": ["popovertarget": "info"], "style": ["appearance": "none"]],
            ["op": "create", "id": 12, "kind": "view", "handlers": ["press"]],
            ["op": "children", "id": 11, "ids": [12]],
            // 13: 30x30 press row (overflow=visible) holding overflowing 47x47 menu button #14, whose box UIKit's overlay keeps.
            ["op": "create", "id": 13, "kind": "view", "handlers": ["press"]],
            ["op": "create", "id": 14, "kind": "button", "props": ["popovertarget": "m"], "style": ["appearance": "none"]],
            ["op": "children", "id": 13, "ids": [14]],
            ["op": "frame", "id": 20, "x": 0, "y": 0, "w": 160, "h": 80],
            ["op": "frame", "id": 21, "x": 0, "y": 0, "w": 160, "h": 40],
            ["op": "frame", "id": 2, "x": 20, "y": 40, "w": 30, "h": 30],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 30, "h": 30],
            ["op": "frame", "id": 4, "x": 100, "y": 40, "w": 30, "h": 30],
            ["op": "frame", "id": 5, "x": 0, "y": 0, "w": 30, "h": 30],
            ["op": "frame", "id": 6, "x": 180, "y": 40, "w": 60, "h": 60],
            ["op": "frame", "id": 7, "x": 15, "y": 15, "w": 30, "h": 30],
            ["op": "frame", "id": 8, "x": 280, "y": 40, "w": 30, "h": 30],
            ["op": "frame", "id": 9, "x": 0, "y": 0, "w": 30, "h": 30],
            ["op": "frame", "id": 10, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 11, "x": 20, "y": 140, "w": 60, "h": 44],
            ["op": "frame", "id": 12, "x": 30, "y": 0, "w": 30, "h": 44],
            ["op": "frame", "id": 13, "x": 120, "y": 140, "w": 30, "h": 30],
            ["op": "frame", "id": 14, "x": 0, "y": 0, "w": 47, "h": 47],
        ])) {
            $0.session = nil
            $0.onIntrinsic = nil
            $0.onCovers = nil
        }

        var presses: [UInt32] = []
        p.onPress = { presses.append($0) }
        let info = try XCTUnwrap(p.views[20]), menu = try XCTUnwrap(p.views[90])
        let btn3 = try XCTUnwrap(p.views[3]), btn5 = try XCTUnwrap(p.views[5])
        let btn7 = try XCTUnwrap(p.views[7]), child10 = try XCTUnwrap(p.views[10])
        let btn14 = try XCTUnwrap(p.views[14])

        // Real touch in #3's slop outside #2 (30x30): forwarded to #2, which rejects the lift outside its box.
        let slop3 = btn3.convert(CGPoint(x: -4, y: 15), to: win)
        XCTAssertTrue(win.hitTest(slop3, with: nil) === btn3)
        let t3Out = Touch(btn3, at: CGPoint(x: -4, y: 15))
        btn3.touchesBegan([t3Out], with: nil); btn3.touchesEnded([t3Out], with: nil)
        XCTAssertEqual(presses, [], "lift in #3's slop outside #2 fires no press")
        XCTAssertFalse(p.menus.isOpen(info), "lift in #3's slop outside #2 leaves popover closed")

        // Real touch inside both #3 and #2: fires #2 and opens the popover.
        let t3In = Touch(btn3, at: CGPoint(x: 15, y: 15))
        btn3.touchesBegan([t3In], with: nil); btn3.touchesEnded([t3In], with: nil)
        XCTAssertEqual(presses, [2])
        XCTAssertTrue(p.menus.isOpen(info))
        p.menus.action("hidePopover", ["info"]); presses.removeAll()

        // Real touch in #5's slop outside #4 (misses MenuButton, hits NodeView #5): rejected by #4.
        let slop5 = btn5.convert(CGPoint(x: -4, y: 15), to: win)
        XCTAssertTrue(win.hitTest(slop5, with: nil) === btn5)
        let t5Out = Touch(btn5, at: CGPoint(x: -4, y: 15))
        btn5.touchesBegan([t5Out], with: nil); btn5.touchesEnded([t5Out], with: nil)
        XCTAssertEqual(presses, [])
        XCTAssertFalse(p.menus.isOpen(menu))

        // Real touch in #7's slop inside larger #6: fires #6 and opens the popover.
        let slop7 = btn7.convert(CGPoint(x: -4, y: 15), to: win)
        XCTAssertTrue(win.hitTest(slop7, with: nil) === btn7)
        let t7In = Touch(btn7, at: CGPoint(x: -4, y: 15))
        btn7.touchesBegan([t7In], with: nil); btn7.touchesEnded([t7In], with: nil)
        XCTAssertEqual(presses, [6])
        XCTAssertTrue(p.menus.isOpen(info))
        p.menus.action("hidePopover", ["info"]); presses.removeAll()

        // Real touch on #10 overflowing #9 and #8: #8 rejects lift outside its 30x30 box.
        let t10Out = Touch(child10, at: CGPoint(x: 40, y: 40))
        child10.touchesBegan([t10Out], with: nil); child10.touchesEnded([t10Out], with: nil)
        XCTAssertEqual(presses, [])
        XCTAssertFalse(p.menus.isOpen(info))

        for painted in [false, true] {
            let mode = painted ? "agentPaints" : "platform"
            try withAgentPaints(painted) {
            p.menus.sync()
            if painted {
                // Outside #13, the agent's tap opens #14's menu, as UIKit's overlay does.
                let tap = agent.tap(["id": 14, "at": [40.0, 40.0]])
                XCTAssertNil(tap["error"], "\(tap)")
                XCTAssertTrue(p.menus.isOpen(menu), "agentPaints: a tap on #14 outside #13 opens the menu")
                p.menus.action("hidePopover", ["m"]); presses.removeAll()
            }
            let items = try XCTUnwrap(agent.check([:])["items"] as? [[String: Any]])
            func control(_ id: Int) throws -> [String: Any] {
                try XCTUnwrap(items.first { $0["id"] as? Int == id && $0["control"] != nil }, "\(mode): #\(id)")
            }
            XCTAssertNil(try control(3)["reach"], "\(mode): #3's slop outside #2 must not be credited")
            XCTAssertNil(try control(5)["reach"], "\(mode): #5's slop outside #4 must not be credited")
            XCTAssertEqual(try control(7)["reach"] as? [[Double]], [[188, 48, 232, 92]], "\(mode): #7's slop inside #6 is credited")
            XCTAssertNil(try control(9)["reach"], "\(mode): #10 overflowing #8 must not extend #9's reach")
            XCTAssertNil(try control(12)["reach"], "\(mode): press child #12 inside #11 keeps its own reach")
            XCTAssertEqual(try control(11)["reach"] as? [[Double]], [[20, 140, 50, 184]], "\(mode): #11 keeps only its uncovered half")
            XCTAssertEqual(win.hitTest(btn14.convert(CGPoint(x: 40, y: 40), to: win), with: nil) is MenuButton, !painted, mode)
            XCTAssertNil(try control(14)["reach"], "\(mode): #14 reaches its full 47x47 box beyond #13's")
            if case .nothing = agent.pressReach(from: try XCTUnwrap(win.hitTest(slop3, with: nil)), at: slop3) {}
            else { XCTFail("\(mode): slop point outside #2 must resolve to .nothing") }
            }
        }
        }
    }

    func testPortaledLabelInsideCustomInvokerPreservesReachAndRespectsDeclaredParent() throws {
        try withAgentPaints(true) {
        let (p, win, agent) = mounted(menuOps(rootChildren: [2, 4, 6, 7, 10, 11, 14, 17, 20, 23, 24, 27, 28, 31, 33], extra: [
            ["op": "create", "id": 20, "kind": "view", "props": ["id": "info", "popover": "auto"]],
            ["op": "create", "id": 21, "kind": "text", "props": ["text": "Details"]],
            ["op": "children", "id": 20, "ids": [21]],
            // 4: enabled non-press declaration branch; 6 & 23: enabled press branches; 10: disabled branch; 27 & 32: inert branches.
            ["op": "create", "id": 4, "kind": "view"],
            ["op": "create", "id": 6, "kind": "view", "handlers": ["press"]],
            ["op": "create", "id": 23, "kind": "view", "handlers": ["press"]],
            ["op": "create", "id": 10, "kind": "view", "props": ["disabled": "true"]],
            ["op": "create", "id": 27, "kind": "view", "props": ["inert": "true"]],
            ["op": "create", "id": 31, "kind": "view", "handlers": ["press"]],
            ["op": "create", "id": 32, "kind": "view", "props": ["inert": "true"]],
            ["op": "children", "id": 31, "ids": [32]],
            // 2: 47x47 menu button -> 3: box -> 5: portaled noninteractive label declared in #4.
            ["op": "create", "id": 2, "kind": "button", "props": ["popovertarget": "m"], "style": ["appearance": "none"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "create", "id": 5, "kind": "text", "props": ["text": "More", "declaredParent": "4"]],
            ["op": "children", "id": 3, "ids": [5]],
            ["op": "children", "id": 2, "ids": [3]],
            // 7: 47x47 menu button -> 8: box -> 9: portaled noninteractive label declared in press branch #6.
            ["op": "create", "id": 7, "kind": "button", "props": ["popovertarget": "m"], "style": ["appearance": "none"]],
            ["op": "create", "id": 8, "kind": "view"],
            ["op": "create", "id": 9, "kind": "text", "props": ["text": "Row", "declaredParent": "6"]],
            ["op": "children", "id": 8, "ids": [9]],
            ["op": "children", "id": 7, "ids": [8]],
            // 11: 47x47 menu button -> 12: box -> 13: portaled noninteractive label declared in disabled branch #10.
            ["op": "create", "id": 11, "kind": "button", "props": ["popovertarget": "m"], "style": ["appearance": "none"]],
            ["op": "create", "id": 12, "kind": "view"],
            ["op": "create", "id": 13, "kind": "text", "props": ["text": "Off", "declaredParent": "10"]],
            ["op": "children", "id": 12, "ids": [13]],
            ["op": "children", "id": 11, "ids": [12]],
            // 14: 60x44 popover button -> 15: right-half box -> 16: portaled label with its own press handler.
            ["op": "create", "id": 14, "kind": "button", "props": ["popovertarget": "info"], "style": ["appearance": "none"]],
            ["op": "create", "id": 15, "kind": "view"],
            ["op": "create", "id": 16, "kind": "text", "handlers": ["press"], "props": ["text": "Act", "declaredParent": "4"]],
            ["op": "children", "id": 15, "ids": [16]],
            ["op": "children", "id": 14, "ids": [15]],
            // 17: disabled ancestor -> 18: popover button -> 19: box -> 22: portaled label declared in enabled press branch #23.
            ["op": "create", "id": 17, "kind": "view", "props": ["disabled": "true"]],
            ["op": "create", "id": 18, "kind": "button", "props": ["popovertarget": "info"], "style": ["appearance": "none"]],
            ["op": "create", "id": 19, "kind": "view"],
            ["op": "create", "id": 22, "kind": "text", "props": ["text": "Blocked", "declaredParent": "23"]],
            ["op": "children", "id": 19, "ids": [22]],
            ["op": "children", "id": 18, "ids": [19]],
            ["op": "children", "id": 17, "ids": [18]],
            // 24: 30x30 popover button -> 25: 30x30 box -> 26: 47x47 overflowing portaled label declared in #4.
            ["op": "create", "id": 24, "kind": "button", "props": ["popovertarget": "info"], "style": ["appearance": "none"]],
            ["op": "create", "id": 25, "kind": "view"],
            ["op": "create", "id": 26, "kind": "text", "props": ["text": "WidePortal", "declaredParent": "4"]],
            ["op": "children", "id": 25, "ids": [26]],
            ["op": "children", "id": 24, "ids": [25]],
            // 28: 47x47 menu button -> 29: box -> 30: portaled label declared in inert container #27.
            ["op": "create", "id": 28, "kind": "button", "props": ["popovertarget": "m"], "style": ["appearance": "none"]],
            ["op": "create", "id": 29, "kind": "view"],
            ["op": "create", "id": 30, "kind": "text", "props": ["text": "Inert", "declaredParent": "27"]],
            ["op": "children", "id": 29, "ids": [30]],
            ["op": "children", "id": 28, "ids": [29]],
            // 33: 47x47 popover button -> 34: box -> 35: portaled label declared in inert container #32 under press branch #31.
            ["op": "create", "id": 33, "kind": "button", "props": ["popovertarget": "info"], "style": ["appearance": "none"]],
            ["op": "create", "id": 34, "kind": "view"],
            ["op": "create", "id": 35, "kind": "text", "props": ["text": "InertRow", "declaredParent": "32"]],
            ["op": "children", "id": 34, "ids": [35]],
            ["op": "children", "id": 33, "ids": [34]],
            ["op": "frame", "id": 20, "x": 0, "y": 0, "w": 160, "h": 80],
            ["op": "frame", "id": 21, "x": 0, "y": 0, "w": 160, "h": 40],
            ["op": "frame", "id": 4, "x": 240, "y": 40, "w": 40, "h": 40],
            ["op": "frame", "id": 6, "x": 240, "y": 100, "w": 60, "h": 47],
            ["op": "frame", "id": 10, "x": 240, "y": 160, "w": 40, "h": 40],
            ["op": "frame", "id": 23, "x": 240, "y": 220, "w": 60, "h": 47],
            ["op": "frame", "id": 27, "x": 240, "y": 280, "w": 40, "h": 40],
            ["op": "frame", "id": 31, "x": 240, "y": 340, "w": 60, "h": 47],
            ["op": "frame", "id": 32, "x": 0, "y": 0, "w": 40, "h": 40],
            ["op": "frame", "id": 2, "x": 16, "y": 40, "w": 47, "h": 47],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 5, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 7, "x": 80, "y": 40, "w": 47, "h": 47],
            ["op": "frame", "id": 8, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 9, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 11, "x": 144, "y": 40, "w": 47, "h": 47],
            ["op": "frame", "id": 12, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 13, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 14, "x": 16, "y": 120, "w": 60, "h": 44],
            ["op": "frame", "id": 15, "x": 30, "y": 0, "w": 30, "h": 44],
            ["op": "frame", "id": 16, "x": 0, "y": 0, "w": 30, "h": 44],
            ["op": "frame", "id": 17, "x": 100, "y": 120, "w": 60, "h": 47],
            ["op": "frame", "id": 18, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 19, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 22, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 24, "x": 16, "y": 200, "w": 30, "h": 30],
            ["op": "frame", "id": 25, "x": 0, "y": 0, "w": 30, "h": 30],
            ["op": "frame", "id": 26, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 28, "x": 16, "y": 280, "w": 47, "h": 47],
            ["op": "frame", "id": 29, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 30, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 33, "x": 80, "y": 280, "w": 47, "h": 47],
            ["op": "frame", "id": 34, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 35, "x": 0, "y": 0, "w": 47, "h": 47],
        ])) {
            $0.session = nil
            $0.onIntrinsic = nil
            $0.onCovers = nil
        }

        var presses: [UInt32] = []
        p.onPress = { presses.append($0) }
        let menu = try XCTUnwrap(p.views[90]), info = try XCTUnwrap(p.views[20])
        let label5 = try XCTUnwrap(p.views[5]), label9 = try XCTUnwrap(p.views[9])
        let label13 = try XCTUnwrap(p.views[13]), label22 = try XCTUnwrap(p.views[22]), label26 = try XCTUnwrap(p.views[26])
        let label30 = try XCTUnwrap(p.views[30]), label35 = try XCTUnwrap(p.views[35])
        let btn2 = try XCTUnwrap(p.views[2]), branch23 = try XCTUnwrap(p.views[23])
        let disabled10 = try XCTUnwrap(p.views[10])

        XCTAssertFalse(btn2.subviews.contains { $0 is MenuButton }, "agentPaints mounts no MenuButton overlay")

        // Real touch on #5 opens #2's menu through activationButton(from:).
        let t5 = Touch(label5)
        label5.touchesBegan([t5], with: nil); label5.touchesEnded([t5], with: nil)
        XCTAssertTrue(p.menus.isOpen(menu), "touch on portaled label #5 opens menu button #2")
        p.menus.action("hidePopover", ["m"])

        // Real touch on #9 fires declared press branch #6 and opens #7's menu.
        let t9 = Touch(label9)
        label9.touchesBegan([t9], with: nil); label9.touchesEnded([t9], with: nil)
        XCTAssertEqual(presses, [6])
        XCTAssertTrue(p.menus.isOpen(menu), "touch on portaled label #9 opens menu button #7")
        p.menus.action("hidePopover", ["m"]); presses.removeAll()

        // Real touch on #13 is cancelled by disabled declared parent #10 and leaves menu closed.
        let t13 = Touch(label13)
        label13.touchesBegan([t13], with: nil); label13.touchesEnded([t13], with: nil)
        XCTAssertFalse(p.menus.isOpen(menu), "disabled declared parent #10 cancels touch on #13")

        // Real touch on #22 fires declared press branch #23 while ineligible #18 stays closed.
        let t22 = Touch(label22)
        label22.touchesBegan([t22], with: nil); label22.touchesEnded([t22], with: nil)
        XCTAssertEqual(presses, [23])
        XCTAssertFalse(p.menus.isOpen(info), "ineligible #18 under disabled #17 stays closed")
        presses.removeAll()

        // Real touch at (40, 40) on overflowing portaled label #26 opens #24's popover.
        let t26 = Touch(label26, at: CGPoint(x: 40, y: 40))
        label26.touchesBegan([t26], with: nil); label26.touchesEnded([t26], with: nil)
        XCTAssertTrue(p.menus.isOpen(info), "touch at (40, 40) on overflowing portaled label #26 opens #24")
        p.menus.action("hidePopover", ["info"])

        // Real touches on #30 and #35 are cancelled by inert declared parents #27 and #32 (PressPath.isLive).
        let t30 = Touch(label30)
        label30.touchesBegan([t30], with: nil); label30.touchesEnded([t30], with: nil)
        XCTAssertFalse(p.menus.isOpen(menu), "inert declared parent #27 cancels forwarded touch on #30")
        let t35 = Touch(label35)
        label35.touchesBegan([t35], with: nil); label35.touchesEnded([t35], with: nil)
        XCTAssertEqual(presses, [], "inert declared parent #32 blocks forwarded press to #31")
        XCTAssertFalse(p.menus.isOpen(info), "inert declared parent #32 cancels forwarded touch on #35")

        let items = try XCTUnwrap(agent.check([:])["items"] as? [[String: Any]])
        func control(_ id: Int) throws -> [String: Any] {
            try XCTUnwrap(items.first { $0["id"] as? Int == id && $0["control"] != nil }, "#\(id)")
        }
        XCTAssertNil(try control(2)["reach"], "portaled label #5 preserves full 47x47 reach of #2")
        XCTAssertNil(try control(7)["reach"], "portaled label #9 preserves full 47x47 reach of #7")
        XCTAssertNil(try control(6)["reach"], "press branch #6 keeps its own 60x47 reach")
        XCTAssertEqual(try control(11)["reach"] as? [[Double]], [], "disabled declared parent #10 leaves #11 with empty reach")
        XCTAssertNil(try control(16)["reach"], "portaled press label #16 keeps its own reach")
        XCTAssertEqual(try control(14)["reach"] as? [[Double]], [[16, 120, 46, 164]], "#14 keeps only its uncovered half")
        XCTAssertEqual(try control(18)["reach"] as? [[Double]], [], "ineligible #18 has empty reach")
        XCTAssertEqual(try control(24)["reach"] as? [[Double]], [[16, 200, 63, 247]], "overflowing portaled label #26 extends #24's reach to 47x47")
        XCTAssertEqual(try control(28)["reach"] as? [[Double]], [], "inert declared parent #27 leaves #28 with empty reach")
        XCTAssertEqual(try control(33)["reach"] as? [[Double]], [], "inert declared parent #32 under press branch #31 leaves #33 with empty reach")

        let p5 = label5.convert(CGPoint(x: 23, y: 23), to: win)
        XCTAssertTrue(agent.pressReach(from: try XCTUnwrap(win.hitTest(p5, with: nil)), at: p5).isOwn(btn2))
        let p13 = label13.convert(CGPoint(x: 23, y: 23), to: win)
        if case .blocked(let blocked) = agent.pressReach(from: try XCTUnwrap(win.hitTest(p13, with: nil)), at: p13) {
            XCTAssertTrue(blocked === disabled10)
        } else { XCTFail("portaled label under disabled declared parent #10 must return .blocked(#10)") }
        let p22 = label22.convert(CGPoint(x: 23, y: 23), to: win)
        if case .node(let target) = agent.pressReach(from: try XCTUnwrap(win.hitTest(p22, with: nil)), at: p22) {
            XCTAssertTrue(target === branch23, "ineligible #18 falls through to declared press branch #23")
        } else { XCTFail("expected #22 to reach declared press branch #23") }
        let p30 = label30.convert(CGPoint(x: 23, y: 23), to: win)
        if case .nothing = agent.pressReach(from: try XCTUnwrap(win.hitTest(p30, with: nil)), at: p30) {}
        else { XCTFail("portaled label under inert declared parent #27 must return .nothing") }
        let p35 = label35.convert(CGPoint(x: 23, y: 23), to: win)
        if case .nothing = agent.pressReach(from: try XCTUnwrap(win.hitTest(p35, with: nil)), at: p35) {}
        else { XCTFail("portaled label under inert declared parent #32 must return .nothing") }
        }
    }

    func testNativeModuleInsideHandlerlessInvokerIsCreditedWhereTheAgentsTapDeliversIt() throws {
        try withAgentPaints(true) {
        let (p, win, agent) = mounted(menuOps(rootChildren: [2, 4, 6, 8, 10, 20], extra: [
            ["op": "create", "id": 20, "kind": "view", "props": ["id": "info", "popover": "auto"]],
            ["op": "create", "id": 21, "kind": "text", "props": ["text": "Details"]],
            ["op": "children", "id": 20, "ids": [21]],
            // 2: 47x47 handlerless popover button filled by native module #3.
            ["op": "create", "id": 2, "kind": "button", "props": ["popovertarget": "info"], "style": ["appearance": "none"]],
            ["op": "create", "id": 3, "kind": "native"],
            ["op": "children", "id": 2, "ids": [3]],
            // 4: 47x47 handlerless menu button filled by native module #5 (plain UIView without gesture recognizer).
            ["op": "create", "id": 4, "kind": "button", "props": ["popovertarget": "m"], "style": ["appearance": "none"]],
            ["op": "create", "id": 5, "kind": "native"],
            ["op": "children", "id": 4, "ids": [5]],
            // 6: 60x44 handlerless popover button holding native module #7 whose view covers only its right half.
            ["op": "create", "id": 6, "kind": "button", "props": ["popovertarget": "info"], "style": ["appearance": "none"]],
            ["op": "create", "id": 7, "kind": "native"],
            ["op": "children", "id": 6, "ids": [7]],
            // 8: 47x47 handlerless menu button filled by native module #9 whose view has a gesture recognizer (MenuButton yields).
            ["op": "create", "id": 8, "kind": "button", "props": ["popovertarget": "m"], "style": ["appearance": "none"]],
            ["op": "create", "id": 9, "kind": "native"],
            ["op": "children", "id": 8, "ids": [9]],
            // 10: 47x47 handlerless menu button with a `pointerdown` listener, filled by native module #11 (plain UIView).
            ["op": "create", "id": 10, "kind": "button", "handlers": ["pointerdown"], "props": ["popovertarget": "m"], "style": ["appearance": "none"]],
            ["op": "create", "id": 11, "kind": "native"],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "frame", "id": 20, "x": 0, "y": 0, "w": 160, "h": 80],
            ["op": "frame", "id": 21, "x": 0, "y": 0, "w": 160, "h": 40],
            ["op": "frame", "id": 2, "x": 20, "y": 40, "w": 47, "h": 47],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 4, "x": 90, "y": 40, "w": 47, "h": 47],
            ["op": "frame", "id": 5, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 6, "x": 20, "y": 120, "w": 60, "h": 44],
            ["op": "frame", "id": 7, "x": 0, "y": 0, "w": 60, "h": 44],
            ["op": "frame", "id": 8, "x": 160, "y": 40, "w": 47, "h": 47],
            ["op": "frame", "id": 9, "x": 0, "y": 0, "w": 47, "h": 47],
            ["op": "frame", "id": 10, "x": 230, "y": 40, "w": 47, "h": 47],
            ["op": "frame", "id": 11, "x": 0, "y": 0, "w": 47, "h": 47],
        ])) {
            $0.session = nil
            $0.onIntrinsic = nil
            $0.onCovers = nil
        }

        let info = try XCTUnwrap(p.views[20])
        let mod3 = try XCTUnwrap(p.views[3]), mod5 = try XCTUnwrap(p.views[5])
        let mod7 = try XCTUnwrap(p.views[7]), mod9 = try XCTUnwrap(p.views[9]), mod11 = try XCTUnwrap(p.views[11])
        let btn6 = try XCTUnwrap(p.views[6])
        let v3 = TouchConsumingView(frame: mod3.bounds)
        let v5 = TouchConsumingView(frame: mod5.bounds)
        let v7 = TouchConsumingView(frame: CGRect(x: 30, y: 0, width: 30, height: 44))
        let v9 = TouchConsumingView(frame: mod9.bounds)
        v9.addGestureRecognizer(UITapGestureRecognizer())
        mod3.addSubview(v3); mod5.addSubview(v5); mod7.addSubview(v7); mod9.addSubview(v9)
        mod11.addSubview(TouchConsumingView(frame: mod11.bounds))

        // Real touch on module's plain UIView stays in the module; uncovered left half of #7 opens #6's popover.
        let pt3 = v3.convert(CGPoint(x: 23, y: 23), to: win)
        XCTAssertTrue(win.hitTest(pt3, with: nil) === v3)
        let t3 = Touch(v3)
        v3.touchesBegan([t3], with: nil); v3.touchesEnded([t3], with: nil)
        XCTAssertEqual(v3.touches, 1)
        XCTAssertFalse(p.menus.isOpen(info), "touch consumed by native module #3 leaves popover closed")

        let pt7Left = mod7.convert(CGPoint(x: 15, y: 22), to: win)
        XCTAssertTrue(win.hitTest(pt7Left, with: nil) === mod7)
        let t7Left = Touch(mod7, at: CGPoint(x: 15, y: 22))
        mod7.touchesBegan([t7Left], with: nil); mod7.touchesEnded([t7Left], with: nil)
        XCTAssertTrue(p.menus.isOpen(info), "touch on uncovered NodeView half of #7 opens popover")
        p.menus.action("hidePopover", ["info"])

        // Painted mode: module views own hits on #2, #4, #8, and right half of #6; tap #2 still reports nativeView.
        let paintedItems = try XCTUnwrap(agent.check([:])["items"] as? [[String: Any]])
        func control(_ items: [[String: Any]], _ id: Int) throws -> [String: Any] {
            try XCTUnwrap(items.first { $0["id"] as? Int == id && $0["control"] != nil }, "#\(id)")
        }
        XCTAssertEqual(try control(paintedItems, 2)["reach"] as? [[Double]], [], "agentPaints: module view #3 owns hits inside #2")
        XCTAssertEqual(try control(paintedItems, 4)["reach"] as? [[Double]], [], "agentPaints: module view #5 owns hits inside #4")
        XCTAssertEqual(try control(paintedItems, 6)["reach"] as? [[Double]], [[20, 120, 50, 164]], "agentPaints: #6 keeps only its uncovered left half")
        XCTAssertEqual(try control(paintedItems, 8)["reach"] as? [[Double]], [], "agentPaints: module view #9 owns hits inside #8")

        if case .nothing = agent.pressReach(from: v3, at: pt3) {}
        else { XCTFail("module view #3 must not resolve to enclosing invoker #2") }
        XCTAssertTrue(agent.pressReach(from: mod7, at: pt7Left).isOwn(btn6), "uncovered NodeView #7 reaches invoker #6")
        let tapReply = agent.tap(["id": 2])
        XCTAssertEqual(tapReply["nativeView"] as? Bool, true, "tapping #2 preserves nativeView refusal: \(tapReply)")
        // A pointer listener hears a touch on module #11, so the agent's tap delivers it and opens #10's menu: #10 keeps its box.
        XCTAssertNil(try control(paintedItems, 10)["reach"], "agentPaints: #10's listener takes the touch on module #11")
        let listenedReply = agent.tap(["id": 10])
        XCTAssertNil(listenedReply["error"], "\(listenedReply)")
        XCTAssertTrue(p.menus.isOpen(try XCTUnwrap(p.views[90])), "tapping #10 opens its menu: \(listenedReply)")
        p.menus.action("hidePopover", ["m"])

        // Platform mode: MenuButton yields to #9 (gesture recognizer) and covers plain #5; non-menu #2 and #6 stay unchanged.
        try withAgentPaints(false) {
            p.menus.sync()
            let platformItems = try XCTUnwrap(agent.check([:])["items"] as? [[String: Any]])
            XCTAssertEqual(try control(platformItems, 2)["reach"] as? [[Double]], [], "platform: non-menu #2 stays uncredited over module #3")
            XCTAssertNil(try control(platformItems, 4)["reach"], "platform: MenuButton covers plain module #5 without recognizers")
            XCTAssertEqual(try control(platformItems, 6)["reach"] as? [[Double]], [[20, 120, 50, 164]], "platform: #6 keeps only its uncovered left half")
            XCTAssertEqual(try control(platformItems, 8)["reach"] as? [[Double]], [], "platform: MenuButton yields to recognizer-bearing module #9")
            XCTAssertNil(try control(platformItems, 10)["reach"], "platform: MenuButton covers plain module #11")
        }
        }
    }

    func testScrollGainIncludesHitSlopOfScrollPortCutControl() throws {
        let slop: [String: Any] = ["hit_slop_top": 4, "hit_slop_bottom": 4]
        let (_, _, agent) = mounted([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "scroll", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 3, "kind": "view", "handlers": ["press"], "style": slop],
            ["op": "create", "id": 4, "kind": "view", "handlers": ["press"], "style": slop],
            ["op": "create", "id": 5, "kind": "view", "handlers": ["press"], "style": slop],
            ["op": "children", "id": 2, "ids": [3, 4, 5]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 800],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 400, "h": 110],
            ["op": "content", "id": 2, "w": 400, "h": 400],
            // 10 pt into box (14 pt with top slop) -> 30 pt scroll gain reaches 44 pt.
            ["op": "frame", "id": 3, "x": 16, "y": 100, "w": 120, "h": 36],
            // Only 2 pt of top slop inside the 110 pt port -> 42 pt scroll gain reaches 44 pt.
            ["op": "frame", "id": 4, "x": 160, "y": 112, "w": 120, "h": 36],
            // At scroll top 0, top 4 pt slop above port cannot scroll into view -> no vertical gain.
            ["op": "frame", "id": 5, "x": 16, "y": 0, "w": 120, "h": 36],
        ])
        let items = try XCTUnwrap(agent.check([:])["items"] as? [[String: Any]])
        func item(_ id: Int) throws -> [String: Any] {
            try XCTUnwrap(items.first { $0["id"] as? Int == id && $0["control"] != nil }, "#\(id)")
        }
        XCTAssertEqual(try item(3)["reach"] as? [[Double]], [[16, 96, 136, 110]])
        XCTAssertEqual(try item(3)["scrollGain"] as? [Double], [0, 30])
        XCTAssertEqual(try item(4)["reach"] as? [[Double]], [[160, 108, 280, 110]])
        XCTAssertEqual(try item(4)["scrollGain"] as? [Double], [0, 42])
        XCTAssertEqual(try item(5)["reach"] as? [[Double]], [[16, 0, 136, 40]])
        XCTAssertNil(try item(5)["scrollGain"])
    }
}
#endif
