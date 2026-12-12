#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

/// A route's bar search where UIKit puts it. On the folded iPhone Duo, as the search opens in the toolbar, the search bar
/// takes a new field there, outside its own views, and the field read before then stays collapsed, so what reads the
/// field reads it fresh.
final class HeaderSearchFieldIOSTests: XCTestCase {
    /// The field that edits is the search bar's field as it reads now, a new one on the folded iPhone Duo, and the
    /// route takes it as its search: the keys become its safe area, their edge on the keys' top. A real drag of its
    /// scroller, whose keyboard dismissal is unsaid, scrolls it and leaves the keys up while the search field edits, as a
    /// hand-built search controller's list does (LLP 1115.000 D9.1). Once the field lets go, the keys go, the search
    /// stays open and the safe area is as it was (`header-search-keys.contract`).
    func testTheFieldThatEditsTheBarsSearchIsTheRoutesSearch() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit places a search field only in a scene") }
        guard #available(iOS 26.0, *) else { throw XCTSkip("integrated search is iOS 26's") }
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "a real tap gives a search field the keys where focusing it in code does not keep them")
        }
        let plan = try fixturePlan("HEADER_SEARCH_KEYS")
        let touch = try TouchRunner(self)
        let session = ExactApp.shared.makeSession(label: "header-search-keys")
        let view = ExactView(session: session), host = UIViewController()
        let window = UIWindow(windowScene: scene)
        window.rootViewController = host
        window.makeKeyAndVisible()
        defer { touch.connection.cancel(); window.endEditing(true); window.isHidden = true; session.destroy() }
        host.view.addSubview(view)
        XCTAssertNil(session.boot(plan: plan, size: window.bounds.size).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        let p = session.presenter
        let route = { p.navigationHost.primaryNavigation?.topViewController as? RouteController }
        waitFor("the route's search is the bar's", cap: 5) { route()?.search != nil }
        let controller = try XCTUnwrap(route()), search = try XCTUnwrap(controller.navigationItem.searchController)
        let surface = controller.surface
        let list = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "list" }?.scroll)
        XCTAssertEqual(list.keyboardDismissMode, UIScrollView.KeyboardDismissMode.none, "unsaid: UIKit's")
        let sampler = KeyboardSampleIOS.install(in: window)
        touch.waitForWindow(window)
        XCTAssertFalse(p.editsInBar(of: surface), "no search edits yet")
        let baseline = surface.safeAreaInsets.bottom, frame = surface.frame
        waitFor("UIKit reports the simulator's hinge", cap: 5) { foldKnown(p) }
        let folded = p.hasFold && window.bounds.width < 600
        let barSearch = try XCTUnwrap(controller.search)
        let before: UITextField = search.searchBar.searchTextField
        let editing = try focusSearch(of: controller, within: controller.navigationController?.view ?? window, in: window, sampler: sampler, touch: touch)
        XCTAssertTrue(editing === search.searchBar.searchTextField, "the field that edits is the search bar's as it reads now")
        XCTAssertTrue(editing.delegate === barSearch, "the field that edits has the bar's search as its delegate")
        // As a run once failed: the route's editor was the collapsed field read before while the keys' editor was the new one
        XCTAssertTrue(controller.headerSearchEditor === editing, "the route's header field is the field that edits")
        XCTAssertTrue(editing.pasteDelegate === barSearch.field, "the field that edits pastes through the authored field")
        XCTAssertEqual(editing.accessibilityIdentifier, "search", "the field that edits carries the test id")
        XCTAssertEqual(editing.accessibilityLabel, "Search chats", "the field that edits is named by the field's aria-label")
        XCTAssertEqual(editing.placeholder, "Find a chat", "the field that edits shows the authored placeholder")
        // Folded, on the iPhone Duo, the search bar took a new field in the toolbar, out of its own views, while the
        // field read before stays collapsed
        if folded {
            XCTAssertFalse(editing === before, "folded, the search bar takes a new field as its search opens")
            XCTAssertFalse(sequence(first: editing as UIView, next: { $0.superview }).contains { $0 is UISearchBar }, "the new field is out of the search bar's views")
            XCTAssertLessThan(before.bounds.width, 2 * before.bounds.height, "the field read before is collapsed")
        }
        waitFor("the presenter takes it as the bar's search editing", cap: 3, facts: {
            "the route's header field is the one that edits \(controller.headerSearchEditor === editing) (\(String(describing: controller.headerSearchEditor.map { $0.convert($0.bounds, to: window) }))), the keyboard's editor is it \(p.keyboardEditor === editing), first responder \(String(describing: FirstResponder.current.map { type(of: $0) }))"
        }) { p.editsInBar(of: surface) }
        XCTAssertEqual(list.keyboardDismissMode, UIScrollView.KeyboardDismissMode.none, "UIKit's while the search field edits too")
        // The route's safe area, UIKit's own, reaches the toolbar that carries the field on the keys: read together
        // with the field that edits and the docked keys, its edge stands above the field by that toolbar's room
        let keys = try XCTUnwrap(sampler.sample).frame
        let edge = { surface.bounds.maxY - surface.safeAreaInsets.bottom }
        let onKeys = { () -> Bool in
            let field = search.searchBar.searchTextField
            guard field.isFirstResponder, let sample = sampler.sample, sample.docked else { return false }
            let shown = surface.convert(field.bounds, from: field), keysTop = surface.convert(CGPoint(x: 0, y: sample.frame.minY), from: window).y
            return edge() <= shown.minY + 0.5 && shown.minY - edge() <= 24 && shown.maxY <= keysTop + 0.5
        }
        waitFor("the route takes the keys and the field on them as its safe area", cap: 5,
                facts: { "safe-area edge \(edge()), field \(search.searchBar.searchTextField.convert(search.searchBar.searchTextField.bounds, to: surface)), keys \(String(describing: sampler.sample?.frame)), baseline \(baseline)" }) { onKeys() }
        XCTAssertGreaterThan(surface.safeAreaInsets.bottom, baseline, "the keys add to the route's safe area")
        XCTAssertEqual(surface.frame, frame, "the route keeps its frame")
        // A real drag up the scroller, above that edge, scrolls it and leaves the field editing on the keys
        let offset = list.contentOffset.y, x = window.bounds.midX, top = window.convert(CGPoint(x: 0, y: edge()), from: surface).y
        let start = CGPoint(x: x, y: top - 30)
        XCTAssertTrue(window.hitTest(start, with: nil)?.isDescendant(of: list) == true, "the drag starts in the scroller")
        var drag = try TouchRunner.aim(start, in: window)
        let end = try TouchRunner.aim(CGPoint(x: x, y: top - 190), in: window)
        drag.merge(["op": "drag", "to": end["point"]!, "screenTo": end["screen"]!, "velocity": 300, "press": 0.05, "hold": 0.2]) { _, new in new }
        XCTAssertEqual(try touch.ask(drag)["done"] as? Bool, true, "a real drag of the scroller")
        waitFor("the scroller comes to rest", cap: 5) { !list.isTracking && !list.isDecelerating }
        XCTAssertGreaterThan(list.contentOffset.y, offset, "the drag scrolled the scroller")
        XCTAssertTrue(editing.isFirstResponder && editing === search.searchBar.searchTextField, "the field still edits")
        XCTAssertEqual(try XCTUnwrap(sampler.sample).frame, keys, "the keys stay up")
        // The field lets go: the keys go and the search stays open
        XCTAssertTrue(editing.resignFirstResponder())
        waitFor("the keys go", cap: 5, facts: { "keys \(String(describing: sampler.sample?.frame))" }) {
            sampler.sample.map { $0.frame.minY >= window.bounds.maxY - 0.5 } ?? true
        }
        XCTAssertTrue(search.isActive, "the search stays open")
        XCTAssertFalse(p.editsInBar(of: surface), "no search edits once the keys are away")
        // The keys no longer count: what stays is UIKit's for the open search's own bar, if any, and Exact adds nothing
        let added = { ContributionsIOS.of(controller).insets(of: ContributionsIOS.Identity(node: controller.node.id, operation: .keyboardInsets)).bottom }
        waitFor("the route's safe area without the keys", cap: 5, facts: { "safe area \(surface.safeAreaInsets.bottom), keys were \(window.bounds.maxY - keys.minY), Exact's keyboard inset \(added())" }) {
            surface.safeAreaInsets.bottom < window.bounds.maxY - keys.minY && added() == 0
        }
        // The bar's search names its item for the keyboard's drag only while the item holds the search's controller
        XCTAssertTrue(barSearch.searchItem === controller.navigationItem, "the bar's search names its item")
        controller.navigationItem.searchController = UISearchController(searchResultsController: nil)
        XCTAssertNil(barSearch.searchItem, "nor once another controller replaces its own")
    }

    /// A paste UIKit resolves for an editor that no longer stands for the authored field (a bar's search retired or
    /// set up again before the paste lands) reaches neither field; one from the field that stands for it goes in.
    func testAPasteFromAnEditorThatNoLongerStandsForTheFieldReachesNeither() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit places a search field only in a scene") }
        guard #available(iOS 26.0, *) else { throw XCTSkip("integrated search is iOS 26's") }
        let plan = try fixturePlan("HEADER_SEARCH_KEYS")
        let session = ExactApp.shared.makeSession(label: "header-search-paste")
        let view = ExactView(session: session), host = UIViewController()
        let window = UIWindow(windowScene: scene)
        window.rootViewController = host
        window.makeKeyAndVisible()
        defer { window.isHidden = true; session.destroy() }
        host.view.addSubview(view)
        XCTAssertNil(session.boot(plan: plan, size: window.bounds.size).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        let p = session.presenter
        let route = { p.navigationHost.primaryNavigation?.topViewController as? RouteController }
        waitFor("the route's search is the bar's", cap: 5) { route()?.search != nil }
        let controller = try XCTUnwrap(route()), search = try XCTUnwrap(controller.navigationItem.searchController)
        let authored = try XCTUnwrap(controller.search?.field)
        let end = { (field: UITextField) in try XCTUnwrap(field.textRange(from: field.endOfDocument, to: field.endOfDocument)) }
        let retired = UITextField()
        retired.text = "kept"
        let text = authored.fieldText
        _ = authored.textPasteConfigurationSupporting(retired, performPasteOf: NSAttributedString(string: "late"), to: try end(retired))
        XCTAssertEqual(retired.text, "kept", "an editor that does not stand for the field takes no paste through it")
        XCTAssertEqual(authored.fieldText, text, "nor does the field")
        let field = search.searchBar.searchTextField, shown = field.text ?? ""
        _ = authored.textPasteConfigurationSupporting(field, performPasteOf: NSAttributedString(string: "now"), to: try end(field))
        XCTAssertEqual(field.text, shown + "now", "the field that stands for it takes the paste")
    }

    /// On an iPhone with iOS 26 or later UIKit puts a single stack's search in the bottom bar, whether or not the
    /// page scrolls; the folded iPhone Duo's bar shows it as a button. Either is on screen when a pushed route first
    /// shows, and `tree --ax` reads it.
    func testTheTreeReadsTheSearchUIKitShowsWhenEachPushedRouteShows() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit places a search field only in a scene") }
        guard Presenter.axRuntimeLoaded else { throw missing("accessibility", "UIKit's accessibility runtime is not loaded") }
        guard #available(iOS 26.0, *) else { throw XCTSkip("integrated search is iOS 26's") }
        let plan = try fixturePlan("HEADER_SEARCH_PUSHED")
        let session = ExactApp.shared.makeSession(label: "header-search-pushed")
        let view = ExactView(session: session), host = UIViewController()
        let window = UIWindow(windowScene: scene)
        window.rootViewController = host
        window.makeKeyAndVisible()
        defer { window.isHidden = true; session.destroy() }
        host.view.addSubview(view)
        XCTAssertNil(session.boot(plan: plan, size: window.bounds.size).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        let p = session.presenter, agent = Agent(session: session)
        let settled = { !session.ownerInFlight && !agent.nativeInFlight() }
        waitFor("the stack shows home") { p.navigationHost.primaryNavigation?.topViewController is RouteController && settled() }
        let nav = try XCTUnwrap(p.navigationHost.primaryNavigation)
        let home = try XCTUnwrap(nav.topViewController)

        for name in ["find", "scrolls"] {
            let opener = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "open-\(name)" })
            p.press(opener.id)
            let route = { nav.topViewController as? RouteController }
            waitFor("the \(name) route shows its search", facts: { "top \(String(describing: nav.topViewController)), in flight \(agent.nativeInFlight())" }) {
                route()?.search?.field?.props["testId"] == "\(name)-search" && route()?.viewIfLoaded?.window === window
                    && nav.transitionCoordinator == nil && settled()
            }
            waitForMainQueue("the turn that settles the route's search")
            let controller = try XCTUnwrap(route()), authored = try XCTUnwrap(controller.search?.field)
            // What UIKit shows of the search at rest: its field, named by its route's `aria-label`, or the button a bar
            // collapses it to. The tree is read before a collapsed search is looked for: finding one binds the editor
            // again, which names a field UIKit made since.
            var ax: [String: Any] = [:], elements: [[String: Any]] = []
            let fields = { elements.filter { $0["role"] as? String == "textbox" && $0["name"] as? String == "Search \(name)" } }
            waitFor("UIKit shows the \(name) route's search", facts: { "the tree's elements \(elements.map { "\($0["role"] ?? "") \($0["name"] ?? "")" })" }) {
                ax = p.axElements(roots: p.accessibilitySurfaces)
                elements = ax["elements"] as? [[String: Any]] ?? []
                return !fields().isEmpty || p.navigationHost.collapsedSearch(authored) != nil
            }
            let coverage = ax["coverage"] as? [String: Any]
            XCTAssertEqual(coverage?["complete"] as? Bool, true, "\(name): \(String(describing: coverage))")
            let field = try XCTUnwrap(controller.navigationItem.searchController?.searchBar.searchTextField, name)
            let collapsed = fields().isEmpty ? p.navigationHost.collapsedSearch(authored) : nil
            let shown = collapsed?.view ?? field
            let frame = shown.convert(collapsed?.box ?? shown.bounds, to: window)
            XCTAssertTrue(shown.window === window && !frame.isEmpty && window.bounds.contains(frame), "\(name): the search is on screen, at \(frame)")
            // UIKit attaches a bar's control before its glass has faded in, and a touch reaches it once it has
            waitFor("a touch reaches the \(name) route's search", facts: { "at \(frame), the touch lands in \(String(describing: window.hitTest(CGPoint(x: frame.midX, y: frame.midY), with: nil)))" }) {
                window.hitTest(CGPoint(x: frame.midX, y: frame.midY), with: nil)?.isDescendant(of: shown) == true
            }
            let place = (collapsed == nil ? p.viewport.convert(field.accessibilityFrame, from: window.screen.coordinateSpace) : p.viewport.convert(frame, from: window))
                .offsetBy(dx: -p.viewport.pageOrigin.x, dy: -p.viewport.pageOrigin.y)
            let at = { (e: [String: Any]) -> CGRect? in
                guard let f = e["frame"] as? [String: Any], let x = f["x"] as? Double, let y = f["y"] as? Double,
                      let w = f["w"] as? Double, let h = f["h"] as? Double else { return nil }
                return CGRect(x: x, y: y, width: w, height: h)
            }
            if collapsed == nil {
                let found = fields()
                XCTAssertEqual(found.count, 1, "\(name): the tree holds the route's search field")
                XCTAssertEqual(found.first?["interactive"] as? Bool, true, name)
                let read = try XCTUnwrap(found.first.flatMap(at), "\(name): the field has a frame in the tree")
                XCTAssertTrue(abs(read.minX - place.minX) < 0.01 && abs(read.minY - place.minY) < 0.01 && abs(read.width - place.width) < 0.01
                              && abs(read.height - place.height) < 0.01, "\(name): the tree's frame \(read) is the field's \(place)")
            } else {
                let found = elements.filter { $0["role"] as? String == "button" && at($0)?.intersects(place) == true }
                XCTAssertEqual(found.count, 1, "\(name): the tree holds the search's button")
                XCTAssertEqual(found.first?["name"] as? String, shown.accessibilityLabel, "\(name): under UIKit's name for it")
            }

            if name == "find" {
                nav.popViewController(animated: false)
                waitFor("the router removes the find route", facts: { "top \(String(describing: nav.topViewController)), in flight \(agent.nativeInFlight())" }) {
                    nav.topViewController === home && home.viewIfLoaded?.window === window && nav.transitionCoordinator == nil && settled()
                        && !p.views.values.contains { $0.props["testId"] == "find-search" }
                }
                waitForMainQueue("the turn that retires the find route")
            }
        }
    }

    /// An app's rewrite of a bar search field carries the caret through the changed middle and clears
    /// stale native undo actions, matching a page text field (`NodeView.writeValue`).
    func testSetValueCarriesCaretAndClearsUndoActions() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit places a search field only in a scene") }
        let plan = try fixturePlan("HEADER_SEARCH_KEYS")
        let session = ExactApp.shared.makeSession(label: "header-search-rewrite")
        let view = ExactView(session: session), host = UIViewController()
        let window = UIWindow(windowScene: scene)
        window.rootViewController = host
        window.makeKeyAndVisible()
        defer { window.endEditing(true); window.isHidden = true; session.destroy() }
        host.view.addSubview(view)
        XCTAssertNil(session.boot(plan: plan, size: window.bounds.size).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        let p = session.presenter
        let route = { p.navigationHost.primaryNavigation?.topViewController as? RouteController }
        waitFor("the route's search is the bar's", cap: 5) { route()?.search != nil }
        let barSearch = try XCTUnwrap(route()?.search)
        let editor = barSearch.controller.searchBar.searchTextField
        barSearch.setValue("hello world", from: .write)
        XCTAssertEqual(editor.text, "hello world")

        // Place caret after "hello" (offset 5) and register a native undo action on the editor.
        XCTAssertTrue(editor.becomeFirstResponder())
        let mid = try XCTUnwrap(editor.position(from: editor.beginningOfDocument, offset: 5))
        editor.selectedTextRange = editor.textRange(from: mid, to: mid)
        final class UndoBox: NSObject { var ran = false; func undo() { ran = true } }
        let box = UndoBox()
        editor.undoManager?.registerUndo(withTarget: box) { $0.undo() }
        XCTAssertEqual(editor.undoManager?.canUndo, true, "undo action registered before rewrite")

        // App rewrites "hello world" -> "hi world": minimal edit replaces "ello" (1..<5) with "i".
        // Caret at 5 sits at the end of the replaced span -> carries to offset 2 ("hi| world"), not end (8).
        barSearch.setValue("hi world", from: .write)
        XCTAssertEqual(editor.text, "hi world")
        let selected = try XCTUnwrap(editor.selectedTextRange)
        let offset = editor.offset(from: editor.beginningOfDocument, to: selected.start)
        let length = editor.offset(from: selected.start, to: selected.end)
        XCTAssertEqual(offset, 2, "caret carries through the changed middle instead of jumping to the end")
        XCTAssertEqual(length, 0)
        XCTAssertEqual(editor.undoManager?.canUndo, false, "native undo actions are cleared on rewrite")
    }
}
#endif
