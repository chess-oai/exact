#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

/// A held navigation sync triggered while a `.zoom` push is still in flight must run
/// after UIKit finishes tearing down the zoom transition coordinator rather than
/// synchronously inside its completion handler (`NavigationIOS.swift`).
final class ZoomPushTransitionIOSTests: XCTestCase {
    private var window: UIWindow?
    private var sessions: [ExactSession] = []

    override func tearDown() {
        for session in sessions { session.destroy() }
        sessions = []
        window?.isHidden = true
        window = nil
        super.tearDown()
    }

    private func frame(_ id: Int, x: Double = 0, y: Double = 0, w: Double = 402, h: Double = 874) -> [String: Any] {
        ["op": "frame", "id": id, "x": x, "y": y, "w": w, "h": h]
    }

    func testMidZoomPushPopSettlesWithoutWedgingNavigationController() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip(".zoom navigation transitions require iOS 18+") }
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        guard let scene = scenes.first(where: { $0.activationState == .foregroundActive }) ?? scenes.first else {
            throw missing("scene", "UIKit runs zoom transitions only in a window a scene holds")
        }

        let session = ExactApp.shared.makeSession(label: "zoom-push-mid-pop")
        sessions.append(session)
        XCTAssertNotNil(session.boot(plan: Data(), size: CGSize(width: 402, height: 874)).error, "no plan in no bytes")

        let view = ExactView(session: session)
        let host = UIViewController()
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.addSubview(view)
        view.frame = host.view.bounds
        self.window = window
        session.presenter.viewport.frame = host.view.bounds

        let apply: ([[String: Any]]) -> Void = { ops in session.apply(wireBatch(ops)) }

        // Root stack with a single route holding a zoom source element ("cover-1").
        apply([
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "shelf"]],
            frame(1),
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "shelf"]],
            frame(2),
            ["op": "create", "id": 3, "kind": "view", "props": ["id": "cover-1"]],
            frame(3, x: 24, y: 140, w: 120, h: 180),
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
        ])

        let nav = try XCTUnwrap(session.presenter.navigationHost.primaryNavigation)
        waitFor("initial stack settles on shelf") {
            nav.viewControllers.count == 1 && nav.transitionCoordinator == nil
        }

        // Push a detail route that zooms from "cover-1".
        apply([
            ["op": "create", "id": 10, "kind": "view",
             "props": ["navigationKey": "detail-1", "navigationSource": "cover-1"]],
            frame(10),
            ["op": "create", "id": 11, "kind": "button", "handlers": ["press"], "props": ["id": "back"]],
            frame(11, x: 0, y: 0, w: 80, h: 44),
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 1, "ids": [2, 10]],
            ["op": "props", "id": 1, "set": ["navigationKey": "detail-1"], "clear": []],
        ])

        waitFor("zoom push starts animating") {
            nav.transitionCoordinator != nil
        }
        let pushed = try XCTUnwrap(nav.topViewController as? RouteController)
        XCTAssertNotNil(pushed.preferredTransition, "pushed route carries UIKit's .zoom transition")

        // Immediately pop back to shelf while the zoom push is still running, queuing a held sync.
        apply([
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "props", "id": 1, "set": ["navigationKey": "shelf"], "clear": []],
            ["op": "destroy", "id": 11],
            ["op": "destroy", "id": 10],
        ])
        XCTAssertTrue(session.presenter.navigationHost.pendingSync, "popping mid-transition must queue a held sync")

        waitFor(
            "stack settles back to shelf without wedging",
            facts: {
                "count=\(nav.viewControllers.count) top=\((nav.topViewController as? RouteController)?.key ?? "nil") coordinator=\(String(describing: nav.transitionCoordinator))"
            }
        ) {
            nav.transitionCoordinator == nil
                && nav.viewControllers.count == 1
                && (nav.topViewController as? RouteController)?.key == "shelf"
        }

        // A subsequent zoom push must still animate and settle cleanly.
        apply([
            ["op": "create", "id": 20, "kind": "view",
             "props": ["navigationKey": "detail-2", "navigationSource": "cover-1"]],
            frame(20),
            ["op": "create", "id": 21, "kind": "button", "handlers": ["press"], "props": ["id": "back"]],
            frame(21, x: 0, y: 0, w: 80, h: 44),
            ["op": "children", "id": 20, "ids": [21]],
            ["op": "children", "id": 1, "ids": [2, 20]],
            ["op": "props", "id": 1, "set": ["navigationKey": "detail-2"], "clear": []],
        ])

        waitFor("subsequent zoom push starts animating") {
            nav.transitionCoordinator != nil
        }
        XCTAssertNotNil((nav.topViewController as? RouteController)?.preferredTransition,
                        "subsequent push carries UIKit's .zoom transition")

        waitFor(
            "subsequent zoom push settles on detail-2",
            facts: {
                "count=\(nav.viewControllers.count) top=\((nav.topViewController as? RouteController)?.key ?? "nil") coordinator=\(String(describing: nav.transitionCoordinator))"
            }
        ) {
            nav.transitionCoordinator == nil
                && nav.viewControllers.count == 2
                && (nav.topViewController as? RouteController)?.key == "detail-2"
        }
    }
}
#endif
