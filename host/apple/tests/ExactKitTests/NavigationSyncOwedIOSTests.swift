#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

/// How often a batch asks UIKit for the stack's transition coordinator. A scrolling list applies many batches that
/// only fill rows, and each read has UIKit search the stack's ancestors
/// ([`transitionCoordinator`](https://developer.apple.com/documentation/uikit/uiviewcontroller/transitioncoordinator)).
/// The counts are of a presenter with one stack in a window: no session, tabs, routes or split.
final class NavigationSyncOwedIOSTests: XCTestCase {
    private var window: UIWindow?

    override func tearDown() {
        window = nil
        super.tearDown()
    }

    func testARowsOnlyBatchReadsTheTransitionCoordinatorTwice() {
        let (p, host, nav) = makeInWindowListPresenter()
        let syncsBefore = host.syncCalls

        p.apply(wireBatch([
            ["op": "collections", "items": [snapshot(1, revision: 3)]],
            ["op": "create", "id": 20, "kind": "view"],
            ["op": "children", "id": 1, "ids": [10, 20]],
            ["op": "frame", "id": 20, "x": 0.0, "y": 40.0, "w": 300.0, "h": 40.0],
            ["op": "content", "id": 1, "w": 300.0, "h": 2000.0],
        ]))

        XCTAssertEqual(host.syncCalls, syncsBefore, "a settled rows-only batch skips the navigation sync")
        // `checkOwned` reads once more where it runs, outside a production bake
        XCTAssertEqual(nav.coordinatorReads, 2 + (RouteGeometry.checksOwnership ? 1 : 0),
                       "`onlyRowFill` and the presenter after the batch's ops each ask `syncOwed`, which reads once")
    }

    func testAPresentOnlyBatchReadsTheTransitionCoordinatorOnce() {
        let (p, host, nav) = makeInWindowListPresenter()
        let syncsBefore = host.syncCalls

        p.apply(wireBatch([["op": "present", "id": 10, "property": "opacity", "x": 0.5]]))

        XCTAssertEqual(host.syncCalls, syncsBefore, "a motion tick runs no navigation pass")
        XCTAssertEqual(nav.coordinatorReads, 1, "`applyPresentOnly` asks `syncOwed`, which reads once")
    }

    func testSyncOwedIsReadOnlyAndSettleNativeMoveClearsTransitionAtBatchStart() throws {
        let session = ExactApp.shared.makeSession(label: "nav-sync-owed-readonly")
        session.clock = 0
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
        let hostController = UIViewController(), view = ExactView(session: session)
        window.rootViewController = hostController
        window.makeKeyAndVisible()
        hostController.view.addSubview(view)
        view.frame = window.bounds
        self.window = window
        defer { session.destroy(); window.isHidden = true }

        XCTAssertNil(session.boot(plan: try fixturePlan("NAVIGATION_SCROLLER"), size: window.bounds.size).error)
        view.layoutIfNeeded()
        let p = session.presenter, host = p.navigationHost
        host.unanimated = true
        waitFor("home route installed") { host.activeRoute != nil && !host.syncOwed }
        let homeNode = try XCTUnwrap(host.activeRoute?.node)
        let openDetail = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "open-detail" && $0.isDescendant(of: homeNode) })
        p.press(openDetail.id)
        waitFor("detail route pushed") { host.navigation?.viewControllers.count == 2 && !host.syncOwed }

        let stack = try XCTUnwrap(host.navigation)
        let routes = stack.viewControllers
        XCTAssertEqual(routes.count, 2, "projected [home, detail]")
        guard routes.count == 2 else { return }
        let home = routes[0], detail = routes[1]
        let detailNode = try XCTUnwrap(host.activeRoute?.node)
        let field = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "field" && $0.isDescendant(of: detailNode) })
        let rowsOnly = wireBatch([["op": "style", "id": Int(field.id), "style": ["opacity": 0.9]]])
        XCTAssertTrue(p.onlyListRows(rowsOnly))

        func replaceStackSilently(_ controllers: [UIViewController]) {
            let delegate = stack.delegate
            stack.delegate = nil
            stack.setViewControllers(controllers, animated: false)
            stack.delegate = delegate
        }
        let stray = UIViewController()

        // Complete a transition whose stack matches the projection (`nativeMove = .transition`).
        host.navigationController(stack, didShow: detail, animated: false)
        XCTAssertNil(host.restDifference)
        XCTAssertFalse(host.syncOwed, "pure read returns false while stacks match")
        XCTAssertFalse(host.syncOwed, "repeated reads remain pure")

        // Adding an unprojected controller keeps `home` and `detail` in stack (`hasSelectedRouteInFlight == false`),
        // so `syncOwed` depends solely on `nativeMove == .transition && restDifference != nil`. Reading `syncOwed`
        // above must NOT have cleared `nativeMove`.
        replaceStackSilently([home, detail, stray])
        XCTAssertNotNil(host.restDifference)
        XCTAssertTrue(host.syncOwed, "reading `syncOwed` earlier must not clear `nativeMove` before a batch settles it")

        // A batch arriving while mismatched keeps `.transition`, runs `sync`, and restores `[home, detail]`.
        host.unanimated = true
        let mismatchSyncs = host.syncCalls
        p.apply(rowsOnly)
        XCTAssertGreaterThan(host.syncCalls, mismatchSyncs, "mismatched post-transition batch still runs navigation sync")
        XCTAssertEqual(stack.viewControllers.count, 2, "sync restores projected [home, detail]")

        // When stacks match, a rows-only batch clears `nativeMove` at the fixed batch step and skips `sync`.
        host.navigationController(stack, didShow: detail, animated: false)
        let settledSyncs = host.syncCalls
        p.apply(rowsOnly)
        XCTAssertEqual(host.syncCalls, settledSyncs, "settled post-transition batch skips full navigation sync")

        // After the batch settled `nativeMove = .none`, subsequent checks skip `restDifference`.
        replaceStackSilently([home, detail, stray])
        XCTAssertNotNil(host.restDifference)
        XCTAssertFalse(host.syncOwed, "once `settleNativeMove` cleared `.transition` at the batch step, `syncOwed` skips `restDifference`")

        // Present-only batches also settle `.transition` at the same fixed batch step.
        replaceStackSilently([home, detail])
        host.navigationController(stack, didShow: detail, animated: false)
        p.apply(wireBatch([["op": "present", "id": Int(field.id), "property": "opacity", "x": 0.8]]))
        replaceStackSilently([home, detail, stray])
        XCTAssertNotNil(host.restDifference)
        XCTAssertFalse(host.syncOwed, "present-only batch settles `.transition` at the fixed batch step")
    }

    /// A presenter with a virtualized list and a settled navigation host whose primary stack is in a window, where
    /// `changing` reads its coordinator.
    private func makeInWindowListPresenter() -> (Presenter, NavigationHost, CountingNavigationController) {
        let p = Presenter()
        p.apply(wireBatch([
            ["op": "collections", "items": [snapshot(1, revision: 1)]],
            ["op": "create", "id": 30, "kind": "view"],
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "children", "id": 1, "ids": [10]],
            ["op": "children", "id": 30, "ids": [1]],
            ["op": "roots", "ids": [30]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
        ]))
        let nav = CountingNavigationController()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
        window.rootViewController = nav
        window.makeKeyAndVisible()
        _ = nav.view
        self.window = window
        let host = p.navigationHost
        host.primaryNavigation = nav
        // Build `listRowDependencies` with one rows-only batch, so the batches the tests count take the rows shortcut
        p.apply(wireBatch([
            ["op": "collections", "items": [snapshot(1, revision: 2)]],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 300.0, "h": 40.0],
        ]))
        XCTAssertNotNil(nav.viewIfLoaded?.window, "the primary stack is in a window")
        nav.coordinatorReads = 0
        return (p, host, nav)
    }

    private func snapshot(_ view: Int, revision: Int) -> [String: Any] {
        ["view": view, "revision": revision, "scrollSequence": 0, "count": 50, "totalExtent": 2000,
         "rows": [["view": 10, "root": 10, "epoch": 1]]]
    }
}

/// A stack that counts the reads of its transition coordinator
private final class CountingNavigationController: UINavigationController {
    var coordinatorReads = 0

    override var transitionCoordinator: (any UIViewControllerTransitionCoordinator)? {
        coordinatorReads += 1
        return super.transitionCoordinator
    }
}
#endif
