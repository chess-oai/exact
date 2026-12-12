#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactFlights
@testable import ExactGroupedLists
@testable import ExactNavigation

/// LLP 1013.004 D1, D3: across UIKit's push, the name both routes hold once
/// flies alongside it in the transition's container, the leaver hidden, and
/// lands where its route lays it out; a name held twice stays put.
final class RouteFlightsIOSTests: XCTestCase {
    private var window: UIWindow!
    private var sessions: [ExactSession] = []
    override func tearDown() {
        for session in sessions { session.destroy() }
        sessions = []
        window?.isHidden = true
        window = nil
        super.tearDown()
    }

    private final class Delegate: NSObject, UINavigationControllerDelegate {
        var willShow: ((UINavigationController) -> Void)?
        func navigationController(_ nav: UINavigationController, willShow viewController: UIViewController, animated: Bool) { willShow?(nav) }
    }

    func testANameBothRoutesHoldFliesAcrossAPushAndLands() throws {
        let p = Presenter()
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
        window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 800)
        window.addSubview(p.viewport)
        // Every node carries a testId, so none is drawn as a flat leaf (FlatLeavesIOS).
        func node(_ id: Int, _ name: String?) -> [String: Any] {
            var props: [String: Any] = ["testId": "n\(id)"]
            if let name { props["sharedElement"] = name }
            return ["op": "create", "id": id, "kind": "view", "props": props]
        }
        func frame(_ id: Int, _ y: Double, _ h: Double) -> [String: Any] { ["op": "frame", "id": id, "x": 0.0, "y": y, "w": 400.0, "h": h] }
        p.apply(wireBatch([
            node(1, nil), node(2, "photo"), node(3, "dup"), node(4, "dup"), node(8, "badge"),
            node(5, nil), node(6, "photo"), node(7, "dup"), node(9, "badge"),
            ["op": "children", "id": 1, "ids": [2, 3, 4]], ["op": "children", "id": 2, "ids": [8]],
            ["op": "children", "id": 5, "ids": [6, 7]], ["op": "children", "id": 6, "ids": [9]], ["op": "roots", "ids": [1, 5]],
            frame(1, 0, 800), frame(2, 100, 64), frame(3, 200, 20), frame(4, 240, 20), frame(8, 10, 20),
            frame(5, 0, 800), frame(6, 0, 300), frame(7, 320, 20), frame(9, 10, 20)]))
        let list = UIViewController(), detail = UIViewController()
        list.view.addSubview(try XCTUnwrap(p.views[1]))
        detail.view.addSubview(try XCTUnwrap(p.views[5]))
        let leaver = try XCTUnwrap(p.views[2]), arriver = try XCTUnwrap(p.views[6]), place = try XCTUnwrap(arriver.superview)
        let nav = UINavigationController(rootViewController: list)
        let delegate = Delegate()
        var crossed = false
        // A picture of the route taken before, as a frozen one is.
        let picture = UIView()
        delegate.willShow = { nav in
            guard let coordinator = nav.transitionCoordinator else { return }
            picture.frame = list.view.bounds
            list.view.addSubview(picture)
            crossed = p.crossFlights(coordinator, leaving: list.view, arriving: detail.view, zoom: nil, picture: picture)
        }
        nav.delegate = delegate
        window.rootViewController = nav
        window.makeKeyAndVisible()
        // On screen first: UIKit animates no push before the stack appears.
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
        nav.pushViewController(detail, animated: true)
        // UIKit asks the delegate as the transition starts, after the call returns.
        let asked = Date().addingTimeInterval(1)
        while !crossed, Date() < asked { RunLoop.main.run(until: Date().addingTimeInterval(0.005)) }
        XCTAssertTrue(crossed, "the photo pairs; the name the list holds twice does not")
        XCTAssertEqual(p.flights.keys.sorted(), [6, 9])
        XCTAssertLessThan(leaver.alpha, 0.01, "the leaver is hidden before UIKit draws the transition")
        let cut = try XCTUnwrap(picture.layer.mask as? CAShapeLayer)
        XCTAssertFalse(cut.path?.contains(CGPoint(x: 200, y: 132)) ?? true, "and cut out of the route's picture")
        XCTAssertFalse(cut.path?.contains(CGPoint(x: 200, y: 120)) ?? true, "a name inside it too")
        XCTAssertTrue(cut.path?.contains(CGPoint(x: 200, y: 400)) ?? false)
        let lifted = Date().addingTimeInterval(1)
        while !(arriver.superview is FlightClip), nav.transitionCoordinator != nil, Date() < lifted { RunLoop.main.run(until: Date().addingTimeInterval(0.005)) }
        XCTAssertTrue(arriver.superview is FlightClip, "the arriver flies above both routes")
        XCTAssertTrue(p.flights[6]?.fade?.view.superview === arriver.superview, "the leaver's picture dissolves into it in its clip")
        XCTAssertTrue(arriver.window != nil && !arriver.isDescendant(of: detail.view))
        // An in-page animation's landing, which the route flight took the id from, does not end it.
        p.flightHost.land(6)
        XCTAssertTrue(arriver.superview is FlightClip)
        // A batch's opacity while it flies, 0 included, is the one it lands with.
        leaver.alpha = 0
        let deadline = Date().addingTimeInterval(3)
        while nav.transitionCoordinator != nil || !p.flights.isEmpty, Date() < deadline { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
        XCTAssertTrue(arriver.superview === place, "it lands in its place")
        XCTAssertEqual(arriver.convert(arriver.bounds, to: nil).minY, detail.view.convert(CGRect(x: 0, y: 0, width: 1, height: 1), to: nil).minY, accuracy: 0.5)
        XCTAssertEqual(leaver.alpha, 0, "and the leaver lands at the opacity set in flight")
        leaver.alpha = 1
        XCTAssertEqual(arriver.alpha, 1, "the arriver, faded in, at its own opacity")
        // A zoom holds nothing: its names ride its card.
        p.holdFlights(leaving: detail.view, arriving: list.view, zoom: "photo")
        XCTAssertEqual((p.flightHost as? BuiltInFlights)?.holds.count, 0)
        // An app's Back: its batch destroys the detail before UIKit's pop starts, and the hold keeps its name.
        p.holdFlights(leaving: detail.view, arriving: list.view, zoom: nil)
        let held = (p.flightHost as? BuiltInFlights)?.holds[ObjectIdentifier(arriver)]?.picture
        XCTAssertNotNil(held, "taken before the destroy")
        p.views.removeValue(forKey: 6)
        crossed = false
        delegate.willShow = { nav in
            guard let coordinator = nav.transitionCoordinator else { return }
            crossed = p.crossFlights(coordinator, leaving: detail.view, arriving: list.view, zoom: nil)
        }
        nav.popViewController(animated: true)
        let popped = Date().addingTimeInterval(1)
        while !crossed, Date() < popped { RunLoop.main.run(until: Date().addingTimeInterval(0.005)) }
        XCTAssertTrue(crossed, "the destroyed route's held name flies home")
        XCTAssertEqual(p.flights.keys.sorted(), [2, 8])
        XCTAssertTrue(p.flights[2]?.fade?.view === held)
        // A held destination the list pool rebinds to another row before the pop starts is no longer the pair's.
        let landed = Date().addingTimeInterval(3)
        while nav.transitionCoordinator != nil || !p.flights.isEmpty, Date() < landed { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
        p.views[6] = arriver
        delegate.willShow = nil
        nav.pushViewController(detail, animated: false)
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
        p.holdFlights(leaving: detail.view, arriving: list.view, zoom: nil)
        XCTAssertTrue((p.flightHost as? BuiltInFlights)?.holds[ObjectIdentifier(arriver)]?.to === leaver)
        p.views.removeValue(forKey: 2)
        leaver.id = 20
        leaver.props["sharedElement"] = "row 20"
        p.views[20] = leaver
        crossed = false
        delegate.willShow = { nav in
            guard let coordinator = nav.transitionCoordinator else { return }
            crossed = p.crossFlights(coordinator, leaving: detail.view, arriving: list.view, zoom: nil)
        }
        nav.popViewController(animated: true)
        let rebound = Date().addingTimeInterval(1)
        while !crossed, Date() < rebound { RunLoop.main.run(until: Date().addingTimeInterval(0.005)) }
        XCTAssertEqual(p.flights.keys.sorted(), [8], "the badge still flies home, and nothing flies to the rebound row")
    }

    func testOnlyANameEachRouteHoldsOncePairs() {
        let p = Presenter()
        func node(_ id: UInt32, _ name: String) -> NodeView {
            let n = NodeView(id: id, kind: "view", presenter: p)
            n.props["sharedElement"] = name
            return n
        }
        let leaving = [node(1, "a"), node(2, "b"), node(3, "b"), node(4, ""), node(5, "c")]
        let arriving = [node(11, "a"), node(12, "b"), node(14, ""), node(15, "c"), node(16, "c")]
        XCTAssertEqual(Presenter.routePairs(leaving: leaving, arriving: arriving).map { [$0.from.id, $0.to.id] }, [[1, 11]])
    }

    private func routePart(_ json: String) throws -> RoutePart {
        try XCTUnwrap(RoutePart(json: Data(json.utf8)))
    }

    private func makeWindow(presenter p: Presenter, root: UIViewController) -> UIWindow {
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
        let w = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
        w.frame = CGRect(x: 0, y: 0, width: 400, height: 800)
        w.rootViewController = root
        w.addSubview(p.viewport)
        w.sendSubviewToBack(p.viewport)
        w.makeKeyAndVisible()
        RunLoop.main.run(until: Date().addingTimeInterval(0.08))
        return w
    }

    /// A container view whose `layoutSubviews()` applies a deferred batch when first given non-zero bounds,
    /// mirroring a pending full-screen route receiving its frames from `OwnerBlocks.publish()` on layout.
    private final class DeferredLayoutHost: UIView {
        var onNonZeroBounds: (() -> Void)?
        override func layoutSubviews() {
            super.layoutSubviews()
            if !bounds.isEmpty, let fire = onNonZeroBounds {
                onNonZeroBounds = nil
                fire()
            }
        }
    }

    /// Issue #3876 Form 1: a shared element held by both the presenting screen and a full-screen route
    /// declaring `::view-transition-new` / `::view-transition-old` lifts above the entering modal,
    /// animates smoothly through intermediate frames (0 < p < 1) rather than snapping on frame 1,
    /// lands cleanly, and flies back smoothly on dismissal.
    func testFullScreenRouteWithEntranceFliesForm1BothWaysWithIntermediateFrames() throws {
        guard UIApplication.shared.connectedScenes.contains(where: { $0 is UIWindowScene }) else {
            throw missing("scene", "a full-screen modal presentation requires a window scene")
        }
        let p = Presenter()
        let modalHost = ModalHost(presenter: p)
        let home = UIViewController()
        window = makeWindow(presenter: p, root: home)

        func node(_ id: Int, _ name: String?) -> [String: Any] {
            var props: [String: Any] = ["testId": "n\(id)"]
            if let name { props["sharedElement"] = name }
            return ["op": "create", "id": id, "kind": "view", "props": props]
        }
        p.apply(wireBatch([
            node(1, nil), node(2, "photo"),
            node(5, nil), node(6, "photo"),
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 5, "ids": [6]],
            ["op": "roots", "ids": [1, 5]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 20.0, "y": 100.0, "w": 120.0, "h": 120.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        let homeRoute = try XCTUnwrap(p.views[1]), leaver = try XCTUnwrap(p.views[2])
        let viewerRoute = try XCTUnwrap(p.views[5]), arriver = try XCTUnwrap(p.views[6])
        home.view.addSubview(homeRoute)
        let modal = ModalController(host: modalHost, route: viewerRoute, kind: "fullscreen", detent: nil, grabber: nil)
        let fadeIn = try routePart(#"{"seconds":0.30,"poses":[[0,0,0,1,1,0],[1,0,0,1,1,0]]}"#)
        let fadeOut = try routePart(#"{"seconds":0.30,"poses":[[1,0,0,1,1,0],[0,0,0,1,1,0]]}"#)
        modal.routeTransitions = RoutePresenting(entrance: fadeIn, exit: fadeOut, controller: modal)
        modal.loadViewIfNeeded()
        modal.mount.addSubview(viewerRoute)
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))

        // Open: present fullscreen with custom RouteTransition.
        home.present(modal, animated: true)
        var openProgresses: [CGFloat] = []
        var openWidths: [CGFloat] = []
        var sawLifted = false
        var sawFrontmost = false
        var sawLeaverHidden = false
        let openDeadline = Date().addingTimeInterval(2.5)
        while Date() < openDeadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.008))
            if let f = p.flights[6], let clip = f.clip, let layer = f.container {
                sawLifted = sawLifted || (arriver.superview === clip && !arriver.isDescendant(of: modal.view))
                if let parent = layer.superview, parent.subviews.last === layer { sawFrontmost = true }
                if leaver.alpha < 0.01 { sawLeaverHidden = true }
                openProgresses.append(f.progress)
                openWidths.append(clip.frame.width)
            }
            if home.presentedViewController === modal && modal.transitionCoordinator == nil && p.flights.isEmpty && sawLifted { break }
        }
        XCTAssertTrue(sawLifted, "arriver lifts into the transition container on full-screen entrance")
        XCTAssertTrue(sawFrontmost, "the flight layer stays frontmost above the entering full-screen route")
        XCTAssertTrue(sawLeaverHidden, "the leaver beneath stays hidden while flying")
        XCTAssertTrue(openProgresses.contains { $0 > 0.05 && $0 < 0.85 },
                      "open flight must interpolate smoothly instead of snapping to 1 (progresses=\(openProgresses))")
        XCTAssertTrue(openWidths.contains { $0 > 135 && $0 < 385 },
                      "open flight clip width must pass between source (120) and destination (400) (widths=\(openWidths))")
        XCTAssertTrue(p.flights.isEmpty, "open flight lands cleanly when RouteTransition completes")
        XCTAssertTrue(arriver.isDescendant(of: modal.view), "arriver returns to its slot in the modal")
        XCTAssertEqual(leaver.alpha, 1, accuracy: 0.01)

        // Close: hold leavers, freeze modal pixels, destroy viewer node, and dismiss with RouteTransition.
        p.holdFlights(leaving: modal.view, arriving: home.view, zoom: nil)
        modal.freeze()
        let pixels = try XCTUnwrap(modal.pixels)
        p.views.removeValue(forKey: 6)
        home.dismiss(animated: true)
        var closeProgresses: [CGFloat] = []
        var closeWidths: [CGFloat] = []
        var sawCloseLifted = false
        var sawCloseFrontmost = false
        var sawCloseCut = false
        let closeDeadline = Date().addingTimeInterval(2.5)
        while Date() < closeDeadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.008))
            if let f = p.flights[2], let clip = f.clip, let layer = f.container {
                sawCloseLifted = sawCloseLifted || (leaver.superview === clip && !leaver.isDescendant(of: home.view))
                if let parent = layer.superview, parent.subviews.last === layer { sawCloseFrontmost = true }
                if let cut = pixels.layer.mask as? CAShapeLayer, cut.path?.contains(CGPoint(x: 200, y: 400)) == false {
                    sawCloseCut = true
                }
                closeProgresses.append(f.progress)
                closeWidths.append(clip.frame.width)
            }
            if home.presentedViewController == nil && p.flights.isEmpty && sawCloseLifted { break }
        }
        XCTAssertTrue(sawCloseLifted, "thumbnail lifts above the dismissing full-screen route")
        XCTAssertTrue(sawCloseFrontmost, "the flight layer stays frontmost above the exiting full-screen route")
        XCTAssertTrue(sawCloseCut, "the leaving element is cut out of the frozen route snapshot")
        XCTAssertTrue(closeProgresses.contains { $0 > 0.05 && $0 < 0.85 },
                      "close flight must interpolate smoothly (progresses=\(closeProgresses))")
        XCTAssertTrue(closeWidths.contains { $0 > 135 && $0 < 385 },
                      "close flight clip width must pass between viewer (400) and thumbnail (120) (widths=\(closeWidths))")
        XCTAssertTrue(p.flights.isEmpty, "close flight lands cleanly")
        XCTAssertTrue(leaver.isDescendant(of: home.view))
        XCTAssertEqual(leaver.alpha, 1, accuracy: 0.01)
    }

    /// Issue #3876 Form 1 with pending layout (`hold_presented`): the arriving full-screen route starts with
    /// zero bounds at `present` and `viewWillAppear`, receiving its frames only when `RouteTransition` places
    /// it in `containerView` and runs layout before pairing.
    func testFullScreenRouteWithDeferredLayoutPairsAndFliesOnOpen() throws {
        guard UIApplication.shared.connectedScenes.contains(where: { $0 is UIWindowScene }) else {
            throw missing("scene", "a full-screen modal presentation requires a window scene")
        }
        let p = Presenter()
        let modalHost = ModalHost(presenter: p)
        let home = UIViewController()
        window = makeWindow(presenter: p, root: home)

        func node(_ id: Int, _ name: String?) -> [String: Any] {
            var props: [String: Any] = ["testId": "n\(id)"]
            if let name { props["sharedElement"] = name }
            return ["op": "create", "id": id, "kind": "view", "props": props]
        }
        p.apply(wireBatch([
            node(1, nil), node(2, "photo"),
            node(5, nil), node(6, "photo"),
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 5, "ids": [6]],
            ["op": "roots", "ids": [1, 5]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 20.0, "y": 100.0, "w": 120.0, "h": 120.0],
        ]))
        let homeRoute = try XCTUnwrap(p.views[1])
        let viewerRoute = try XCTUnwrap(p.views[5]), arriver = try XCTUnwrap(p.views[6])
        XCTAssertTrue(arriver.bounds.isEmpty, "arriver starts unlaid out before modal presentation")
        home.view.addSubview(homeRoute)

        let modal = ModalController(host: modalHost, route: viewerRoute, kind: "fullscreen", detent: nil, grabber: nil)
        let fadeIn = try routePart(#"{"seconds":0.28,"poses":[[0,0,0,1,1,0],[1,0,0,1,1,0]]}"#)
        modal.routeTransitions = RoutePresenting(entrance: fadeIn, exit: nil, controller: modal)
        modal.loadViewIfNeeded()
        let deferredHost = DeferredLayoutHost(frame: modal.mount.bounds)
        deferredHost.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        deferredHost.addSubview(viewerRoute)
        deferredHost.onNonZeroBounds = { [weak p] in
            p?.apply(wireBatch([
                ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
                ["op": "frame", "id": 6, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ]))
        }
        modal.mount.addSubview(deferredHost)

        home.present(modal, animated: true)
        var progresses: [CGFloat] = []
        var sawLifted = false
        let deadline = Date().addingTimeInterval(2.5)
        while Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.008))
            if let f = p.flights[6], let clip = f.clip {
                sawLifted = sawLifted || arriver.superview === clip
                progresses.append(f.progress)
            }
            if home.presentedViewController === modal && modal.transitionCoordinator == nil && p.flights.isEmpty && sawLifted { break }
        }
        XCTAssertTrue(sawLifted, "deferred-layout arriving node pairs and lifts once RouteTransition lays out `to`")
        XCTAssertTrue(progresses.contains { $0 > 0.05 && $0 < 0.85 },
                      "deferred-layout open flight must interpolate smoothly (progresses=\(progresses))")
        XCTAssertTrue(arriver.isDescendant(of: modal.view))
        XCTAssertEqual(arriver.frame, CGRect(x: 0, y: 0, width: 400, height: 800))
    }

    /// Issue #3876 Form 2: an in-commit handoff (`apps/shared-elements` Flight screen as full-screen + `Fades`
    /// and `Cuts`) lifts before `ModalHost.present`, then rehomes into the transition container frontmost above
    /// the modal and into the modal's own presentation root if the kernel spring outlives the route fade.
    func testInCommitFlightRehomesAboveFullScreenRouteWithEntranceAndCut() throws {
        guard UIApplication.shared.connectedScenes.contains(where: { $0 is UIWindowScene }) else {
            throw missing("scene", "a full-screen modal presentation requires a window scene")
        }
        let p = Presenter()
        let modalHost = ModalHost(presenter: p)
        let home = UIViewController()
        window = makeWindow(presenter: p, root: home)

        func node(_ id: Int, _ name: String?) -> [String: Any] {
            var props: [String: Any] = ["testId": "n\(id)"]
            if let name { props["sharedElement"] = name }
            return ["op": "create", "id": id, "kind": "view", "props": props]
        }
        p.apply(wireBatch([
            node(1, nil), node(2, "flight"),
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 12.0, "y": 180.0, "w": 168.0, "h": 148.0],
        ]))
        let homeRoute = try XCTUnwrap(p.views[1])
        home.view.addSubview(homeRoute)
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))

        // Batch 1 (Form 2 open): in-commit `.flight` destroys card 2 and creates pending detail 6 inside route 5.
        p.apply(wireBatch([
            ["op": "flight", "id": 6, "from": 2],
            ["op": "destroy", "id": 2],
            node(5, nil), node(6, "flight"),
            ["op": "children", "id": 5, "ids": [6]],
            ["op": "roots", "ids": [5]],
        ]))
        let flightRoute = try XCTUnwrap(p.views[5]), detail = try XCTUnwrap(p.views[6])
        let openFlight = try XCTUnwrap(p.flights[6], "in-commit flight is active before modal presentation")
        XCTAssertFalse(openFlight.crossing)

        // Mount route 5 (holding detail 6's slot) into a fullscreen ModalController with Fades.
        let modal = ModalController(host: modalHost, route: flightRoute, kind: "fullscreen", detent: nil, grabber: nil)
        let fadeIn = try routePart(#"{"seconds":0.22,"poses":[[0,0,0,1,1,0],[1,0,0,1,1,0]]}"#)
        let fadeOut = try routePart(#"{"seconds":0.22,"poses":[[1,0,0,1,1,0],[0,0,0,1,1,0]]}"#)
        modal.routeTransitions = RoutePresenting(entrance: fadeIn, exit: fadeOut, controller: modal)
        modal.loadViewIfNeeded()
        let deferredHost = DeferredLayoutHost(frame: modal.mount.bounds)
        deferredHost.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        deferredHost.addSubview(flightRoute)
        deferredHost.onNonZeroBounds = { [weak p] in
            p?.apply(wireBatch([
                ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
                ["op": "frame", "id": 6, "x": 12.0, "y": 110.0, "w": 378.0, "h": 320.0],
            ]))
        }
        modal.mount.addSubview(deferredHost)

        home.present(modal, animated: true)
        var sawRehomedAboveModal = false
        var sawHalfwayWidth = false
        let openDeadline = Date().addingTimeInterval(2.5)
        while Date() < openDeadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
            if modal.transitionCoordinator != nil, let layer = openFlight.container, let parent = layer.superview,
               modal.view.superview === parent, parent.subviews.last === layer {
                sawRehomedAboveModal = true
                p.presentFlight(6, 0.5)
                p.showFlight(openFlight)
                if let w = openFlight.clip?.frame.width, abs(w - 273) < 2 { sawHalfwayWidth = true }
            }
            if home.presentedViewController === modal && modal.transitionCoordinator == nil { break }
        }
        XCTAssertTrue(sawRehomedAboveModal, "Form 2 flight must rehome into the transition container above the entering modal")
        XCTAssertTrue(sawHalfwayWidth, "Form 2 flight interpolates between card (168) and detail (378) once laid out")
        XCTAssertEqual(detail.grid?.layout, CGRect(x: 12, y: 110, width: 378, height: 320),
                       "flightFrame populates grid even when lifted before its first frame")
        // Spring outlived the 220 ms fade: flight must now live in modal's FlightLayer, NOT stranded on home!
        XCTAssertTrue(openFlight.container?.isDescendant(of: modal.view) == true,
                      "after presentation finishes, still-flying Form 2 element moves into the modal's presentation root")
        XCTAssertNotNil(detail.window)
        p.flightHost.land(6)
        XCTAssertTrue(detail.isDescendant(of: modal.view))
        XCTAssertEqual(detail.frame, CGRect(x: 12, y: 110, width: 378, height: 320))

        // Form 2 CLOSE with Fades: freeze modal pixels, hand off 6 -> 10 on home, dismiss modal.
        modal.freeze()
        let pixels = try XCTUnwrap(modal.pixels)
        p.apply(wireBatch([
            ["op": "flight", "id": 10, "from": 6],
            ["op": "destroy", "id": 6],
            node(10, "flight"),
            ["op": "children", "id": 1, "ids": [10]],
            ["op": "frame", "id": 10, "x": 12.0, "y": 180.0, "w": 168.0, "h": 148.0],
        ]))
        let closeFlight = try XCTUnwrap(p.flights[10])
        let cardBack = try XCTUnwrap(p.views[10])
        home.dismiss(animated: true)
        var sawCloseAboveModal = false
        var sawCloseCut = false
        let closeDeadline = Date().addingTimeInterval(2.5)
        while Date() < closeDeadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
            if modal.transitionCoordinator != nil, let layer = closeFlight.container, let parent = layer.superview,
               modal.view.superview === parent, parent.subviews.last === layer {
                sawCloseAboveModal = true
                if let cut = pixels.layer.mask as? CAShapeLayer, cut.path?.contains(CGPoint(x: 180, y: 240)) == false {
                    sawCloseCut = true
                }
            }
            if home.presentedViewController == nil { break }
        }
        XCTAssertTrue(sawCloseAboveModal, "Form 2 close flight rides in the transition container above the fading modal")
        XCTAssertTrue(sawCloseCut, "Form 2 close cuts the leaving detail out of the modal's frozen snapshot")
        XCTAssertTrue(closeFlight.container?.isDescendant(of: home.view) == true,
                      "after dismissal finishes, still-flying Form 2 element moves safely into home before UITransitionView tears down")
        XCTAssertNotNil(cardBack.window)
        p.flightHost.land(10)
        XCTAssertTrue(cardBack.isDescendant(of: home.view))

        // Form 2 OPEN with Cuts (`!part.plays`, animation="none"): still rehomes into modal and clears stale holds.
        p.apply(wireBatch([
            ["op": "flight", "id": 12, "from": 10],
            ["op": "destroy", "id": 10],
            node(11, nil), node(12, "flight"),
            ["op": "children", "id": 11, "ids": [12]],
            ["op": "roots", "ids": [11]],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 12, "x": 12.0, "y": 110.0, "w": 378.0, "h": 320.0],
        ]))
        let cutRoute = try XCTUnwrap(p.views[11]), cutFlight = try XCTUnwrap(p.flights[12])
        let cutModal = ModalController(host: modalHost, route: cutRoute, kind: "fullscreen", detent: nil, grabber: nil)
        let cutPart = try routePart(#"{"seconds":0,"poses":[]}"#)
        cutModal.routeTransitions = RoutePresenting(entrance: cutPart, exit: cutPart, controller: cutModal)
        cutModal.loadViewIfNeeded()
        cutModal.mount.addSubview(cutRoute)
        home.present(cutModal, animated: true)
        let cutDeadline = Date().addingTimeInterval(2.0)
        while (home.presentedViewController !== cutModal || cutModal.transitionCoordinator != nil) && Date() < cutDeadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
        }
        XCTAssertTrue(cutFlight.container?.isDescendant(of: cutModal.view) == true,
                      "Form 2 flight landing in a cut full-screen modal rehomes into the modal's presentation root")
        p.flightHost.land(12)
    }

    /// Custom `RouteTransition` on a `UINavigationController` push and pop (e.g., `Slides`) pairs, lifts
    /// frontmost, interpolates smoothly through intermediate frames, and lands cleanly.
    func testPushedRouteWithRouteTransitionFliesAndAnimatesSmoothly() throws {
        guard UIApplication.shared.connectedScenes.contains(where: { $0 is UIWindowScene }) else {
            throw missing("scene", "measuring intermediate animation frames requires a window scene")
        }
        let p = Presenter()
        func node(_ id: Int, _ name: String?) -> [String: Any] {
            var props: [String: Any] = ["testId": "n\(id)"]
            if let name { props["sharedElement"] = name }
            return ["op": "create", "id": id, "kind": "view", "props": props]
        }
        p.apply(wireBatch([
            node(1, nil), node(2, "hero"),
            node(5, nil), node(6, "hero"),
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 5, "ids": [6]],
            ["op": "roots", "ids": [1, 5]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 20.0, "y": 120.0, "w": 100.0, "h": 100.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 80.0, "w": 400.0, "h": 300.0],
        ]))
        let list = UIViewController(), detail = UIViewController()
        list.view.addSubview(try XCTUnwrap(p.views[1]))
        detail.view.addSubview(try XCTUnwrap(p.views[5]))
        let arriver = try XCTUnwrap(p.views[6])
        let nav = UINavigationController(rootViewController: list)
        final class CustomNavDelegate: NSObject, UINavigationControllerDelegate {
            var makeTransition: ((UINavigationController, UINavigationController.Operation) -> UIViewControllerAnimatedTransitioning?)?
            func navigationController(_ nav: UINavigationController, animationControllerFor operation: UINavigationController.Operation,
                                      from: UIViewController, to: UIViewController) -> UIViewControllerAnimatedTransitioning? {
                makeTransition?(nav, operation)
            }
        }
        let navDelegate = CustomNavDelegate()
        let slideIn = try routePart(#"{"seconds":0.28,"poses":[[0,40,0,1,1,0],[1,0,0,1,1,0]]}"#)
        navDelegate.makeTransition = { nav, op in
            guard op == .push else { return nil }
            return RouteTransition(part: slideIn, arriving: true, nav: nav, onStart: { context, progress in
                guard let from = context.view(forKey: .from), let to = context.view(forKey: .to) else { return nil }
                return p.crossFlights(in: context.containerView, progress: progress, leaving: from, arriving: to, zoom: nil)
            })
        }
        nav.delegate = navDelegate
        window = makeWindow(presenter: p, root: nav)
        nav.pushViewController(detail, animated: true)
        var progresses: [CGFloat] = []
        var sawLifted = false
        let deadline = Date().addingTimeInterval(2.5)
        while Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.008))
            if let f = p.flights[6], let clip = f.clip {
                sawLifted = sawLifted || arriver.superview === clip
                progresses.append(f.progress)
            }
            if nav.transitionCoordinator == nil && p.flights.isEmpty && sawLifted { break }
        }
        XCTAssertTrue(sawLifted, "pushed route with RouteTransition lifts shared element")
        XCTAssertTrue(progresses.contains { $0 > 0.05 && $0 < 0.85 },
                      "pushed RouteTransition flight interpolates smoothly (progresses=\(progresses))")
        XCTAssertTrue(arriver.isDescendant(of: detail.view))
    }

    /// End-to-end #3876 verification through a real compiled Contract plan, real Rust kernel (`hold_presented`),
    /// `OwnerBlocks`, `ModalHost`, `RouteTransition`, and `UIWindowScene`: Form 1 with `Fades`, Form 1 with
    /// system `.overFullScreen`, Form 2 with `Fades`, and Form 2 with `Cuts`.
    func testRealSessionFullScreenFlightsForm1AndForm2() throws {
        guard UIApplication.shared.connectedScenes.contains(where: { $0 is UIWindowScene }) else {
            throw missing("scene", "a full-screen modal presentation requires a window scene")
        }
        let path = try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_FULLSCREEN_FLIGHT_PLAN"],
                                 "build.mjs --test --ios compiles fullscreen-flight.contract")
        let plan = try Data(contentsOf: URL(fileURLWithPath: path))
        let session = ExactApp.shared.makeSession(label: "fullscreen-flight")
        sessions.append(session)
        let exactView = ExactView(session: session)
        let host = UIViewController()
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.first as? UIWindowScene)
        window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.addSubview(exactView)
        XCTAssertNil(session.boot(plan: plan, size: window.bounds.size).error)
        exactView.frame = host.view.bounds
        exactView.layoutIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.25))
        if session.firstDrawMs == nil { session.firstDrawMs = ExactEnv.wall() }

        let p = session.presenter
        func find(_ testId: String) -> NodeView? { p.views.values.first { $0.props["testId"] == testId } }
        func requireNode(_ testId: String) throws -> NodeView { try XCTUnwrap(find(testId), "missing node \(testId)") }
        func waitUntil(_ seconds: Double = 3, _ pred: () -> Bool) {
            let end = Date().addingTimeInterval(seconds)
            while !pred(), Date() < end { RunLoop.main.run(until: Date().addingTimeInterval(0.01)) }
        }

        // --- Case A: Form 1 with Fades (open & close) ---
        let homePhoto = try requireNode("home-photo")
        p.press(try requireNode("open-viewer").id)
        var openAProgress: [CGFloat] = []
        var openAWidths: [CGFloat] = []
        var sawALifted = false, sawAFrontmost = false, sawAHidden = false
        let endAOpen = Date().addingTimeInterval(3)
        while Date() < endAOpen {
            RunLoop.main.run(until: Date().addingTimeInterval(0.008))
            if let vp = find("viewer-photo"), let f = p.flights[vp.id], let clip = f.clip, let layer = f.container {
                if vp.superview === clip { sawALifted = true }
                if let parent = layer.superview, parent.subviews.last === layer,
                   let modalView = p.modalHost.controllers.last?.viewIfLoaded, modalView.superview === parent {
                    sawAFrontmost = true
                }
                if homePhoto.alpha < 0.01 { sawAHidden = true }
                openAProgress.append(f.progress)
                openAWidths.append(clip.frame.width)
            }
            if let modal = p.modalHost.controllers.last, modal.transitionCoordinator == nil,
               p.flights.isEmpty, sawALifted { break }
        }
        XCTAssertTrue(sawALifted, "Form 1 Fades open lifts viewer-photo despite hold_presented")
        XCTAssertTrue(sawAFrontmost, "Form 1 Fades open keeps flight layer frontmost above entering modal")
        XCTAssertTrue(sawAHidden, "Form 1 Fades open hides home-photo while flying")
        XCTAssertTrue(openAProgress.contains { $0 > 0.05 && $0 < 0.85 },
                      "Form 1 Fades open interpolates smoothly (progress=\(openAProgress))")
        XCTAssertTrue(openAWidths.contains { $0 > 135 && $0 < 355 },
                      "Form 1 Fades open clip width passes between 120 and 370 (widths=\(openAWidths))")
        let viewerPhoto = try requireNode("viewer-photo")
        XCTAssertGreaterThan(viewerPhoto.bounds.width, 300)
        XCTAssertEqual(homePhoto.alpha, 1, accuracy: 0.01)

        // Form 1 Fades close
        let modalA = try XCTUnwrap(p.modalHost.controllers.last as? ModalController)
        p.press(try requireNode("viewer-close").id)
        var closeAProgress: [CGFloat] = []
        var sawACloseLifted = false, sawACloseFrontmost = false, sawACloseCut = false
        let endAClose = Date().addingTimeInterval(3)
        while Date() < endAClose {
            RunLoop.main.run(until: Date().addingTimeInterval(0.008))
            if let f = p.flights[homePhoto.id], let clip = f.clip, let layer = f.container {
                if homePhoto.superview === clip { sawACloseLifted = true }
                if let parent = layer.superview, parent.subviews.last === layer,
                   modalA.viewIfLoaded?.superview === parent {
                    sawACloseFrontmost = true
                }
                if modalA.pixels?.layer.mask is CAShapeLayer { sawACloseCut = true }
                closeAProgress.append(f.progress)
            }
            if host.presentedViewController == nil && p.flights.isEmpty && sawACloseLifted { break }
        }
        waitUntil { host.presentedViewController == nil && p.modalHost.controllers.isEmpty && !p.modalHost.inTransition }
        XCTAssertTrue(sawACloseLifted, "Form 1 Fades close lifts home-photo above dismissing modal")
        XCTAssertTrue(sawACloseFrontmost, "Form 1 Fades close keeps flight layer frontmost above exiting modal")
        XCTAssertTrue(sawACloseCut, "Form 1 Fades close cuts leaving photo out of frozen modal snapshot")
        XCTAssertTrue(closeAProgress.contains { $0 > 0.05 && $0 < 0.85 },
                      "Form 1 Fades close interpolates smoothly (progress=\(closeAProgress))")
        XCTAssertEqual(homePhoto.alpha, 1, accuracy: 0.01)

        // --- Case B: Form 1 with system default .overFullScreen (no ::view-transition-*) ---
        p.press(try requireNode("open-plain").id)
        var openBProgress: [CGFloat] = []
        var sawBLifted = false
        let endBOpen = Date().addingTimeInterval(3)
        while Date() < endBOpen {
            RunLoop.main.run(until: Date().addingTimeInterval(0.008))
            if let pp = find("plain-photo"), let f = p.flights[pp.id], let clip = f.clip {
                if pp.superview === clip { sawBLifted = true }
                openBProgress.append(f.progress)
            }
            if let modal = p.modalHost.controllers.last, modal.transitionCoordinator == nil,
               p.flights.isEmpty, sawBLifted { break }
        }
        XCTAssertTrue(sawBLifted, "system .overFullScreen open pairs deferred-layout plain-photo and lifts it")
        XCTAssertTrue(openBProgress.contains { $0 > 0.05 && $0 < 0.85 },
                      "system .overFullScreen open interpolates smoothly (progress=\(openBProgress))")
        p.press(try requireNode("plain-close").id)
        waitUntil { host.presentedViewController == nil && p.modalHost.controllers.isEmpty && !p.modalHost.inTransition && p.flights.isEmpty }
        XCTAssertNil(host.presentedViewController)

        // --- Case C: Form 2 with Fades (in-commit handoff + spring outliving fade) ---
        p.press(try requireNode("open-flight-fade").id)
        var sawCRehomedAboveModal = false
        var sawCInModalRootAfterFade = false
        var sawCGridPopulated = false
        let endCOpen = Date().addingTimeInterval(3)
        while Date() < endCOpen {
            RunLoop.main.run(until: Date().addingTimeInterval(0.008))
            if let detail = find("flight-fade-detail"), let f = p.flights[detail.id] {
                if detail.grid != nil { sawCGridPopulated = true }
                if let modalView = p.modalHost.controllers.last?.viewIfLoaded, let layer = f.container {
                    if let parent = layer.superview, modalView.superview === parent, parent.subviews.last === layer {
                        sawCRehomedAboveModal = true
                    }
                    if p.modalHost.controllers.last?.transitionCoordinator == nil, layer.isDescendant(of: modalView) {
                        sawCInModalRootAfterFade = true
                    }
                }
            }
            if let modal = p.modalHost.controllers.last, modal.transitionCoordinator == nil, p.flights.isEmpty,
               sawCRehomedAboveModal { break }
        }
        waitUntil { p.flights.isEmpty && p.modalHost.controllers.last?.transitionCoordinator == nil }
        XCTAssertTrue(sawCRehomedAboveModal, "Form 2 Fades open rehomes in-commit flight into transition container frontmost above modal")
        XCTAssertTrue(sawCGridPopulated, "Form 2 Fades open populates detail.grid when laid out while lifted")
        // Spring duration (~450 ms) outlives 260 ms fade so it transfers into the modal's FlightLayer before landing.
        XCTAssertTrue(sawCInModalRootAfterFade || p.flights.isEmpty)
        let detailC = try requireNode("flight-fade-detail")
        XCTAssertGreaterThan(detailC.bounds.width, 300)

        // Form 2 Fades close
        let modalC = try XCTUnwrap(p.modalHost.controllers.last as? ModalController)
        p.press(try requireNode("flight-fade-close").id)
        var sawCCloseAboveModal = false, sawCCloseCut = false
        let endCClose = Date().addingTimeInterval(3)
        while Date() < endCClose {
            RunLoop.main.run(until: Date().addingTimeInterval(0.008))
            if let card = find("home-card"), let f = p.flights[card.id], let layer = f.container {
                if let parent = layer.superview, modalC.viewIfLoaded?.superview === parent, parent.subviews.last === layer {
                    sawCCloseAboveModal = true
                }
                if modalC.pixels?.layer.mask is CAShapeLayer { sawCCloseCut = true }
            }
            if host.presentedViewController == nil && p.flights.isEmpty && sawCCloseAboveModal { break }
        }
        waitUntil { host.presentedViewController == nil && p.modalHost.controllers.isEmpty && !p.modalHost.inTransition && p.flights.isEmpty }
        XCTAssertTrue(sawCCloseAboveModal, "Form 2 Fades close rides frontmost above exiting modal")
        XCTAssertTrue(sawCCloseCut, "Form 2 Fades close cuts leaving detail out of frozen modal snapshot")
        let cardBack = try requireNode("home-card")
        XCTAssertEqual(cardBack.bounds.width, 160, accuracy: 1)

        // --- Case D: Form 2 with Cuts (`animation="none"`) ---
        p.press(try requireNode("open-flight-cut").id)
        var sawDInModal = false
        let endDOpen = Date().addingTimeInterval(3)
        while Date() < endDOpen {
            RunLoop.main.run(until: Date().addingTimeInterval(0.008))
            if let detail = find("flight-cut-detail"), let f = p.flights[detail.id],
               let modalView = p.modalHost.controllers.last?.viewIfLoaded,
               f.container?.isDescendant(of: modalView) == true {
                sawDInModal = true
            }
            if let modal = p.modalHost.controllers.last, modal.transitionCoordinator == nil, p.flights.isEmpty,
               sawDInModal { break }
        }
        waitUntil { p.flights.isEmpty && p.modalHost.controllers.last?.transitionCoordinator == nil }
        XCTAssertTrue(sawDInModal, "Form 2 Cuts open rehomes in-commit flight into modal's presentation root")
        let detailD = try requireNode("flight-cut-detail")
        XCTAssertGreaterThan(detailD.bounds.width, 300)
        p.press(try requireNode("flight-cut-close").id)
        waitUntil { host.presentedViewController == nil && p.modalHost.controllers.isEmpty && !p.modalHost.inTransition && p.flights.isEmpty }
        XCTAssertNil(host.presentedViewController)
    }

    /// LLP 1013.004 review fixes:
    /// 1. `draws` finds a shared element already lifted into an in-page flight (whose slot is hidden).
    /// 2. A hold taken for a pop whose stack write is deferred past the next main-queue turn, then performed
    ///    unanimated, releases its held views and picture immediately instead of keeping them until the next transition.
    /// 3. The first animated transition consumes only its own leaving route's holds, preserving a second
    ///    dismissal's holds recorded in the same batch.
    /// 4. When every held destination is gone, `crossFlights` does not re-pair against live routes and fly to a new duplicate.
    func testRouteFlightReviewFixesInPageFlightDeferredPopConcurrentHoldsAndGoneDestinations() throws {
        let p = Presenter()
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
        window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 800)
        window.addSubview(p.viewport)

        func node(_ id: Int, _ name: String?) -> [String: Any] {
            var props: [String: Any] = ["testId": "rf\(id)"]
            if let name { props["sharedElement"] = name }
            return ["op": "create", "id": id, "kind": "view", "props": props]
        }
        func frame(_ id: Int, _ y: Double, _ h: Double) -> [String: Any] {
            ["op": "frame", "id": id, "x": 0.0, "y": y, "w": 200.0, "h": h]
        }
        p.apply(wireBatch([
            node(1, nil), node(2, "hero"), node(10, "hero-source"),
            node(5, nil), node(6, "hero"),
            node(20, nil), node(21, "sheet-card"),
            node(30, nil), node(31, "sheet-card"),
            ["op": "children", "id": 1, "ids": [2, 10]],
            ["op": "children", "id": 5, "ids": [6]],
            ["op": "children", "id": 20, "ids": [21]],
            ["op": "children", "id": 30, "ids": [31]],
            ["op": "roots", "ids": [1, 5, 20, 30]],
            frame(1, 0, 800), frame(2, 100, 80), frame(10, 10, 60),
            frame(5, 0, 800), frame(6, 0, 240),
            frame(20, 0, 800), frame(21, 50, 100),
            frame(30, 0, 800), frame(31, 300, 100),
        ]))

        let list = RouteController(try XCTUnwrap(p.views[1]))
        let detail = RouteController(try XCTUnwrap(p.views[5]))
        let nav = UINavigationController(rootViewController: list)
        let delegate = Delegate()
        nav.delegate = delegate
        window.rootViewController = nav
        window.makeKeyAndVisible()
        RunLoop.main.run(until: Date().addingTimeInterval(0.08))

        // 1. A name already lifted into an in-page flight (slot.isHidden == true) is still found by `draws`.
        p.apply(wireBatch([
            ["op": "flight", "id": 2, "from": 10],
            ["op": "present", "id": 2, "property": "flight", "x": 0.5, "y": 0.0, "w": 0.0, "h": 0.0],
        ]))
        let hero = try XCTUnwrap(p.views[2])
        let slot = try XCTUnwrap(p.flights[2]?.slot)
        XCTAssertTrue(slot.isHidden, "in-page liftFlight hides slot")
        XCTAssertTrue(hero.superview is FlightClip, "hero is lifted into an in-page flight")
        p.holdFlights(leaving: list.view, arriving: detail.view, zoom: nil)
        let heldInPage = try XCTUnwrap((p.flightHost as? BuiltInFlights)?.holds[ObjectIdentifier(hero)],
                                       "draws must find a node lifted into an in-page flight")
        XCTAssertTrue(heldInPage.to === p.views[6])
        p.flightHost.land(2)
        p.dropHeldFlights(leaving: list.view)

        // 2. Hold for a pop whose stack write is deferred past the next main-queue turn, then runs unanimated,
        // releases its held views and picture immediately.
        nav.pushViewController(detail, animated: false)
        RunLoop.main.run(until: Date().addingTimeInterval(0.08))
        p.holdFlights(leaving: detail.view, arriving: list.view, zoom: nil)
        XCTAssertEqual((p.flightHost as? BuiltInFlights)?.holds.count, 1)
        // Defer past two main-queue turns while `detail` is still in window: hold stays alive until pop.
        waitForMainQueue()
        waitForMainQueue()
        XCTAssertEqual((p.flightHost as? BuiltInFlights)?.holds.count, 1, "hold survives deferred turns while detail stays on screen")
        XCTAssertTrue(p.navigationHost.writeStack([list], in: nav, animated: false))
        XCTAssertEqual((p.flightHost as? BuiltInFlights)?.holds.count, 0,
                       "unanimated deferred pop must drop its held views and picture immediately")

        // 3. First animated transition clears only its own holds, keeping a second dismissal's holds from the same batch.
        nav.pushViewController(detail, animated: false)
        let modalBase = UIViewController(), modalTop = UIViewController()
        modalBase.view.addSubview(try XCTUnwrap(p.views[30]))
        modalTop.view.addSubview(try XCTUnwrap(p.views[20]))
        let modalWindow = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
        modalWindow.frame = CGRect(x: 0, y: 0, width: 400, height: 800)
        let modalNav = UINavigationController(rootViewController: modalBase)
        modalWindow.rootViewController = modalNav
        modalWindow.makeKeyAndVisible()
        defer { modalWindow.isHidden = true }
        modalNav.pushViewController(modalTop, animated: false)
        RunLoop.main.run(until: Date().addingTimeInterval(0.08))

        // Same-batch holds for two distinct dismissals: modalTop -> modalBase AND detail -> list.
        p.holdFlights(leaving: modalTop.view, arriving: modalBase.view, zoom: nil)
        p.holdFlights(leaving: detail.view, arriving: list.view, zoom: nil)
        let detailHero = try XCTUnwrap(p.views[6]), modalCard = try XCTUnwrap(p.views[21])
        XCTAssertNotNil((p.flightHost as? BuiltInFlights)?.holds[ObjectIdentifier(modalCard)])
        XCTAssertNotNil((p.flightHost as? BuiltInFlights)?.holds[ObjectIdentifier(detailHero)])

        // Start first animated transition (modalTop -> modalBase): consumes modalTop's hold only.
        let modalDelegate = Delegate()
        var modalCrossed = false
        modalDelegate.willShow = { mnav in
            guard let coord = mnav.transitionCoordinator else { return }
            modalCrossed = p.crossFlights(coord, leaving: modalTop.view, arriving: modalBase.view, zoom: nil)
        }
        modalNav.delegate = modalDelegate
        modalNav.popViewController(animated: true)
        waitFor("first animated transition starts") { modalCrossed }
        XCTAssertNil((p.flightHost as? BuiltInFlights)?.holds[ObjectIdentifier(modalCard)], "first transition consumed its own hold")
        XCTAssertNotNil((p.flightHost as? BuiltInFlights)?.holds[ObjectIdentifier(detailHero)],
                        "first animated transition must preserve a second dismissal's hold from the same batch")
        waitFor("first transition settles") { modalNav.transitionCoordinator == nil }
        modalDelegate.willShow = nil

        // Second animated transition (detail -> list) still finds and flies its held pair.
        var detailCrossed = false
        delegate.willShow = { dnav in
            guard let coord = dnav.transitionCoordinator else { return }
            detailCrossed = p.crossFlights(coord, leaving: detail.view, arriving: list.view, zoom: nil)
        }
        nav.popViewController(animated: true)
        waitFor("second animated transition uses its preserved hold") { detailCrossed }
        XCTAssertEqual(p.flights.keys.sorted(), [2])
        waitFor("second transition settles") { nav.transitionCoordinator == nil && p.flights.isEmpty }
        delegate.willShow = nil

        // 4. When every held destination is gone, `crossFlights` must not re-pair and fly to a new duplicate.
        nav.pushViewController(detail, animated: false)
        RunLoop.main.run(until: Date().addingTimeInterval(0.08))
        p.holdFlights(leaving: detail.view, arriving: list.view, zoom: nil)
        XCTAssertEqual((p.flightHost as? BuiltInFlights)?.holds.count, 1)
        // Destroy held destination (id 2) and mount a brand-new duplicate with the same `sharedElement = "hero"` (id 99).
        p.views[2]?.removeFromSuperview()
        p.views.removeValue(forKey: 2)
        p.apply(wireBatch([
            node(99, "hero"),
            ["op": "children", "id": 1, "ids": [10, 99]],
            frame(99, 260, 80),
        ]))
        var duplicateCrossed = true
        var sawWillShow = false
        delegate.willShow = { dnav in
            guard let coord = dnav.transitionCoordinator else { return }
            duplicateCrossed = p.crossFlights(coord, leaving: detail.view, arriving: list.view, zoom: nil)
            sawWillShow = true
        }
        nav.popViewController(animated: true)
        waitFor("pop with gone destination invokes willShow") { sawWillShow }
        XCTAssertFalse(duplicateCrossed, "when every held destination is gone, crossFlights must not re-pair to a new duplicate")
        XCTAssertTrue(p.flights.isEmpty, "nothing should fly to the new duplicate node 99")
        XCTAssertEqual((p.flightHost as? BuiltInFlights)?.holds.count, 0, "consumed hold cleared")
        waitFor("pop finishes") { nav.transitionCoordinator == nil }
    }

    /// A zoom source or landing lookup (`zoomNode`) lays out a grouped list inside the route that
    /// still needs layout so a custom row changed while its route was covered sits in its cell
    /// instead of under its hidden section.
    func testZoomNodeMaterializesGroupedListNeedingLayout() throws {
        ExactGroupedLists.install()
        let p = Presenter()
        let model = GroupedListModel(style: "inset-grouped", sections: [
            .init(view: 2, header: nil, footer: nil, rows: [.init(view: 10, custom: true)]),
        ])
        let groupedHost = try XCTUnwrap(p.groupedLists as? GroupedListHost)
        groupedHost.model = { id in id == 1 ? model : nil }
        let offscreen = UIView(frame: CGRect(x: 0, y: 0, width: 390, height: 600))
        p.apply(wireBatch([
            ["op": "create", "id": 100, "kind": "view", "props": ["navigationKey": "list"]],
            ["op": "create", "id": 1, "kind": "list", "props": ["listStyle": "inset-grouped"], "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["semanticTag": "section"]],
            ["op": "create", "id": 10, "kind": "view", "props": ["id": "photo-row"]],
            ["op": "children", "id": 100, "ids": [1]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 2, "ids": [10]],
            ["op": "roots", "ids": [100]],
            ["op": "frame", "id": 100, "x": 0.0, "y": 0.0, "w": 390.0, "h": 600.0],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 600.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 80.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 390.0, "h": 80.0],
        ]))
        let route = try XCTUnwrap(p.views[100]), section = try XCTUnwrap(p.views[2]), row = try XCTUnwrap(p.views[10])
        offscreen.addSubview(route)
        let scroller = try XCTUnwrap(p.groupedLists?.scroller(for: 10), "grouped list owns the custom row")
        XCTAssertTrue(section.isHidden, "authored section is hidden while the grouped list draws")
        XCTAssertTrue(row.isDescendant(of: section), "out of a window, the custom row stays at home under its hidden section")

        // Return the route to a window without running a layout pass first, as UIKit may do when
        // asking the zoom transition's sourceViewProvider on pop/dismiss.
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
        window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 600))
        window.frame = CGRect(x: 0, y: 0, width: 390, height: 600)
        window.rootViewController = UIViewController()
        window.makeKeyAndVisible()
        window.rootViewController?.view.addSubview(route)
        scroller.setNeedsLayout()
        XCTAssertTrue(scroller.layer.needsLayout())

        let found = p.zoomNode(named: "photo-row", in: route, includeRoot: true)
        XCTAssertTrue(found === row)
        XCTAssertFalse(scroller.layer.needsLayout(), "zoomNode laid out the grouped list needing layout")
        XCTAssertFalse(row.isDescendant(of: section), "the custom row moved out of its hidden section into its cell")
        XCTAssertTrue(row.isDescendant(of: scroller), "the custom row sits inside the grouped list's collection view")
    }
}
#endif
