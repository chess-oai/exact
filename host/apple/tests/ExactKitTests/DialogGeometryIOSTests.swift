#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactDialogs
@testable import ExactNavigation

final class DialogGeometryIOSTests: XCTestCase {
    private var session: ExactSession?
    private var window: UIWindow?
    override func tearDown() {
        session?.destroy(); session = nil
        window?.isHidden = true; window = nil
        super.tearDown()
    }
    private func until(_ message: String, _ predicate: () -> Bool) {
        let end = Date(timeIntervalSinceNow: 5)
        while !predicate(), Date() < end { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.02)) }
        XCTAssertTrue(predicate(), message)
    }
    private func slots(_ s: ExactSession) -> [String: Any] {
        let json = s.runtime.agent("{\"op\":\"state\"}")
        return ((try? JSONSerialization.jsonObject(with: Data(json.utf8))) as? [String: Any])?["slots"] as? [String: Any] ?? [:]
    }

    func testPointReadsIncludeThePresentedRoutesNativeBackdrop() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a route backdrop needs a scene's window") }
        let s = ExactApp.shared.makeSession(label: "route-backdrop")
        session = s
        let view = ExactView(session: s), host = UIViewController(), w = UIWindow(windowScene: scene)
        w.frame = w.screen.bounds; w.rootViewController = host; w.makeKeyAndVisible(); host.view.addSubview(view)
        window = w
        XCTAssertNil(s.boot(plan: try fixturePlan("ROUTE_BACKDROP"), size: w.bounds.size).error)
        view.frame = host.view.bounds; view.layoutIfNeeded()
        if s.firstDrawMs == nil { s.firstDrawMs = ExactEnv.wall() }
        let p = s.presenter, agent = Agent(session: s)
        defer { host.dismiss(animated: false) }
        let opener = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "open-sheet" })
        p.press(opener.id)
        until("the sheet settles") { p.modalHost.owner?.view.window != nil && !agent.nativeInFlight() }
        let owner = try XCTUnwrap(p.modalHost.owner)
        let container = try XCTUnwrap(owner.presentationController?.containerView)
        let outside = CGPoint(x: container.bounds.midX, y: container.bounds.minY + 5)
        XCTAssertFalse(owner.view.convert(owner.view.bounds, to: container).contains(outside))
        let delivered = try XCTUnwrap(w.hitTest(container.convert(outside, to: w), with: nil))
        XCTAssertTrue(delivered === container || delivered.isDescendant(of: container))
        XCTAssertFalse(delivered === owner.view || delivered.isDescendant(of: owner.view))
        func read(_ point: CGPoint, expected: String, file: StaticString = #filePath, line: UInt = #line) throws {
            let route = try XCTUnwrap(p.navigationHost.modalNavigation?.topViewController as? RouteController)
            let at = p.viewportPoints(container.convert(CGRect(origin: point, size: .zero), to: p.viewport)).origin
            let sample = PointerSample(x: 0, y: 0, buttons: 0, pressure: 0, type: "mouse", id: 1, clientX: at.x, clientY: at.y)
            s.apply(s.runtime.pointer(route.node.id, .move, sample, now: s.now()))
            let state = slots(s)
            XCTAssertEqual(state["hit"] as? String, expected, file: file, line: line)
            XCTAssertEqual(state["hits"] as? String, expected == "none" ? "" : expected, file: file, line: line)
        }
        try read(outside, expected: "sheet")
        let navigation = try XCTUnwrap(p.navigationHost.modalNavigation)
        let bar = navigation.navigationBar
        let chrome = bar.convert(CGPoint(x: bar.bounds.midX, y: bar.bounds.midY), to: container)
        let chromeHit = try XCTUnwrap(w.hitTest(container.convert(chrome, to: w), with: nil))
        XCTAssertTrue(chromeHit === bar || chromeHit.isDescendant(of: bar))
        let excluded = try XCTUnwrap(p.openTopLayer.backdrop?.2)
        let chromePoint = p.viewportPoints(container.convert(CGRect(origin: chrome, size: .zero), to: p.viewport)).origin
        XCTAssertTrue(excluded.contains(chromePoint))
        try read(chrome, expected: "none")
        func readDuringTransition(expected: String, bothLive: Bool) throws {
            until("both native route views are shown during the transition") {
                guard let transition = navigation.transitionCoordinator else { return false }
                return transition.viewController(forKey: .from)?.view.window != nil
                    && transition.viewController(forKey: .to)?.view.window != nil
                    && (!bothLive || p.openTopLayer.frames.count == 2)
            }
            let shown = p.openTopLayer
            let boundary = try XCTUnwrap(shown.modal), backdrop = try XCTUnwrap(shown.backdrop)
            if bothLive { XCTAssertNotEqual(shown.frames[boundary].0, backdrop.0, "the front route differs from the modal boundary") }
            let delivered = try XCTUnwrap(w.hitTest(container.convert(outside, to: w), with: nil))
            XCTAssertFalse(delivered === owner.view || delivered.isDescendant(of: owner.view))
            try read(outside, expected: expected)
        }
        let push = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "open-detail" })
        p.press(push.id)
        try readDuringTransition(expected: "detail", bothLive: true)
        until("the pushed route settles") { p.navigationHost.modalNavigation?.viewControllers.count == 2 && !agent.nativeInFlight() }
        try read(outside, expected: "detail")
        XCTAssertNotNil(navigation.popViewController(animated: true))
        try readDuringTransition(expected: "sheet", bothLive: false)
        until("the popped route settles") { navigation.viewControllers.count == 1 && !agent.nativeInFlight() }
        try read(outside, expected: "sheet")
        container.isUserInteractionEnabled = false
        XCTAssertNil(container.hitTest(outside, with: nil))
        try read(outside, expected: "none")
        container.isUserInteractionEnabled = true
        let beyond = CGPoint(x: container.bounds.maxX + 1, y: outside.y)
        XCTAssertNil(container.hitTest(beyond, with: nil))
        try read(beyond, expected: "none")
    }

    func testStructuralReadsFollowTheSheetsPresentationBetweenEndpoints() throws {
        guard let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene else { throw missing("scene", "native sheet motion requires a scene") }
        let s = ExactApp.shared.makeSession(label: "dialog-animation-geometry")
        session = s
        let view = ExactView(session: s), host = UIViewController(), w = UIWindow(windowScene: scene)
        w.frame = w.screen.bounds; w.rootViewController = host; w.makeKeyAndVisible(); host.view.addSubview(view)
        window = w
        XCTAssertNil(s.boot(plan: try fixturePlan("DIALOG_SHEET_READS"), size: w.bounds.size).error)
        view.frame = host.view.bounds; view.layoutIfNeeded()
        if s.firstDrawMs == nil { s.firstDrawMs = ExactEnv.wall() }
        let p = s.presenter
        defer { p.menus.reset(); host.dismiss(animated: false) }
        p.dialogCommand("showModal", "form")
        until("the sheet appeared") { host.presentedViewController is DialogSheetController && !p.menus.inTransition }
        let sheet = try XCTUnwrap(host.presentedViewController as? DialogSheetController)
        let content = try XCTUnwrap(p.views.values.first { $0.props["id"] == "content" })
        let dialog = try XCTUnwrap(p.views.values.first { $0.props["id"] == "form" })
        until("native geometry rests") { !FrameClock.shared.wants(p.nativeGeometry) }
        let start = content.convert(content.bounds, to: p.viewport)
        var finished = false
        UIView.animate(withDuration: 0.8, delay: 0, options: [.curveLinear]) {
            sheet.view.transform = CGAffineTransform(translationX: 0, y: 160)
            sheet.view.setNeedsLayout(); sheet.view.layoutIfNeeded()
        } completion: { _ in finished = true }
        until("the sheet is between endpoints") {
            guard let layer = content.layer.presentation(), let port = p.viewport.layer.presentation() else { return false }
            let delta = layer.convert(layer.bounds, to: port).minY - start.minY
            return delta > 30 && delta < 120
        }
        let layer = try XCTUnwrap(content.layer.presentation()), port = try XCTUnwrap(p.viewport.layer.presentation())
        let visible = p.viewportPoints(layer.convert(layer.bounds, to: port))
        let destination = p.viewportPoints(content.convert(content.bounds, to: p.viewport))
        XCTAssertGreaterThan(abs(visible.minY - destination.minY), 30)
        let point = CGPoint(x: visible.midX, y: visible.midY)
        let sample = PointerSample(x: 0, y: 0, buttons: 0, pressure: 0, type: "mouse", id: 1, clientX: Double(point.x), clientY: Double(point.y))
        s.apply(s.runtime.pointer(dialog.id, .move, sample, now: s.now()))
        let state = slots(s), frame = (state["rect"] as? String ?? "").split(separator: ",").compactMap { Double($0) }
        XCTAssertEqual(frame.count, 4)
        if frame.count == 4 {
            for (index, pair) in zip(frame, [visible.minX, visible.minY, visible.width, visible.height]).enumerated() {
                XCTAssertEqual(pair.0, pair.1, accuracy: 2, "component \(index); read \(frame), visible \(visible), destination \(destination)")
            }
        }
        XCTAssertEqual(state["hit"] as? String, "content")
        XCTAssertTrue(FrameClock.shared.wants(p.nativeGeometry), "native movement owns geometry frames")
        until("the native animation ends") { finished }
        until("native geometry releases its frames") { !FrameClock.shared.wants(p.nativeGeometry) }
    }

    func testSheetResizeClipsPointReadsToItsVisibleHeight() throws {
        guard let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene else { throw missing("scene", "native sheet resizing requires a scene") }
        let s = ExactApp.shared.makeSession(label: "dialog-resize-geometry")
        session = s
        let view = ExactView(session: s), host = UIViewController(), w = UIWindow(windowScene: scene)
        w.frame = w.screen.bounds; w.rootViewController = host; w.makeKeyAndVisible(); host.view.addSubview(view)
        window = w
        XCTAssertNil(s.boot(plan: try fixturePlan("DIALOG_SHEET_READS"), size: w.bounds.size).error)
        view.frame = host.view.bounds; view.layoutIfNeeded()
        if s.firstDrawMs == nil { s.firstDrawMs = ExactEnv.wall() }
        let p = s.presenter
        defer { p.menus.reset(); host.dismiss(animated: false) }
        p.dialogCommand("showModal", "form")
        until("the sheet appeared") { host.presentedViewController is DialogSheetController && !p.menus.inTransition }
        let sheet = try XCTUnwrap(host.presentedViewController as? DialogSheetController)
        let dialog = try XCTUnwrap(p.views.values.first { $0.props["id"] == "form" })
        sheet.view.frame.size.height = 200
        sheet.view.layoutIfNeeded()
        var finished = false
        UIView.animate(withDuration: 0.8, delay: 0, options: [.curveLinear]) {
            sheet.view.frame.size.height = 400
            sheet.view.layoutIfNeeded()
        } completion: { _ in finished = true }
        until("the sheet is between heights") {
            guard let layer = sheet.view.layer.presentation() else { return false }
            return layer.bounds.height > 240 && layer.bounds.height < 330
        }
        let card = try XCTUnwrap(sheet.view.layer.presentation()), scroll = try XCTUnwrap(sheet.scroller.layer.presentation())
        let port = try XCTUnwrap(p.viewport.layer.presentation())
        let visible = p.viewportPoints(card.convert(card.bounds, to: port).intersection(scroll.convert(scroll.bounds, to: port)))
        let clip = try XCTUnwrap(p.openTopLayer.frames.first { $0.0 == dialog.id }?.2)
        XCTAssertEqual(clip.height, visible.height, accuracy: 3, "the published clip follows native presentation bounds")
        let point = CGPoint(x: visible.midX, y: visible.maxY + 20)
        let presented = try XCTUnwrap(sheet.presentationController?.presentedView)
        let at = p.viewport.convert(point, to: presented)
        XCTAssertTrue(presented.bounds.contains(at), "this point is sheet chrome beyond the visible content clip")
        let delivered = try XCTUnwrap(w.hitTest(p.viewport.convert(point, to: w), with: nil))
        XCTAssertTrue(delivered === presented || delivered.isDescendant(of: presented))
        let sample = PointerSample(x: 0, y: 0, buttons: 0, pressure: 0, type: "mouse", id: 1, clientX: Double(point.x), clientY: Double(point.y))
        s.apply(s.runtime.pointer(dialog.id, .move, sample, now: s.now()))
        XCTAssertEqual(slots(s)["hit"] as? String, "none", "sheet chrome is outside both the content clip and the backdrop")
        XCTAssertEqual(slots(s)["hits"] as? String, "")
        until("the native resize ends") { finished }
    }

    func testScrollingTheSheetDeliversIntersectionWithoutAnotherInput() throws {
        guard let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene else { throw missing("scene", "native sheet scrolling requires a scene") }
        let s = ExactApp.shared.makeSession(label: "dialog-geometry")
        session = s
        let view = ExactView(session: s), host = UIViewController(), w = UIWindow(windowScene: scene)
        w.frame = w.screen.bounds; w.rootViewController = host; w.makeKeyAndVisible(); host.view.addSubview(view)
        window = w
        XCTAssertNil(s.boot(plan: try fixturePlan("DIALOG_SHEET_READS"), size: w.bounds.size).error)
        view.frame = host.view.bounds; view.layoutIfNeeded()
        if s.firstDrawMs == nil { s.firstDrawMs = ExactEnv.wall() }
        let p = s.presenter
        defer { p.menus.reset(); host.dismiss(animated: false) }
        p.dialogCommand("showModal", "form")
        until("the sheet appeared") { host.presentedViewController is DialogSheetController && !p.menus.inTransition }
        let sheet = try XCTUnwrap(host.presentedViewController as? DialogSheetController)
        until("initial observer delivered") { self.slots(s)["observations"] as? Double ?? 0 > 0 }
        XCTAssertEqual(slots(s)["seen"] as? Bool, false)
        // Reading slots does not sample UIKit geometry or send a runner input.
        sheet.scroller.setContentOffset(CGPoint(x: 0, y: 1300), animated: false)
        until("scrolling alone enters the target") { self.slots(s)["seen"] as? Bool == true }
        sheet.scroller.setContentOffset(.zero, animated: false)
        until("scrolling alone leaves the target") { self.slots(s)["seen"] as? Bool == false }
    }

    private final class FixedTouch: UITouch {
        private let target: UIView
        private let point: CGPoint
        init(_ target: UIView, at point: CGPoint) { self.target = target; self.point = point; super.init() }
        override var view: UIView? { target }
        override func location(in view: UIView?) -> CGPoint { target.convert(point, to: view) }
    }

    /// LLP 1123 D2: modal-background inertness blocks direct touches on the page
    /// behind a modal route sheet, while logical pointer bubbling out of the sheet
    /// still reaches ancestors that are not authored `inert`. An authored `inert`
    /// above the route silences the sheet too: a route is an ordinary element of
    /// that subtree, not a modal `dialog`, which HTML exempts from its ancestors'
    /// `inert` (https://html.spec.whatwg.org/multipage/interaction.html#the-inert-attribute).
    func testModalSheetPointerEventsBubbleToNonAuthoredInertAncestors() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a modal sheet needs a scene's window") }
        let s = ExactApp.shared.makeSession(label: "modal-pointer-bubble")
        session = s
        let view = ExactView(session: s), host = UIViewController(), w = UIWindow(windowScene: scene)
        w.frame = w.screen.bounds; w.rootViewController = host; w.makeKeyAndVisible(); host.view.addSubview(view)
        window = w
        XCTAssertNil(s.boot(plan: try fixturePlan("ROUTE_BACKDROP"), size: w.bounds.size).error)
        view.frame = host.view.bounds; view.layoutIfNeeded()
        if s.firstDrawMs == nil { s.firstDrawMs = ExactEnv.wall() }
        let p = s.presenter, agent = Agent(session: s)
        defer { host.dismiss(animated: false) }
        let opener = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "open-sheet" })
        p.press(opener.id)
        until("the modal sheet settles") { p.modalHost.owner?.view.window != nil && !agent.nativeInFlight() }
        let mounted = try XCTUnwrap(p.modalHost.mounted.first)
        let sheetRoute = mounted.route
        let root = try XCTUnwrap(p.logicalParent(of: sheetRoute.id).flatMap { p.views[$0] })
        let child = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "open-detail" })
        let mount = mounted.mount
        XCTAssertTrue(root.inert, "page root is behind the modal sheet")
        XCTAssertFalse(root.authoredInert)
        XCTAssertFalse(sheetRoute.inert, "the modal sheet itself is live")

        root.handlers = ["pointerdown", "pointerup"]; root.syncPointerRecognizer()
        sheetRoute.handlers = []; sheetRoute.syncPointerRecognizer()
        var downs: [UInt32] = []
        p.onPointer = { id, kind, _ in if kind == .down { downs.append(id) } }
        let relayRecognizer = try XCTUnwrap(mount.gestureRecognizers?.compactMap { $0 as? PointerRecognizer }.first { $0.relay != nil })
        let insideTouch = FixedTouch(child, at: CGPoint(x: 20, y: 20))
        let event = UIEvent()

        // 1. Relay-only listener on modal-behind root receives pointerdown from inside the sheet.
        relayRecognizer.touchesBegan([insideTouch], with: event)
        relayRecognizer.touchesEnded([insideTouch], with: event)
        XCTAssertEqual(downs, [root.id], "relayed pointerdown reaches modal-behind ancestor")

        // 2. Direct touch on modal-behind root (no relay) is blocked by modal inertness.
        downs = []
        let rootRecognizer = try XCTUnwrap(root.gestureRecognizers?.compactMap { $0 as? PointerRecognizer }.first)
        let directTouch = FixedTouch(root, at: CGPoint(x: 20, y: 20))
        rootRecognizer.touchesBegan([directTouch], with: event)
        rootRecognizer.touchesEnded([directTouch], with: event)
        XCTAssertTrue(downs.isEmpty, "direct touch on modal-behind root stays inert")

        // 3. In-sheet pointerdown bubbles out of the sheet to modal-behind root.
        downs = []
        sheetRoute.handlers = ["pointerdown", "pointerup"]; sheetRoute.syncPointerRecognizer()
        let routeRecognizer = try XCTUnwrap(sheetRoute.gestureRecognizers?.compactMap { $0 as? PointerRecognizer }.first)
        routeRecognizer.touchesBegan([insideTouch], with: event)
        routeRecognizer.touchesEnded([insideTouch], with: event)
        XCTAssertEqual(downs, [sheetRoute.id, root.id], "in-sheet pointerdown bubbles to modal-behind root")

        // 4. Authored inert="true" on root reaches the sheet's route: neither the route nor root receives a pointerdown.
        downs = []
        p.apply(wireBatch([["op": "props", "id": Int(root.id), "set": ["inert": "true"]]]))
        XCTAssertTrue(root.authoredInert)
        XCTAssertTrue(sheetRoute.authoredInert, "an authored inert ancestor makes the sheet's route inert")
        routeRecognizer.touchesBegan([insideTouch], with: event)
        routeRecognizer.touchesEnded([insideTouch], with: event)
        XCTAssertTrue(downs.isEmpty, "a pointerdown in the authored-inert sheet reaches no listener")

        downs = []
        sheetRoute.handlers = []; sheetRoute.syncPointerRecognizer()
        relayRecognizer.touchesBegan([insideTouch], with: event)
        relayRecognizer.touchesEnded([insideTouch], with: event)
        XCTAssertTrue(downs.isEmpty, "the relay delivers no pointerdown to the authored-inert root")
    }

    /// A modal `dialog` stays a pointer target under an authored `inert` above it:
    /// HTML exempts one from its ancestors' `inert`
    /// (https://html.spec.whatwg.org/multipage/interaction.html#the-inert-attribute).
    /// The inert ancestor's own listener hears nothing (`PointerRecognizer.bubbling`).
    func testADialogHearsPointerdownUnderAnAuthoredInertAncestor() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a dialog's sheet needs a scene's window") }
        let s = ExactApp.shared.makeSession(label: "dialog-inert-ancestor")
        session = s
        let view = ExactView(session: s), host = UIViewController(), w = UIWindow(windowScene: scene)
        w.frame = w.screen.bounds; w.rootViewController = host; w.makeKeyAndVisible(); host.view.addSubview(view)
        window = w
        XCTAssertNil(s.boot(plan: try fixturePlan("DIALOG_SHEET_READS"), size: w.bounds.size).error)
        view.frame = host.view.bounds; view.layoutIfNeeded()
        if s.firstDrawMs == nil { s.firstDrawMs = ExactEnv.wall() }
        let p = s.presenter
        defer { p.menus.reset(); host.dismiss(animated: false) }
        p.dialogCommand("showModal", "form")
        until("the sheet appeared") { host.presentedViewController is DialogSheetController && !p.menus.inTransition }
        let page = try XCTUnwrap(p.views.values.first { $0.props["id"] == "page" })
        let dialog = try XCTUnwrap(p.views.values.first { $0.props["id"] == "form" })
        let content = try XCTUnwrap(p.views.values.first { $0.props["id"] == "content" })
        page.handlers.insert("pointerdown")
        dialog.handlers.insert("pointerdown"); dialog.syncPointerRecognizer()
        var downs: [UInt32] = []
        p.onPointer = { id, kind, _ in if kind == .down { downs.append(id) } }
        let recognizer = try XCTUnwrap(dialog.gestureRecognizers?.compactMap { $0 as? PointerRecognizer }.first)
        let touch = FixedTouch(content, at: CGPoint(x: 20, y: 20)), event = UIEvent()
        recognizer.touchesBegan([touch], with: event)
        recognizer.touchesEnded([touch], with: event)
        XCTAssertEqual(downs, [dialog.id, page.id], "a pointerdown in the dialog bubbles to the page behind it")

        downs = []
        p.apply(wireBatch([["op": "props", "id": Int(page.id), "set": ["inert": "true"]]]))
        XCTAssertTrue(page.authoredInert)
        recognizer.touchesBegan([touch], with: event)
        recognizer.touchesEnded([touch], with: event)
        XCTAssertEqual(downs, [dialog.id], "the dialog hears it and the authored-inert page does not")
    }

    /// Relayed touches from a modal dialog pass over an authored-inert ancestor
    /// listener to reach a live listening ancestor above it — for pointer,
    /// double tap, and contextmenu relays, both with and without a listener in
    /// the dialog — while an authored-inert child inside the dialog silences all.
    func testRelayedTouchesPassOverAnAuthoredInertAncestorToALiveListenerAbove() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a dialog's sheet needs a scene's window") }
        let p = Presenter()
        let host = UIViewController(), w = UIWindow(windowScene: scene)
        w.frame = w.screen.bounds; w.rootViewController = host; w.makeKeyAndVisible()
        p.viewport.frame = host.view.bounds
        host.view.addSubview(p.viewport)
        window = w
        defer { p.menus.reset(); host.dismiss(animated: false) }

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["pointerdown", "pointerup", "dblclick", "contextmenu"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["inert": "true"], "handlers": ["pointerdown", "pointerup", "dblclick", "contextmenu"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["id": "sheet", "semanticTag": "dialog"]],
            ["op": "create", "id": 4, "kind": "view", "props": ["id": "content"]],
            ["op": "create", "id": 5, "kind": "view", "props": ["inert": "true"]],
            ["op": "create", "id": 6, "kind": "view", "props": ["id": "inert-child"]],
            ["op": "children", "id": 5, "ids": [6]],
            ["op": "children", "id": 3, "ids": [4, 5]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 320.0, "h": 400.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 300.0, "h": 240.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 150.0, "h": 80.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 90.0, "w": 150.0, "h": 80.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 0.0, "w": 150.0, "h": 80.0],
        ]))
        p.viewport.layoutIfNeeded()
        p.dialogCommand("showModal", "sheet")
        until("the dialog sheet appeared") { host.presentedViewController is DialogSheetController && !p.menus.inTransition }

        let outer = try XCTUnwrap(p.views[1])
        let inertBox = try XCTUnwrap(p.views[2])
        let dialog = try XCTUnwrap(p.views[3])
        let content = try XCTUnwrap(p.views[4])
        let inertChild = try XCTUnwrap(p.views[6])
        let sheet = try XCTUnwrap(host.presentedViewController as? DialogSheetController)
        let mount = try XCTUnwrap(sheet.view)
        let relayPointer = try XCTUnwrap(mount.gestureRecognizers?.compactMap { $0 as? PointerRecognizer }.first { $0.relay != nil })
        let relay = try XCTUnwrap(relayPointer.relay)
        let relayDouble = try XCTUnwrap(mount.gestureRecognizers?.compactMap { $0 as? UITapGestureRecognizer }.first)
        let relayLong = try XCTUnwrap(mount.gestureRecognizers?.compactMap { $0 as? UILongPressGestureRecognizer }.first)

        XCTAssertFalse(outer.authoredInert)
        XCTAssertTrue(inertBox.authoredInert)
        XCTAssertFalse(dialog.authoredInert, "a modal dialog is exempt from ancestors' inert")
        XCTAssertTrue(inertChild.authoredInert)

        var downs: [UInt32] = []
        p.onPointer = { id, kind, _ in if kind == .down { downs.append(id) } }
        let touch = FixedTouch(content, at: CGPoint(x: 20, y: 20)), event = UIEvent()

        // 1. Without a listener in the dialog: pointer, dblclick, and contextmenu relays skip inertBox and reach outer.
        relayPointer.touchesBegan([touch], with: event)
        relayPointer.touchesEnded([touch], with: event)
        XCTAssertEqual(downs, [outer.id], "relayed pointerdown skips inertBox and reaches outer")
        XCTAssertTrue(relay.listener(content) { $0.handlers.contains("dblclick") } === outer)
        XCTAssertTrue(relay.longPressListener(content, at: CGPoint(x: 20, y: 20)) === outer)
        XCTAssertTrue(relay.gestureRecognizer(relayDouble, shouldReceive: touch))
        XCTAssertTrue(relay.gestureRecognizer(relayLong, shouldReceive: touch))

        // 2. With a pointer listener inside the dialog: the dialog's recognizer delivers to dialog and outer, skipping inertBox.
        downs = []
        dialog.handlers.insert("pointerdown"); dialog.syncPointerRecognizer()
        let dialogPointer = try XCTUnwrap(dialog.gestureRecognizers?.compactMap { $0 as? PointerRecognizer }.first)
        XCTAssertNil(relay.listener(content) { $0.wantsPointer }, "dialog's own pointer recognizer takes the touch")
        dialogPointer.touchesBegan([touch], with: event)
        dialogPointer.touchesEnded([touch], with: event)
        XCTAssertEqual(downs, [dialog.id, outer.id], "dialog and outer hear pointerdown; inertBox does not")

        // 3. An authored-inert child inside the dialog silences relayed listeners above it.
        downs = []
        dialog.handlers = []; dialog.syncPointerRecognizer()
        let inertTouch = FixedTouch(inertChild, at: CGPoint(x: 20, y: 20))
        XCTAssertNil(relay.listener(inertChild) { $0.wantsPointer })
        XCTAssertFalse(relay.gestureRecognizer(relayDouble, shouldReceive: inertTouch))
        XCTAssertFalse(relay.gestureRecognizer(relayLong, shouldReceive: inertTouch))
        relayPointer.touchesBegan([inertTouch], with: event)
        relayPointer.touchesEnded([inertTouch], with: event)
        XCTAssertTrue(downs.isEmpty, "an authored-inert child inside the dialog reaches no ancestor")
    }
}
#endif
