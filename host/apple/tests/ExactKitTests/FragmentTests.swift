import XCTest
@testable import ExactKit
@testable import ExactNavigation
@testable import ExactImages
#if os(macOS)
import AppKit
#else
import UIKit
#endif

final class FragmentTests: XCTestCase {
    private var session: ExactSession!
    private var assets: URL!
    private var oldAssets: URL!
    #if os(macOS)
    private var window: NSWindow!
    /// A field beside the session's view in its window: another owner's focus.
    private var outside: NSTextField?
    #else
    private var window: UIWindow!
    #endif

    override func tearDown() {
        session?.destroy(); session = nil
        #if os(macOS)
        window?.close(); outside = nil
        KeyboardNavigation.agent = nil
        #else
        window?.isHidden = true
        #endif
        window = nil
        if let oldAssets { ExactApp.shared.assetRoot = oldAssets }
        if let assets { try? FileManager.default.removeItem(at: assets) }
        super.tearDown()
    }

    private func fixture() throws {
        #if os(macOS)
        _ = NSApplication.shared
        KeyboardNavigation.agent = true
        #endif
        assets = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: assets, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: assets.appendingPathComponent("assets"), withIntermediateDirectories: true)
        try "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100\" height=\"800\"><rect width=\"100\" height=\"800\"/></svg>"
            .write(to: assets.appendingPathComponent("assets/late.svg"), atomically: true, encoding: .utf8)
        oldAssets = ExactApp.shared.assetRoot
        ExactApp.shared.assetRoot = assets
        session = ExactApp.shared.makeSession(label: "fragment")
        XCTAssertTrue(session.openIncoming("/item/7#moves"))
        // Keep the real loader pending until the assertion releases the decode.
        session.loader.testRequest = { _ in (0, 8) }
        let bytes = try Data(contentsOf: URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_FRAGMENT_PLAN"])))
        let size = CGSize(width: 320, height: 400)
        let view = session.presenter.viewport
        view.frame = CGRect(origin: .zero, size: size)
        #if os(macOS)
        window = NSWindow(contentRect: CGRect(origin: .zero, size: size), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.autorecalculatesKeyViewLoop = false
        if let outside {
            let content = NSView(frame: CGRect(origin: .zero, size: size))
            content.addSubview(view); content.addSubview(outside)
            window.contentView = content
        } else {
            window.contentView = view
        }
        #else
        window = UIWindow(frame: CGRect(origin: .zero, size: size))
        let controller = UIViewController()
        controller.view = view
        window.rootViewController = controller
        #endif
        #if os(macOS)
        window.orderFront(nil)
        #else
        window.makeKeyAndVisible()
        #endif
        XCTAssertNil(session.boot(plan: bytes, size: size).error)
        session.apply(session.runtime.dataReady())
        waitFor("the launch fragment") { self.session.presenter.fragmentArm == nil && self.offset > 100 }
        XCTAssertGreaterThan(gap("moves"), 1, "the unloaded tail leaves too little scroll range to align the target")
        XCTAssertNil(try node("picture").raster)
    }

    private func node(_ name: String) throws -> NodeView {
        try XCTUnwrap(session.presenter.views.values.first { $0.props["id"] == name || $0.props["testId"] == name })
    }

    private var offset: CGFloat {
        let port = try! node("port")
        #if os(macOS)
        return port.scroll!.contentView.bounds.minY
        #else
        // As CSS `scrollTop` reads it: past the top inset the port takes where it reaches under the window's band
        let scroll = port.scrollView!
        return scroll.contentOffset.y + scroll.adjustedContentInset.top
        #endif
    }

    private func gap(_ name: String) -> CGFloat {
        let target = try! node(name), port = try! node("port")
        #if os(macOS)
        return target.convert(target.bounds, to: port.scroll!.contentView).minY - offset
        #else
        return target.convert(target.bounds, to: port.scrollView!).minY - offset
        #endif
    }

    private func releasePicture() throws {
        session.loader.testRequest = nil
        session.loader.reconcile()
        waitFor("the picture and its layout") {
            let raster = self.session.loader.diagnostics
            return (try? self.node("picture").raster) != nil && (try? self.node("tail").raster) != nil
                && raster["pending"] as? UInt64 == 0 && raster["sessionRunning"] as? UInt64 == 0
                && raster["ready"] as? UInt64 == 0
                && self.session.loader.loadingOnScreen == 0 && !self.session.ownerInFlight
        }
        var idle = false
        session.whenIdle { idle = true }
        waitFor("the image layout's finalization") { idle }
        waitForMainQueue()
    }

    func testFragmentStaysAlignedUntilItsPicturesLand() throws {
        try fixture()
        let before = offset
        try releasePicture()
        XCTAssertGreaterThan(offset, before + 100, "the picture's natural height moves the target")
        XCTAssertEqual(gap("moves"), 0, accuracy: 1)
        XCTAssertNil(session.presenter.fragmentHeld, "finished pictures release the alignment")
    }

    func testFailedPicturesReleaseTheAlignment() throws {
        try fixture()
        try node("picture").loadImage("assets/missing.svg")
        try node("tail").loadImage("assets/missing.svg")
        waitFor("both image failures") { self.session.loader.testAnnounced.filter { $0.failure != nil }.count == 2 }
        waitForMainQueue()
        XCTAssertNil(session.presenter.fragmentHeld, "an error with no authored handler also ends the hold")
    }

    func testFragmentResumesAfterAnUnchangedFill() throws {
        try fixture()
        try releasePicture()
        let p = session.presenter
        p.scrollElementIntoView(["other", "start", "nearest", "instant"])
        let chosen = offset
        let visit = try XCTUnwrap(Int(try XCTUnwrap(node("port").props["navigationKey"])))
        session.holdFillForTests()
        p.scrollToFragment([visit, "moves", 2])
        waitForMainQueue("the fragment's retry while a fill is pending")
        XCTAssertNotNil(p.fragmentHeld)
        XCTAssertEqual(offset, chosen, accuracy: 1)
        let applied = session.appliedBatches
        session.publishFillForTests(try node("port").id, wireBatch([]), lease: session.runtime.completionLease)
        session.landFill()
        XCTAssertFalse(session.fillInFlight)
        XCTAssertEqual(session.appliedBatches, applied, "an unchanged fill skips the presenter apply pass")
        waitForMainQueue("the fill completion's queued work")
        XCTAssertEqual(gap("moves"), 0, accuracy: 1, "the fill completion resumes the fragment without another batch")
    }

    /// @ref LLP 1153 D5.1 — a page that arrives with no fragment starts each scroller in it over: at its start, at the
    /// offset its `scrollTop` gives, or, under `scroll-restoration="manual"`, where it was.
    func testAPageThatArrivesStartsItsScrollersOver() throws {
        try fixture()
        try releasePicture()
        XCTAssertTrue(session.navigate("/page/1"))
        waitFor("the page") { (try? self.node("inner")) != nil }
        let p = session.presenter, inner = try node("inner")
        let route = try XCTUnwrap(sequence(first: inner as NSObject?, next: { ($0 as? NodeView)?.superview })
            .compactMap { $0 as? NodeView }.first { $0.props["navigationKey"] != nil && $0.props["navigationBack"] == nil })
        let visit = try XCTUnwrap(Int(try XCTUnwrap(route.props["navigationKey"])))
        func at() -> CGFloat {
            #if os(macOS)
            return inner.scroll!.contentView.bounds.minY
            #else
            return inner.scrollView!.contentOffset.y
            #endif
        }
        func arrive(from y: CGFloat, activation: Int) {
            #if os(macOS)
            inner.scroll!.contentView.scroll(to: NSPoint(x: 0, y: y))
            inner.scroll!.reflectScrolledClipView(inner.scroll!.contentView)
            #else
            inner.scrollView!.setContentOffset(CGPoint(x: 0, y: y), animated: false)
            #endif
            XCTAssertEqual(at(), y, accuracy: 1)
            p.scrollToFragment([visit, "", activation])
            waitForMainQueue("the arrival")
        }
        arrive(from: 300, activation: 10)
        XCTAssertEqual(at(), 0, accuracy: 1, "with nothing written, its start")
        inner.props["scrollTop"] = "120"
        arrive(from: 300, activation: 11)
        XCTAssertEqual(at(), 120, accuracy: 1, "the offset its scrollTop gives")
        inner.props["scrollTop"] = nil
        inner.props["scrollRestoration"] = "manual"
        arrive(from: 300, activation: 12)
        XCTAssertEqual(at(), 300, accuracy: 1, "manual: where it was")
    }

    func testPersonCancelsThePictureHold() throws {
        try fixture()
        let p = session.presenter
        #if os(macOS)
        let port = try XCTUnwrap(node("port").scroll)
        port.contentView.scroll(to: CGPoint(x: 0, y: offset - 120))
        try node("port").liveScrollStarted(Notification(name: NSScrollView.willStartLiveScrollNotification, object: port))
        #else
        let port = try XCTUnwrap(node("port").scrollView)
        p.elementScrolls.userScrolled(port)
        port.setContentOffset(CGPoint(x: 0, y: port.contentOffset.y - 120), animated: false)
        #endif
        try releasePicture()
        XCTAssertGreaterThan(abs(gap("moves")), 100, "the person keeps the place they chose")
    }

    func testNavigationWithoutAFragmentCancelsThePictureHold() throws {
        try fixture()
        XCTAssertTrue(session.navigate("/item/7"))
        let chosen = offset
        try releasePicture()
        XCTAssertEqual(offset, chosen, accuracy: 1)
    }

    func testANewerFragmentReplacesThePictureHold() throws {
        try fixture()
        XCTAssertTrue(session.navigate("/item/7#other"))
        XCTAssertEqual(gap("other"), 0, accuracy: 1)
        try releasePicture()
        XCTAssertEqual(gap("other"), 0, accuracy: 1)
    }

    func testARebootStartsFragmentActivationsAgain() throws {
        try fixture()
        XCTAssertTrue(session.navigate("/item/7#other"))
        XCTAssertTrue(session.navigate("/item/7#moves"))
        let p = session.presenter
        XCTAssertGreaterThan(p.fragmentSeen, 1)
        let bytes = try Data(contentsOf: URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_FRAGMENT_PLAN"])))
        XCTAssertNil(session.boot(plan: bytes, size: p.viewport.frame.size).error)
        session.apply(session.runtime.dataReady())
        XCTAssertEqual(p.fragmentSeen, 1)
        waitFor("the reboot's fragment") { p.fragmentArm == nil && self.offset > 100 }
        try releasePicture()
        XCTAssertEqual(gap("moves"), 0, accuracy: 1)
    }

    func testAResetArmsTheNewRunnersActivationAtThePersonsScrollCount() throws {
        try fixture()
        let p = session.presenter, chosen = offset
        let visit = try XCTUnwrap(Int(try XCTUnwrap(node("port").props["navigationKey"])))
        p.resetFragments()
        p.armFragment(1)
        XCTAssertEqual(p.fragmentSeen, 1)
        XCTAssertEqual(p.fragmentArm?.activation, 1)
        p.personScrolls += 1
        p.scrollToFragment([visit, "other", 1])
        XCTAssertNil(p.fragmentArm)
        XCTAssertNil(p.fragmentHeld, "a scroll since the new runner's activation cancels it")
        XCTAssertEqual(offset, chosen, accuracy: 1)
    }

    func testAnActivationAlreadyTakenOrSupersededScrollsNothing() throws {
        try fixture()
        let p = session.presenter, held = try XCTUnwrap(p.fragmentHeld)
        let visit = try XCTUnwrap(Int(try XCTUnwrap(node("port").props["navigationKey"])))
        XCTAssertTrue(session.navigate("/item/7#other"))
        let current = try XCTUnwrap(p.fragmentHeld)
        XCTAssertFalse(current === held)
        XCTAssertGreaterThan(p.fragmentSeen, 1, "an older activation to replay")
        for activation in [p.fragmentSeen, p.fragmentSeen - 1] {
            p.scrollToFragment([visit, "moves", activation])
            XCTAssertEqual(gap("other"), 0, accuracy: 1, "activation \(activation): still at #other")
            XCTAssertTrue(p.fragmentHeld === current, "activation \(activation): the current hold stays")
        }
    }

    func testAuthoredScrollCancelsThePictureHold() throws {
        try fixture()
        let p = session.presenter
        p.scrollElementIntoView(["other", "start", "nearest", "instant"])
        let chosen = offset
        try releasePicture()
        XCTAssertEqual(offset, chosen, accuracy: 1)
    }

    func testAuthoredOffsetCancelsThePictureHold() throws {
        try fixture()
        session.presenter.apply(wireBatch([["op": "props", "id": try node("port").id, "set": ["scrollTop": "0"]]]))
        XCTAssertEqual(offset, 0, accuracy: 1)
        try releasePicture()
        XCTAssertEqual(offset, 0, accuracy: 1)
    }

    #if os(macOS)
    private func pageScrollCancelsThePictureHold(wheel: Bool) throws {
        try fixture()
        let p = session.presenter, page = p.viewport
        page.documentView?.setFrameSize(CGSize(width: 320, height: 1600))
        page.contentView.scroll(to: CGPoint(x: 0, y: 300))
        if wheel {
            let cg = try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1,
                                          wheel1: 80, wheel2: 0, wheel3: 0))
            page.scrollWheel(with: try XCTUnwrap(NSEvent(cgEvent: cg)))
        } else {
            NotificationCenter.default.post(name: NSScrollView.willStartLiveScrollNotification, object: page)
            page.contentView.scroll(to: CGPoint(x: 0, y: 200))
        }
        p.flushFragment()
        XCTAssertNil(p.fragmentHeld, "taking the page scroller cancels the fragment")
        try releasePicture()
        XCTAssertGreaterThan(abs(gap("moves")), 100, "the picture cannot pull the page back to the fragment")
    }

    func testPageWheelCancelsThePictureHold() throws {
        try pageScrollCancelsThePictureHold(wheel: true)
    }

    func testPageLiveScrollCancelsThePictureHold() throws {
        try pageScrollCancelsThePictureHold(wheel: false)
    }

    private func tab(back: Bool = false) -> Bool {
        let key = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: back ? .shift : [], timestamp: 0,
                                   windowNumber: window.windowNumber, context: nil, characters: "\t",
                                   charactersIgnoringModifiers: "\t", isARepeat: false, keyCode: 48)!
        return session.presenter.routeKey(key, focused: true, in: window)
    }

    func testTabBeginsAtTheFragmentTarget() throws {
        try fixture()
        let p = session.presenter
        XCTAssertTrue(tab())
        XCTAssertEqual(p.focusedNode?.props["id"], "after")
        XCTAssertTrue(session.navigate("/item/7#moves"))
        XCTAssertTrue(tab(back: true))
        XCTAssertEqual(p.focusedNode?.props["id"], "before")
    }

    func testAFragmentLeavesFocusOutsideItsSessionAlone() throws {
        outside = NSTextField(frame: CGRect(x: 0, y: 0, width: 100, height: 24))
        try fixture()
        XCTAssertTrue(window.makeFirstResponder(outside))
        let editor = try XCTUnwrap(outside?.currentEditor())
        XCTAssertTrue(session.navigate("/item/7#moves"))
        waitForMainQueue()
        XCTAssertTrue(window.firstResponder === editor, "the other owner's editing goes on")
    }

    func testANavigationFromABlurHandlerKeepsItsTabStart() throws {
        try fixture()
        let p = session.presenter
        let leaver = try node("leaver")
        XCTAssertTrue(window.makeFirstResponder(p.keyView(of: leaver)))
        XCTAssertTrue(p.focusedNode === leaver)
        XCTAssertTrue(session.navigate("/item/7#moves"))
        waitForMainQueue()
        XCTAssertEqual(gap("other"), 0, accuracy: 1, "the blur's navigation supersedes")
        XCTAssertTrue(tab())
        XCTAssertEqual(p.focusedNode?.props["id"], "before", "Tab goes on from the superseding fragment")
    }

    func testKeyboardScrollingCancelsThePictureHold() throws {
        try fixture()
        XCTAssertTrue(session.presenter.keyScroll("moveToBeginningOfDocument:", from: try node("moves")))
        XCTAssertEqual(offset, 0, accuracy: 1)
        try releasePicture()
        XCTAssertEqual(offset, 0, accuracy: 1)
    }
    #else
    func testSupersedingNavigationDropsThePreviousFragmentsQueuedScroll() throws {
        try fixture()
        let p = session.presenter
        p.elementScrolls.hold(try node("moves"), "moves", ["moves", "start"])
        XCTAssertTrue(session.navigate("/item/7#other"))
        XCTAssertFalse(p.elementScrolls.names.contains("moves"))
        p.elementScrolls.hold(try node("other"), "other", ["other", "start"])
        XCTAssertTrue(session.navigate("/"))
        XCTAssertNil(p.fragmentHeld)
        XCTAssertTrue(p.elementScrolls.names.isEmpty)
    }

    func testFragmentResumesWhenItsTargetMountsAfterTheQueuedRetry() throws {
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 320, height: 400)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationKey": "7"], "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["id": "moves"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 320, "h": 400],
            ["op": "frame", "id": 2, "x": 0, "y": 600, "w": 100, "h": 40],
            ["op": "frame", "id": 3, "x": 0, "y": 1000, "w": 100, "h": 400],
            ["op": "content", "id": 1, "w": 320, "h": 1400],
        ]))
        p.scrollToFragment([7, "moves", 1])
        waitForMainQueue("the unmounted fragment's retry")
        XCTAssertTrue(p.elementScrolls.names.isEmpty)
        XCTAssertNotNil(p.fragmentHeld)
        let scroll = try XCTUnwrap(p.views[1]?.scrollView)
        XCTAssertEqual(scroll.contentSize.height, 1400, accuracy: 1)
        XCTAssertEqual(scroll.contentOffset.y, 0, accuracy: 1)
        window = UIWindow(frame: p.viewport.frame)
        window.addSubview(p.viewport)
        XCTAssertEqual(scroll.contentOffset.y, 600, accuracy: 1, "mounting resumes the fragment without another batch")
        withExtendedLifetime(p) {}
    }

    func testAStatusBarTapCancelsThePictureHold() throws {
        try fixture()
        let port = try XCTUnwrap(node("port").scrollView)
        XCTAssertTrue(try node("port").scrollViewShouldScrollToTop(port))
        port.setContentOffset(CGPoint(x: 0, y: -port.adjustedContentInset.top), animated: false)
        let top = offset
        try releasePicture()
        XCTAssertEqual(offset, top, accuracy: 1, "the tap's scroll to the top stands")
    }

    /// A route projected from a navigation root that scrolls keeps the root's
    /// scrolling in its page viewport (`RouteController.fitContentViewport`).
    func testAFragmentScrollsThePageProjectedFromANavigationRoot() throws {
        session = ExactApp.shared.makeSession(label: "fragment-navigation-root")
        // The batches below stand in for the runner's: no plan boots over them.
        XCTAssertNotNil(session.boot(plan: Data(), size: CGSize(width: 200, height: 400)).error)
        let p = session.presenter, host = UIViewController(), view = ExactView(session: session)
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 400))
        window.rootViewController = host
        window.isHidden = false
        host.view.addSubview(view)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        session.loader.setPaused(true)
        p.apply(wireBatch([
            ["op": "create", "id": 9, "kind": "view", "props": ["navigationKey": "7", "navigationBack": "back"], "style": ["overflow_y": "auto", "overflow_x": "hidden"]],
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationKey": "7"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["imageSource": "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGMIqFjQAAAEbQHpbOjxOAAAAABJRU5ErkJggg=="]],
            ["op": "create", "id": 3, "kind": "view", "props": ["id": "moves"]],
            ["op": "create", "id": 4, "kind": "view", "props": ["id": "east"]],
            ["op": "children", "id": 1, "ids": [2, 3, 4]],
            ["op": "children", "id": 9, "ids": [1]],
            ["op": "roots", "ids": [9]],
            ["op": "frame", "id": 9, "x": 0, "y": 0, "w": 200, "h": 400],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 800, "h": 1600],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 100, "h": 10],
            ["op": "frame", "id": 3, "x": 0, "y": 700, "w": 100, "h": 50],
            ["op": "frame", "id": 4, "x": 600, "y": 1000, "w": 100, "h": 50],
            ["op": "content", "id": 9, "w": 200, "h": 1600],
            ["op": "content", "id": 1, "w": 800, "h": 1600],
        ]))
        window.layoutIfNeeded()
        p.navigationHost.sync(wireBatch([]))
        let route = try XCTUnwrap(p.navigationHost.activeRoute)
        let target = try XCTUnwrap(p.views[3])
        XCTAssertEqual(p.keyboardPolicy, "resizes-content")
        let scroll = try XCTUnwrap(route.contentViewport, "the projected route keeps the root's scrolling")
        XCTAssertFalse(scroll.scrollsX)
        XCTAssertTrue(scroll.scrollsY)
        XCTAssertEqual(scroll.contentSize.width, 800, accuracy: 0.5, "hidden overflow still scrolls programmatically")
        scroll.layoutIfNeeded()
        XCTAssertFalse(scroll.showsHorizontalScrollIndicator, "nor does it show the person a horizontal range")
        p.apply(wireBatch([["op": "style", "id": 9, "style": ["overflow_x": "auto", "overflow_y": "hidden"]]]))
        XCTAssertTrue(scroll.scrollsX)
        XCTAssertFalse(scroll.scrollsY)
        XCTAssertEqual(scroll.contentSize.height, 1600, accuracy: 0.5)
        XCTAssertFalse(route.scrollViewShouldScrollToTop(scroll))
        XCTAssertTrue(p.navigationHost.contentScrollView(of: route) === scroll)
        p.navigationHost.scrollsToTopAnimated = false
        scroll.contentOffset.y = 200
        p.navigationHost.scrollToTop(route)
        XCTAssertEqual(scroll.contentOffset.y, 200, accuracy: 0.5, "a tab re-tap leaves hidden y alone")
        p.apply(wireBatch([["op": "style", "id": 9, "style": ["overflow_x": "hidden", "overflow_y": "auto"]]]))

        // CSS `overflow: hidden` permits a programmatic scroll on that axis.
        p.armFragment(1)
        p.scrollToFragment([7, "east", 1])
        let east = try XCTUnwrap(p.views[4]).convert(try XCTUnwrap(p.views[4]).bounds, to: scroll)
        XCTAssertTrue(scroll.bounds.contains(east), "the fragment reveals a target past the hidden axis: \(east) in \(scroll.bounds)")
        let velocity = CGPoint(x: -2, y: -1)
        XCTAssertFalse(scroll.admitsPan(velocity: velocity, translation: .zero, start: scroll.bounds.origin))
        // A lift leaves UIKit's rest as UIKit proposed it, sideways too: `bounds` keeps the hidden axis through the
        // coast. In a debug build the route hears it, to check the page's range.
        #if DEBUG
        XCTAssertTrue(scroll.delegate?.responds(to: #selector(UIScrollViewDelegate.scrollViewWillEndDragging(_:withVelocity:targetContentOffset:))) == true)
        #endif
        let proposed = CGPoint(x: scroll.contentOffset.x - 300, y: scroll.contentOffset.y - 200)
        var rest = proposed
        scroll.delegate?.scrollViewWillEndDragging?(scroll, withVelocity: velocity, targetContentOffset: &rest)
        XCTAssertEqual(rest, proposed)

        // The route's content root clears the chrome over the page's top, which the kernel says (`ownerCleared`, LLP 1123
        // D3) and the page aligns its targets below
        route.additionalSafeAreaInsets.top = 24
        route.view.layoutIfNeeded()
        let clearance: CGFloat = 24
        p.apply(wireBatch([["op": "ownerCleared", "id": Int(route.node.id), "cleared": [clearance, 0.0, 0.0, 0.0]]]))
        p.armFragment(2)
        p.scrollToFragment([7, "moves", 2])
        XCTAssertEqual(scroll.contentOffset.y, 700 - clearance, accuracy: 0.5)
        XCTAssertTrue(session.loader.loading(inside: route.node))
        XCTAssertEqual(target.convert(target.bounds, to: scroll).minY, scroll.bounds.minY + clearance, accuracy: 0.5)
        p.apply(wireBatch([
            ["op": "style", "id": 3, "style": ["margin_top": 900]],
            ["op": "frame", "id": 3, "x": 0, "y": 900, "w": 100, "h": 50],
        ]))
        XCTAssertTrue(route.contentViewport === scroll)
        XCTAssertEqual(scroll.contentOffset.y, 900 - clearance, accuracy: 0.5, "the page holds alignment while its picture loads")
        XCTAssertTrue(route.scrollViewShouldScrollToTop(scroll))
        scroll.setContentOffset(.zero, animated: false)
        p.flushFragment()
        XCTAssertEqual(scroll.contentOffset.y, 0, accuracy: 0.5, "the page's status-bar scroll ends alignment")
    }
    #endif

    /// @ref LLP 1153 D5.1 — a horizontal list with `scroll-start="end"` scrolls to its inline end (LTR right, RTL left)
    /// when its route arrives without a fragment.
    func testAHorizontalEndListStartsAtItsEndOnArrival() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let session = ExactApp.shared.makeSession(label: "fragment-horizontal-end")
        self.session = session
        let p = session.presenter
        p.viewport.frame = CGRect(x: 0, y: 0, width: 320, height: 240)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationKey": "5"], "style": ["display": "flex", "flex_direction": "column"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["scrollStart": "end"],
             "style": ["display": "flex", "flex_direction": "row", "overflow_x": "auto", "overflow_y": "hidden"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["scrollStart": "end"],
             "style": ["display": "flex", "flex_direction": "row", "direction": "rtl", "overflow_x": "auto", "overflow_y": "hidden"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 240.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 320.0, "h": 100.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 100.0, "w": 320.0, "h": 100.0],
            ["op": "content", "id": 2, "x": 0.0, "y": 0.0, "w": 1200.0, "h": 100.0],
            ["op": "content", "id": 3, "x": -880.0, "y": 0.0, "w": 1200.0, "h": 100.0],
        ]))
        let ltr = try XCTUnwrap(p.views[2]), rtl = try XCTUnwrap(p.views[3])
        #if os(macOS)
        let ltrSv = try XCTUnwrap(ltr.scroll), rtlSv = try XCTUnwrap(rtl.scroll)
        ltrSv.contentView.scroll(to: NSPoint(x: 200, y: 0)); ltrSv.reflectScrolledClipView(ltrSv.contentView)
        rtlSv.contentView.scroll(to: NSPoint(x: 500, y: 0)); rtlSv.reflectScrolledClipView(rtlSv.contentView)
        #else
        let ltrSv = try XCTUnwrap(ltr.scrollView), rtlSv = try XCTUnwrap(rtl.scrollView)
        ltrSv.setContentOffset(CGPoint(x: 200, y: 0), animated: false)
        rtlSv.setContentOffset(CGPoint(x: 500, y: 0), animated: false)
        #endif

        p.armFragment(1)
        p.scrollToFragment([5, "", 1])
        waitForMainQueue("horizontal arrival")

        #if os(macOS)
        XCTAssertEqual(ltrSv.contentView.bounds.minX, ltrSv.scrollRange.maxX, accuracy: 1, "LTR row list arrives at its right end")
        XCTAssertEqual(rtlSv.contentView.bounds.minX, rtlSv.scrollRange.minX, accuracy: 1, "RTL row list arrives at its left end")
        #else
        XCTAssertEqual(ltrSv.contentOffset.x, ltrSv.contentSize.width - ltrSv.bounds.width, accuracy: 1, "LTR row list arrives at its right end")
        XCTAssertEqual(rtlSv.contentOffset.x, -rtlSv.adjustedContentInset.left, accuracy: 1, "RTL row list arrives at its left end")
        #endif
    }
}
