#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

/// A scroller's keyboard dismiss padding (LLP 1123 D7): the window's one padding, which the newest interactive drag
/// holds until it ends, and a real drag that starts the keyboard following that far above it.
final class KeyboardDismissIOSTests: XCTestCase {
    func testTheWindowsPaddingIsTheNewestDragsUntilNoneHoldsIt() {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
        window.isHidden = false
        defer { window.isHidden = true }
        let sampler = KeyboardSampleIOS.install(in: window)
        let a = UIScrollView(), b = UIScrollView(), leaving = UIScrollView()
        // Scrollers whose drags the keys follow, as only those hold the padding
        for scroll in [a, b, leaving] {
            scroll.keyboardDismissMode = .interactive
            window.addSubview(scroll)
        }
        sampler.hold(150, for: a)
        XCTAssertEqual(sampler.dismissPadding, 150)
        sampler.hold(60, for: b)
        XCTAssertEqual(sampler.dismissPadding, 60, "the newest drag's")
        sampler.hold(140, for: a)
        XCTAssertEqual(sampler.dismissPadding, 60, "a drag that holds it again keeps its place")
        sampler.release(b)
        XCTAssertEqual(sampler.dismissPadding, 140)
        sampler.hold(90, for: leaving)
        leaving.removeFromSuperview()
        sampler.hold(140, for: a)
        XCTAssertEqual(sampler.dismissPadding, 140, "a drag out of the window holds nothing")
        sampler.release(a)
        XCTAssertEqual(sampler.dismissPadding, 0, "none holds it")
    }

    /// A pan under way on a bound scroller before its window has a sampler joins the window's pans as the sampler is
    /// made, so the keys' following counts it at once rather than at the finger's next move.
    func testAPanUnderWayJoinsItsWindowsNewSampler() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the keyboard's guide lives in a scene's window") }
        let window = UIWindow(windowScene: scene)
        window.frame = scene.coordinateSpace.bounds
        window.rootViewController = UIViewController()
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        let scroll = Dragging(frame: window.bounds)
        window.rootViewController?.view.addSubview(scroll)
        let drag = KeyboardDrag.bind(scroll, to: nil)
        scroll.keyboardDismissMode = .interactive
        drag.track(.began)
        XCTAssertNil(KeyboardSampleIOS.existing(in: window), "no sampler yet: nothing to join")
        let sampler = KeyboardSampleIOS.install(in: window)
        XCTAssertTrue(sampler.holdsNow() && sampler.followsFinger, "the pan under way joined the new sampler")
        drag.track(.ended)
        XCTAssertFalse(sampler.holdsNow())
    }

    /// A reveal owed while its session's view is out of any window waits for the window it enters, and runs on the next
    /// turn there when that window has no sampler, as no pan can hold it.
    func testARevealOwedOutOfAWindowRunsInTheWindowItEnters() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the reveal waits on a scene's window") }
        let session = ExactApp.shared.makeSession(label: "keyboard-reveal-moved")
        let view = ExactView(session: session), window = UIWindow(windowScene: scene), host = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        defer { view.removeFromSuperview(); window.isHidden = true; session.destroy() }
        let p = session.presenter
        p.revealOwed = true
        p.payOwedReveal()
        XCTAssertTrue(p.revealOwed, "out of any window: the reveal waits")
        XCTAssertNil(KeyboardSampleIOS.existing(in: window), "no sampler, so no pan to hold the reveal")
        host.view.addSubview(view)
        XCTAssertTrue(p.revealOwed, "the window it enters runs it on the next turn")
        waitFor("the reveal runs", cap: 3) { !p.revealOwed }
    }

    /// One outer scroller scrolls for a node at a time (`NodeView.pageScroller`): a new one retires the one before, which
    /// takes UIKit's `.none` and no longer follows the node's commits.
    func testANodesNewOuterScrollerRetiresTheOneBefore() throws {
        let session = ExactApp.shared.makeSession(label: "keyboard-outer-scrollers")
        defer { session.destroy() }
        let p = session.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "props": ["keyboardDismissMode": "interactive"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
        ]))
        let node = try XCTUnwrap(p.views[2]), first = UIScrollView(), second = UIScrollView()
        KeyboardDrag.bind(first, to: node)
        XCTAssertEqual(first.keyboardDismissMode, .interactive, "the node's mode")
        KeyboardDrag.bind(second, to: node)
        XCTAssertTrue(node.pageScroller === second, "the new scroller scrolls for the node")
        XCTAssertEqual(first.keyboardDismissMode, UIScrollView.KeyboardDismissMode.none, "the one before is retired: UIKit's")
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["keyboardDismissMode": "on-drag"], "clear": []]]))
        XCTAssertEqual(second.keyboardDismissMode, .onDrag, "a commit reaches the new one")
        XCTAssertEqual(first.keyboardDismissMode, UIScrollView.KeyboardDismissMode.none, "and not the retired one")
    }

    /// A reset unbinds the page's scroller from its document under a resting finger, outside any batch: the window lets
    /// go of the document's padding at once.
    func testAResetUnderAFingerLetsGoOfThePagesPadding() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the keyboard's guide lives in a scene's window") }
        let session = ExactApp.shared.makeSession(label: "keyboard-reset-under-a-finger")
        let window = UIWindow(windowScene: scene), host = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        defer { window.isHidden = true; session.destroy() }
        let p = session.presenter
        p.viewport.frame = host.view.bounds
        host.view.addSubview(p.viewport)
        let sampler = KeyboardSampleIOS.install(in: window)
        p.apply(wireBatch([["op": "create", "id": 1, "kind": "view", "props": ["keyboardDismissMode": "interactive"], "style": ["keyboard_dismiss_padding": 120.0]],
                           ["op": "roots", "ids": [1]]]))
        let drag = try XCTUnwrap(KeyboardDrag.bound(to: p.viewport))
        drag.track(.began)
        XCTAssertEqual(sampler.dismissPadding, 120, "the page's drag holds its document's padding")
        p.reset()
        XCTAssertEqual(p.viewport.keyboardDismissMode, UIScrollView.KeyboardDismissMode.none, "no document: UIKit's")
        XCTAssertEqual(sampler.dismissPadding, 0, "the window lets go of the padding at once")
        drag.track(.ended)
        XCTAssertFalse(sampler.holdsNow())
    }

    /// A mode committed while a finger rests on the scroller is settled with that commit, with no pan callback: the
    /// drag gives the window's padding up as its node's mode stops being interactive, and takes it back in its place
    /// as the mode returns (LLP 1115.000 D9.1, LLP 1123 D7).
    func testAModeCommittedUnderAFingerSettlesTheWindowsPaddingAtOnce() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the keyboard's guide lives in a scene's window") }
        let session = ExactApp.shared.makeSession(label: "keyboard-dismiss-mode-under-a-finger")
        let window = UIWindow(windowScene: scene), host = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        defer { window.isHidden = true; session.destroy() }
        let p = session.presenter, size = host.view.bounds.size
        p.viewport.frame = host.view.bounds
        host.view.addSubview(p.viewport)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "props": ["keyboardDismissMode": "interactive"], "style": ["overflow_y": "scroll", "keyboard_dismiss_padding": 150.0]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": size.width, "h": size.height],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": size.width, "h": size.height],
            ["op": "content", "id": 2, "w": size.width, "h": 4000.0],
        ]))
        let node = try XCTUnwrap(p.views[2]), scroll = try XCTUnwrap(node.scroll)
        let sampler = KeyboardSampleIOS.install(in: window)
        let drag = KeyboardDrag.bind(scroll, to: node)
        drag.track(.began)
        XCTAssertEqual(sampler.dismissPadding, 150, "the drag holds its node's padding")
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["keyboardDismissMode": "on-drag"], "clear": []]]))
        XCTAssertEqual(scroll.keyboardDismissMode, .onDrag)
        XCTAssertEqual(sampler.dismissPadding, 0, "a mode the keys do not follow lets the padding go with its commit")
        XCTAssertTrue(sampler.holdsNow(), "the drag keeps its place among the window's")
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["keyboardDismissMode": "interactive-with-accessory"], "clear": []]]))
        XCTAssertEqual(sampler.dismissPadding, 150, "and takes it back as the mode returns")
        // A padding committed under the finger settles with its batch, alone or with the mode it comes with
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["overflow_y": "scroll", "keyboard_dismiss_padding": 60.0]]]))
        XCTAssertEqual(sampler.dismissPadding, 60, "a new padding under the finger")
        p.apply(wireBatch([["op": "props", "id": 2, "set": [:], "clear": ["keyboardDismissMode"]]]))
        XCTAssertEqual(scroll.keyboardDismissMode, UIScrollView.KeyboardDismissMode.none, "cleared: UIKit's")
        XCTAssertEqual(sampler.dismissPadding, 0, "cleared under the finger")
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["keyboardDismissMode": "interactive"], "clear": []],
                           ["op": "style", "id": 2, "style": ["overflow_y": "scroll", "keyboard_dismiss_padding": 90.0]]]))
        XCTAssertEqual(sampler.dismissPadding, 90, "a mode and a padding in one batch: the new padding")
        // The scroller removed mid-drag: its window lets go of it, and a reveal the drag held is paid, though the node
        // has left the presenter
        p.holdReveal()
        p.apply(wireBatch([["op": "children", "id": 1, "ids": []], ["op": "destroy", "id": 2]]))
        XCTAssertEqual(sampler.dismissPadding, 0, "the batch that took the scroller out of the window lets go of its padding")
        XCTAssertTrue(p.revealOwed, "the reveal waits for the main queue's next turn")
        drag.track(.cancelled)
        XCTAssertFalse(sampler.holdsNow(), "the drag lets go of the padding")
        XCTAssertFalse(p.interactiveKeyboardDrag, "no drag the keys follow is under way")
        waitFor("the reveal the drag held is paid", cap: 3) { !p.revealOwed }
    }

    private final class Tops: NSObject {
        var lowest: CGFloat = 0
        let read: () -> CGFloat?
        private var link: CADisplayLink?
        init(_ read: @escaping () -> CGFloat?) { self.read = read }
        func start(at top: CGFloat) {
            lowest = top
            link = CADisplayLink(target: self, selector: #selector(tick))
            link?.add(to: .main, forMode: .common)
        }
        func stop() { link?.invalidate(); link = nil }
        @objc private func tick() { if let top = read() { lowest = max(lowest, top) } }
    }

    func testAScrollersPaddingStartsTheKeyboardFollowingThatFarAboveIt() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a real drag reaches UIKit") }
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "the keyboard follows a real drag of the scroller")
        }
        let touch = try TouchRunner(self)
        let session = ExactApp.shared.makeSession(label: "keyboard-dismiss-padding")
        let window = UIWindow(windowScene: scene), host = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        defer { touch.connection.cancel(); window.endEditing(true); window.isHidden = true; session.destroy() }
        let p = session.presenter, size = host.view.bounds.size
        p.viewport.frame = host.view.bounds
        host.view.addSubview(p.viewport)
        func scroller(_ padding: Double) -> [String: Any] { ["overflow_y": "scroll", "keyboard_dismiss_padding": padding] }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "props": ["keyboardDismissMode": "interactive"], "style": scroller(150)],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": size.width, "h": size.height],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": size.width, "h": size.height],
            ["op": "content", "id": 2, "w": size.width, "h": 4000.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": size.width, "h": 4000.0],
        ]))
        let scroll = try XCTUnwrap(p.views[2]?.scroll)
        XCTAssertEqual(scroll.keyboardDismissMode, .interactive)
        let field = UITextField(frame: CGRect(x: 20, y: 120, width: 240, height: 44))
        try XCTUnwrap(p.views[3]).addSubview(field)
        let sampler = KeyboardSampleIOS.install(in: window)
        let tops = Tops { sampler.sample?.frame.minY }
        touch.waitForWindow(window)
        // How far the keyboard's top goes down while a finger drags the scroller from 260 points above it to 30
        // above it and holds there, never reaching it
        func followed() throws -> CGFloat {
            scroll.setContentOffset(.zero, animated: false)
            if !field.isFirstResponder { field.becomeFirstResponder() }
            waitFor("the keyboard is up", cap: 15) { sampler.sample.map { $0.frame.maxY >= window.bounds.maxY - 0.5 } ?? false }
            waitForRunLoop(seconds: 1)
            let top = try XCTUnwrap(sampler.sample).frame.minY, x = window.bounds.midX
            var request = try TouchRunner.aim(CGPoint(x: x, y: top - 260), in: window)
            let end = try TouchRunner.aim(CGPoint(x: x, y: top - 30), in: window)
            request.merge(["op": "drag", "to": end["point"]!, "screenTo": end["screen"]!,
                           "velocity": 150, "press": 0.05, "hold": 0.6]) { _, new in new }
            tops.start(at: top)
            XCTAssertEqual(try touch.ask(request)["done"] as? Bool, true)
            tops.stop()
            waitFor("the drag's end lets the padding go", cap: 5) { sampler.dismissPadding == 0 }
            return tops.lowest - top
        }
        XCTAssertGreaterThan(try followed(), 100, "150 points of padding: the keyboard follows a finger 30 points above it")
        p.apply(wireBatch([["op": "style", "id": 2, "style": scroller(0)]]))
        XCTAssertEqual(try followed(), 0, accuracy: 0.5, "with none it waits for the finger")
    }

    /// A route bar's search field is part of the keys for their dismissal
    /// only where UIKit carries it onto them, with the keys up: an integrated
    /// search, out of every navigation bar and resting on the keys while it
    /// edits (the toolbar's on an iPhone); a stacked one, which the bar keeps
    /// at the top, is not, nor an integrated one kept out of the toolbar,
    /// which UIKit integrates into the navigation bar at the top.
    func testABarSearchFieldIsTheKeysOnlyWhereUIKitCarriesItOntoThem() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit places a search field only in a scene") }
        guard #available(iOS 26.0, *) else { throw XCTSkip("integrated search is iOS 26's") }
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "a real tap gives a search field the keys where focusing it in code does not keep them")
        }
        let touch = try TouchRunner(self)
        defer { touch.connection.cancel() }
        let cases: [(placement: UINavigationItem.SearchBarPlacement, toolbar: Bool, carried: Bool)] = [(.integrated, true, true), (.stacked, false, false), (.integrated, false, false)]
        for (placement, toolbar, expected) in cases {
            let window = UIWindow(windowScene: scene)
            window.frame = scene.coordinateSpace.bounds
            let list = UITableViewController(style: .plain)
            let search = UISearchController(searchResultsController: nil)
            list.navigationItem.searchController = search
            list.navigationItem.preferredSearchBarPlacement = placement
            list.navigationItem.searchBarPlacementAllowsToolbarIntegration = toolbar
            let nav = UINavigationController(rootViewController: list)
            nav.isToolbarHidden = !toolbar
            window.rootViewController = nav
            window.makeKeyAndVisible()
            defer { window.endEditing(true); window.isHidden = true }
            let sampler = KeyboardSampleIOS.install(in: window)
            waitFor("the list shows", cap: 5) { list.viewIfLoaded?.window != nil }
            touch.waitForWindow(window)
            let field = try focusSearch(of: list, within: nav.view, in: window, sampler: sampler, touch: touch)
            let keys = try XCTUnwrap(sampler.sample).frame
            let carried = KeyboardDrag.carriedOnKeys(field, item: list.navigationItem, keys: keys, in: window)
            let shown = "realized \(list.navigationItem.searchBarPlacement.rawValue), in a navigation bar \(sequence(first: field as UIView, next: { $0.superview }).contains { $0 is UINavigationBar }), field \(field.convert(field.bounds, to: window)), keys \(keys)"
            XCTAssertEqual(carried, expected, "\(placement.rawValue), toolbar integration \(toolbar): \(shown)")
            // Each guard alone, against keys made to meet the others: right under the field and across it
            let fieldFrame = field.convert(field.bounds, to: window)
            let under = CGRect(x: fieldFrame.minX, y: fieldFrame.maxY, width: fieldFrame.width, height: 300)
            if expected {
                let aside = under.offsetBy(dx: window.bounds.width, dy: 0)
                XCTAssertFalse(KeyboardDrag.carriedOnKeys(field, item: list.navigationItem, keys: aside, in: window), "keys beside the field do not hold it: \(shown)")
                XCTAssertTrue(KeyboardDrag.carriedOnKeys(field, item: list.navigationItem, keys: under, in: window), "keys right under it do: \(shown)")
            } else if placement == .integrated {
                XCTAssertTrue(list.navigationItem.searchBarPlacement == .integrated || list.navigationItem.searchBarPlacement == .integratedButton
                              || list.navigationItem.searchBarPlacement == .integratedCentered, "integrated, kept out of the toolbar: \(shown)")
                XCTAssertTrue(sequence(first: field as UIView, next: { $0.superview }).contains { $0 is UINavigationBar }, "in the navigation bar at the top: \(shown)")
                XCTAssertFalse(KeyboardDrag.carriedOnKeys(field, item: list.navigationItem, keys: under, in: window), "a field in a navigation bar is not the keys', even with keys right under it: \(shown)")
            }
        }
    }

    /// The window's padding is its newest drag's whose scroller the keys still follow, each drag driven through its
    /// pan's states: a drag whose dismissal changes and comes back keeps its place, the bar's field the keys carried
    /// counts for a drag outside it and not for one whose scroller holds it, none leaves 0, and the field is forgotten
    /// once it stops editing.
    func testTheWindowsPaddingAndCarriedFieldFollowTheirHolders() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the keyboard's guide lives in a scene's window") }
        let window = UIWindow(windowScene: scene)
        window.frame = scene.coordinateSpace.bounds
        window.rootViewController = UIViewController()
        window.makeKeyAndVisible()
        defer { window.endEditing(true); window.isHidden = true }
        let sampler = KeyboardSampleIOS.install(in: window)
        let older = UIScrollView(frame: window.bounds), newer = UIScrollView(frame: window.bounds)
        // Bound to no node, so the modes written below stand as a node's commits would
        let olderDrag = KeyboardDrag.bind(older, to: nil), newerDrag = KeyboardDrag.bind(newer, to: nil)
        for scroll in [older, newer] {
            scroll.keyboardDismissMode = .interactive
            window.rootViewController?.view.addSubview(scroll)
        }
        let item = UINavigationItem()
        item.searchController = UISearchController(searchResultsController: nil)
        let owner = SearchOwner(item), field = UITextField(frame: CGRect(x: 0, y: 100, width: 200, height: 36))
        field.delegate = owner
        older.addSubview(field)
        XCTAssertTrue(field.becomeFirstResponder())
        olderDrag.track(.began)
        newerDrag.track(.began)
        sampler.carried = KeyboardDrag.Carried(field: field, offset: 50)
        sampler.settle()
        XCTAssertEqual(sampler.dismissPadding, 50, "the newest drag's, the carried field's top outside its scroller")
        older.keyboardDismissMode = .none
        sampler.settle()
        older.keyboardDismissMode = .interactive
        sampler.settle()
        XCTAssertEqual(sampler.dismissPadding, 50, "a drag whose dismissal changed and came back keeps its place")
        newer.keyboardDismissMode = .onDrag
        sampler.settle()
        XCTAssertEqual(sampler.dismissPadding, 0, "the drag before, whose scroller holds the field, takes only its own padding")
        older.keyboardDismissMode = .none
        sampler.settle()
        XCTAssertEqual(sampler.dismissPadding, 0, "none whose drags the keys follow")
        XCTAssertNotNil(sampler.carried, "kept while the drags hold the padding")
        XCTAssertTrue(field.resignFirstResponder())
        waitFor("the carried field is forgotten as it stops editing", cap: 2) { sampler.carried == nil }
        olderDrag.track(.ended)
        newerDrag.track(.ended)
        XCTAssertFalse(sampler.holdsNow())
        withExtendedLifetime(owner) {}
    }

    private final class SearchOwner: NSObject, UITextFieldDelegate, BarSearchOwner {
        let searchItem: UINavigationItem?
        init(_ item: UINavigationItem) { searchItem = item }
    }

    /// A real drag of a route's scroller under its bar's search field that
    /// UIKit carried onto the keys (LLP 1123 D7, `bar-field-drag.contract`):
    /// with no padding of its own the window holds the field's top, and the
    /// keys follow a finger that crosses it though it never reaches them; with
    /// a larger padding of its own the window holds that.
    func testTheKeysFollowADragFromTheTopOfABarFieldTheyCarry() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a real drag reaches UIKit") }
        guard #available(iOS 26.0, *) else { throw XCTSkip("integrated search is iOS 26's") }
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "the keys follow a real drag of the scroller")
        }
        let (session, window, sampler, touch) = try booted("BAR_FIELD_DRAG", in: scene)
        let p = session.presenter, route = try barSearch(p), item = route.navigationItem
        // The field that edits, which the search bar may replace as its search opens (`focus`)
        var field: UITextField = try XCTUnwrap(item.searchController).searchBar.searchTextField
        let list = try scroller(p, "list")
        XCTAssertEqual(list.keyboardDismissMode, .interactive)
        var held: CGFloat = 0, lowestKeys: CGFloat = 0, fieldThen: CGFloat = 0
        // The keys' top, the padding held, and the field's top on the last frame the keys were at their lowest, as the
        // finger holds still
        let tops = Tops {
            held = max(held, sampler.dismissPadding)
            guard let top = sampler.sample?.frame.minY else { return nil }
            if top >= lowestKeys { (lowestKeys, fieldThen) = (top, field.convert(field.bounds, to: window).minY) }
            return top
        }
        // How far the keys' top goes down, and the padding the window held, while a finger drags the scroller from
        // 200 points above the field to 2 points above its bottom, which is above the keys
        func dragged() throws -> (followed: CGFloat, held: CGFloat, offset: CGFloat, crossed: CGFloat, fieldFollowed: CGFloat) {
            list.setContentOffset(CGPoint(x: 0, y: -list.adjustedContentInset.top), animated: false)
            field = try focusSearch(of: route, within: window, in: window, sampler: sampler, touch: touch)
            let keys = try XCTUnwrap(sampler.sample).frame, shown = field.convert(field.bounds, to: window)
            XCTAssertTrue(KeyboardDrag.carriedOnKeys(field, keys: keys, in: window),
                          "realized \(item.searchBarPlacement.rawValue), field \(shown), keys \(keys)")
            let x = window.bounds.midX, stop = shown.maxY - 2
            XCTAssertLessThan(stop, keys.minY, "the finger stops above the keys")
            var request = try TouchRunner.aim(CGPoint(x: x, y: shown.minY - 200), in: window)
            let end = try TouchRunner.aim(CGPoint(x: x, y: stop), in: window)
            request.merge(["op": "drag", "to": end["point"]!, "screenTo": end["screen"]!,
                           "velocity": 150, "press": 0.05, "hold": 0.6]) { _, new in new }
            (held, lowestKeys, fieldThen) = (0, keys.minY, shown.minY)
            tops.start(at: keys.minY)
            XCTAssertEqual(try touch.ask(request)["done"] as? Bool, true)
            tops.stop()
            waitFor("the drag's end lets the padding go", cap: 5) { sampler.dismissPadding == 0 }
            return (tops.lowest - keys.minY, held, keys.minY - shown.minY, stop - shown.minY, fieldThen - shown.minY)
        }
        let carried = try dragged()
        XCTAssertEqual(carried.held, carried.offset, accuracy: 0.5, "no padding of its own: the window holds the field's top")
        XCTAssertGreaterThan(carried.followed, carried.crossed / 2, "the keys follow from the field's top (\(carried))")
        XCTAssertEqual(carried.fieldFollowed, carried.followed, accuracy: 1, "held still, the field rides on the keys at its gap (\(carried))")
        p.press(try XCTUnwrap(p.views.values.first { $0.props["testId"] == "pad" }).id)
        waitFor("the scroller's own padding", cap: 5) { p.views.values.first { $0.props["testId"] == "list" }?.style["keyboard_dismiss_padding"]?.number == 300 }
        let padded = try dragged()
        XCTAssertEqual(padded.held, 300, accuracy: 0.5, "its own padding, the larger, is the window's (\(padded))")
    }

    /// Two real fingers beside a route bar's search field UIKit carried onto the keys (LLP 1123 D7, LLP 1115.000
    /// D9.1): one drags a strip in UIKit's mode, whose pan the window counts though the keys do not follow it, and while
    /// that pan is under way a second finger, resting on the list since the first went down, starts dragging the list.
    /// The strip's pan decides nothing; the list's, the first the keys follow, decides the carried field from the keys
    /// at rest then, and the window holds the field's top, as with one finger.
    func testAPanTheKeysDoNotFollowLeavesTheCarriedFieldToTheFirstTheyDo() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "real drags reach UIKit") }
        guard #available(iOS 26.0, *) else { throw XCTSkip("integrated search is iOS 26's") }
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "two real fingers drag two scrollers")
        }
        let (session, window, sampler, touch) = try booted("BAR_FIELD_DRAG", in: scene)
        let p = session.presenter, route = try barSearch(p), list = try scroller(p, "list"), strip = try scroller(p, "strip")
        XCTAssertEqual(strip.keyboardDismissMode, UIScrollView.KeyboardDismissMode.none, "unsaid: UIKit's")
        let field = try focusSearch(of: route, within: window, in: window, sampler: sampler, touch: touch)
        let keys = try XCTUnwrap(sampler.sample).frame, shown = field.convert(field.bounds, to: window)
        XCTAssertTrue(KeyboardDrag.carriedOnKeys(field, keys: keys, in: window), "field \(shown), keys \(keys)")
        // The strip's port: its scroll view reaches under the bar above it, which takes the touches there (LLP 1123 D13)
        let port = strip.bounds.inset(by: strip.adjustedContentInset)
        let gap = keys.minY - shown.minY, across = strip.convert(port, to: window), x = window.bounds.midX, stop = shown.maxY - 2
        XCTAssertLessThan(across.maxY, shown.minY - 200, "the strip is above where the list's finger rests")
        // The strip's finger drags it across and holds until after the list's finger lifts; the list's rests 200 points
        // above the field for 0.6 s, then drags to 2 points above its bottom and holds
        let listOver = Double(stop - (shown.minY - 200)) / 150, listEnd = 0.6 + listOver + 0.6
        let fingers = [
            try finger(from: CGPoint(x: across.maxX - 40, y: across.midY), to: CGPoint(x: across.minX + 40, y: across.midY), press: 0.05, over: 0.3, hold: listEnd + 0.3 - 0.35, in: window),
            try finger(from: CGPoint(x: x, y: shown.minY - 200), to: CGPoint(x: x, y: stop), press: 0.6, over: listOver, hold: 0.6, in: window),
        ]
        // What the window held on each frame, with which pans were under way
        struct Moment { let strip: Bool, list: Bool, follows: Bool, holds: Bool, carried: CGFloat?, padding: CGFloat }
        var moments: [Moment] = []
        let tops = Tops {
            moments.append(Moment(strip: strip.isDragging, list: list.isDragging, follows: sampler.followsFinger, holds: sampler.holdsNow(),
                                  carried: sampler.carried?.offset, padding: sampler.dismissPadding))
            return sampler.sample?.frame.minY
        }
        tops.start(at: keys.minY)
        XCTAssertEqual(try touch.ask(["op": "fingers", "fingers": fingers, "display": [window.screen.bounds.width, window.screen.bounds.height]])["done"] as? Bool, true)
        tops.stop()
        // Before the list's pan, and while both are under way; the strip's finger lifts last
        let listBegan = moments.firstIndex { $0.list } ?? moments.endIndex
        let alone = moments[..<listBegan].filter(\.strip), both = moments.filter { $0.strip && $0.list }
        XCTAssertFalse(alone.isEmpty, "the strip's pan was under way alone first: \(moments)")
        for moment in alone {
            XCTAssertTrue(moment.holds && !moment.follows, "the window counts the strip's pan, which the keys do not follow: \(moment)")
            XCTAssertNil(moment.carried, "a pan the keys do not follow decides no carried field: \(moment)")
            XCTAssertEqual(moment.padding, 0, "nor holds a padding: \(moment)")
        }
        XCTAssertFalse(both.isEmpty, "the two pans were under way together: \(moments)")
        for moment in both {
            XCTAssertTrue(moment.follows, "\(moment)")
            XCTAssertEqual(moment.carried ?? -1, gap, accuracy: 0.5, "the field's top above the keys at rest, decided as the list's pan began: \(moment)")
            XCTAssertEqual(moment.padding, gap, accuracy: 0.5, "the window holds the field's top: \(moment)")
        }
        XCTAssertGreaterThan(tops.lowest - keys.minY, (stop - shown.minY) / 2, "the keys follow the list's finger from the field's top")
        waitFor("the drags' ends let the padding and the field go", cap: 5) { sampler.dismissPadding == 0 && sampler.carried == nil && !sampler.holdsNow() }
    }

    /// A real finger drags a box's scroller in the keys' interactive mode, the keys following it, and while it is still
    /// down the box stops scrolling, its overflow visible, which takes the scroll view away and keeps the editor it held
    /// (LLP 1115.000 D9.1). The reveal the drag held is paid once, after the batch that took the scroller, with the
    /// finger still down. UIKit then dismisses the keyboard, as it does for a hand-built interactive `UIScrollView` taken
    /// out from under a finger (measured on iOS 27.1, with and without `.none` written first).
    func testAnEditorWhoseScrollerGoesUnderAFingerIsRevealedOnce() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a real drag reaches UIKit") }
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "a real finger holds the scroller as it goes")
        }
        let (session, window, sampler, touch) = try booted("DROP_SCROLLER", in: scene)
        let p = session.presenter, box = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "box" })
        let scroll = try XCTUnwrap(box.scroll), field = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "note" }?.field)
        XCTAssertEqual(scroll.keyboardDismissMode, .interactive)
        _ = field.becomeFirstResponder()
        waitFor("the keys rest under the editor", cap: 10) { field.isFirstResponder && sampler.sample?.docked == true && !p.revealOwed }
        waitForRunLoop(seconds: 0.5)
        let keys = try XCTUnwrap(sampler.sample).frame
        // The order of what happens, and each reveal a drag held and paid, read on every turn of the main run loop
        var events: [String] = [], owed = false, paid = 0
        let note = { (event: String) in events.append("\(event) (keys \(sampler.sample.map { "\($0.frame.minY)" } ?? "gone"), fingers \(window.fingers))") }
        let turns = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.allActivities.rawValue, true, 0) { _, _ in
            guard p.revealOwed != owed else { return }
            owed = p.revealOwed
            if !owed { paid += 1 }
            note(owed ? "reveal held" : "reveal paid")
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), turns, .commonModes)
        defer { CFRunLoopRemoveObserver(CFRunLoopGetMain(), turns, .commonModes) }
        let pans = PanStates { note("pan \($0.rawValue)") }
        scroll.panGestureRecognizer.addTarget(pans, action: #selector(PanStates.changed(_:)))
        // From 150 points above the keys to 120 points into them, then held
        let x = window.bounds.midX
        let drag = try finger(from: CGPoint(x: x, y: keys.minY - 150), to: CGPoint(x: x, y: keys.minY + 120), press: 0.05, over: 0.9, hold: 1.5, in: window)
        let lifted = try touch.begin(["op": "fingers", "fingers": [drag], "display": [window.screen.bounds.width, window.screen.bounds.height]])
        waitFor("the keys follow the finger, and the editor's reveal waits for it", cap: 5) {
            sampler.followsFinger && p.revealOwed && (sampler.sample?.frame.minY ?? 0) > keys.minY + 10
        }
        note("the box stops scrolling")
        p.press(try XCTUnwrap(p.views.values.first { $0.props["testId"] == "stop" }).id)
        waitFor("the box's scroll view is gone", cap: 5) { box.scroll == nil && scroll.window == nil }
        note("the scroll view is gone")
        waitFor("the reveal the drag held is paid", cap: 5) { !p.revealOwed }
        XCTAssertEqual(window.fingers, 1, "with the finger still down: \(events)")
        XCTAssertFalse(sampler.followsFinger || sampler.holdsNow(), "no pan holds the window: \(events)")
        XCTAssertEqual(sampler.dismissPadding, 0)
        XCTAssertEqual(try lifted()["done"] as? Bool, true)
        note("lifted")
        waitFor("the keyboard settles", cap: 5) { window.fingers == 0 && sampler.sample?.docked != false }
        waitForRunLoop(seconds: 0.5)
        XCTAssertEqual(paid, 1, "one reveal held and paid: \(events)")
        XCTAssertFalse(p.revealOwed, "\(events)")
    }

    /// Focusing a header search field right after `boot` (via a hatch's `focusNode` or `autofocus`)
    /// defers until its `RouteController` has appeared so iOS 26.5 carries the field above the keys
    /// instead of leaving it behind them in the bottom bar.
    func testHeaderSearchFocusBeforeRouteAppearanceDefersAndRestsAboveKeys() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit carries a bar search onto keys only in a scene") }
        guard #available(iOS 26.0, *) else { throw XCTSkip("integrated bottom-bar search is iOS 26's") }
        let plan = try fixturePlan("BAR_FIELD_DRAG")
        for viaAutofocus in [false, true] {
            let session = ExactApp.shared.makeSession(label: viaAutofocus ? "bar-search-autofocus" : "bar-search-focus-boot")
            let view = ExactView(session: session), host = UIViewController()
            let window = UIWindow(windowScene: scene)
            window.rootViewController = host
            window.makeKeyAndVisible()
            defer { window.endEditing(true); window.isHidden = true; session.destroy() }
            let sampler = KeyboardSampleIOS.install(in: window)
            host.view.addSubview(view)
            XCTAssertNil(session.boot(plan: plan, size: window.bounds.size).error)
            view.frame = host.view.bounds
            view.layoutIfNeeded()
            let p = session.presenter
            let route = try XCTUnwrap(p.navigationHost.primaryNavigation?.topViewController as? RouteController)
            let searchNode = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "search" })
            if viaAutofocus {
                p.launchAutofocusReleased = true
                searchNode.props["autofocus"] = "true"
                p.syncAccessibility()
            } else {
                p.focusNode(searchNode)
            }
            if !route.hasAppeared {
                XCTAssertTrue(p.pendingFocusNode === searchNode, "focus holds until route controller appears (autofocus=\(viaAutofocus))")
            }
            waitFor("route appears and search field edits above the keyboard", cap: 15) {
                guard route.hasAppeared, let field = route.search?.controller.searchBar.searchTextField,
                      field.isFirstResponder, let sample = sampler.sample, sample.docked else { return false }
                return KeyboardDrag.carriedOnKeys(field, item: route.navigationItem, keys: sample.frame, in: window)
            }
            let field = try XCTUnwrap(route.search?.controller.searchBar.searchTextField)
            let keys = try XCTUnwrap(sampler.sample).frame
            XCTAssertTrue(KeyboardDrag.carriedOnKeys(field, item: route.navigationItem, keys: keys, in: window),
                          "autofocus=\(viaAutofocus): field \(field.convert(field.bounds, to: window)) must rest above keys \(keys)")
        }
    }

    /// `fixture`'s plan booted in a window of its own in `scene`, with a touch runner and the window's keyboard sampler,
    /// all ended with the test.
    private func booted(_ fixture: String, in scene: UIWindowScene) throws -> (ExactSession, Fingers, KeyboardSampleIOS, TouchRunner) {
        let plan = try fixturePlan(fixture)
        let touch = try TouchRunner(self)
        let session = ExactApp.shared.makeSession(label: fixture.lowercased())
        let view = ExactView(session: session), host = UIViewController()
        let window = Fingers(windowScene: scene)
        window.rootViewController = host
        window.makeKeyAndVisible()
        addTeardownBlock { touch.connection.cancel(); window.endEditing(true); window.isHidden = true; session.destroy() }
        host.view.addSubview(view)
        XCTAssertNil(session.boot(plan: plan, size: window.bounds.size).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        let sampler = KeyboardSampleIOS.install(in: window)
        touch.waitForWindow(window)
        return (session, window, sampler, touch)
    }

    /// The route on top, once its search is the bar's.
    private func barSearch(_ p: Presenter) throws -> RouteController {
        let route = { p.navigationHost.primaryNavigation?.topViewController as? RouteController }
        waitFor("the route's search is the bar's", cap: 5) { route()?.search != nil }
        return try XCTUnwrap(route())
    }

    private func scroller(_ p: Presenter, _ testId: String) throws -> UIScrollView {
        try XCTUnwrap(p.views.values.first { $0.props["testId"] == testId }?.scroll, "no scroller \(testId)")
    }

    /// A finger of a `fingers` request, from `start` to `end` in `window`: down as the gesture starts, still for
    /// `press` seconds, then moved over `over` and held for `hold`.
    private func finger(from start: CGPoint, to end: CGPoint, press: Double, over: Double, hold: Double, in window: UIWindow) throws -> [String: Any] {
        let a = try TouchRunner.aim(start, in: window), b = try TouchRunner.aim(end, in: window)
        return ["screen": a["screen"]!, "press": press, "path": [["to": b["screen"]!, "over": over, "hold": hold]]]
    }

    private func waitForRunLoop(seconds: TimeInterval) {
        let until = Date().addingTimeInterval(seconds)
        while Date() < until { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01)) }
    }
}
private final class Dragging: UIScrollView {
    override var isDragging: Bool { true }
}

/// A window that counts the fingers down on it, as UIKit sends them.
private final class Fingers: UIWindow {
    private(set) var fingers = 0
    override func sendEvent(_ event: UIEvent) {
        if event.type == .touches { fingers = event.allTouches?.filter { $0.phase != .ended && $0.phase != .cancelled }.count ?? 0 }
        super.sendEvent(event)
    }
}

/// Tells each state a pan recognizer reports.
private final class PanStates: NSObject {
    let told: (UIGestureRecognizer.State) -> Void
    init(_ told: @escaping (UIGestureRecognizer.State) -> Void) { self.told = told }
    @objc func changed(_ pan: UIPanGestureRecognizer) { told(pan.state) }
}
#endif
