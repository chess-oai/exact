#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation
@testable import ExactGroupedLists

/// LLP 1123 D13, D14: a search's results list runs under the bars above and below the results to their view's edges, as
/// a UIKit search results controller's list does, so the bars' glass and scroll edge effect have rows under them, while
/// its insets keep its first and last rows clear of the bars and the keys. As the keys go down, or the results' area
/// changes size as in a fold, it stays drawn to those edges, and only its insets follow.
extension SearchLevelsIOSTests {
    /// The results are a D2 owner with their ordinary band, whose content root clears the bars and whose list reaches
    /// back under them, D14's writer insetting it for the keys and the field (LLP 1123, "Paired search").
    func testTheResultsListRunsUnderTheBarsAndOnlyItsInsetsFollowTheKeysAndTheArea() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search and its keyboard in a window scene") }
        let fixture = try boot(fullScreen: true)
        let window = try XCTUnwrap(window)
        let shown = expectation(forNotification: UIResponder.keyboardDidShowNotification, object: nil)
        try fixture.openQuery("Fuji")
        wait(for: [shown], timeout: 15)
        fixture.settle("the keys and the results are in place")
        if let keys = KeyboardSampleIOS.existing(in: window)?.sample, !keys.frame.intersects(window.bounds) {
            throw XCTSkip("the simulator laid the keyboard out at \(keys.frame), outside this window \(window.bounds); run this class alone")
        }
        let results = try XCTUnwrap(fixture.search.results)
        let view = try XCTUnwrap(results.view)
        let list = try XCTUnwrap(try fixture.node("results-list").scrollView)
        func screen(_ v: UIView) -> CGRect { v.convert(v.bounds, to: window) }
        func rows() -> [CGRect] { list.subviews.filter { $0 is UICollectionViewCell && !$0.isHidden }.map(screen).sorted { $0.minY < $1.minY } }
        func check(_ moment: String, keys: Bool, file: StaticString = #filePath, line: UInt = #line) throws {
            let area = screen(view), facts = "\(moment): list \(screen(list)), area \(area), safe area \(view.safeAreaInsets), "
                + "insets \(list.adjustedContentInset). \(fixture.searchFacts)"
            XCTAssertEqual(screen(list).minY, area.minY, accuracy: 0.5, "drawn from the results' top, under the bars. \(facts)", file: file, line: line)
            let block = try XCTUnwrap(results.block)
            XCTAssertEqual(block.view.convert(block.block, to: window).maxY, area.maxY, accuracy: 1, "the results run to their foot. \(facts)", file: file, line: line)
            list.setContentOffset(CGPoint(x: list.contentOffset.x, y: -list.adjustedContentInset.top), animated: false)
            list.layoutIfNeeded()
            let first = try XCTUnwrap(rows().first, facts, file: file, line: line)
            XCTAssertGreaterThanOrEqual(first.minY, area.minY + view.safeAreaInsets.top - 0.5, "the first row rests below the bars. \(facts)", file: file, line: line)
            guard keys else {
                if view.safeAreaInsets.bottom > 0 {
                    XCTAssertEqual(list.adjustedContentInset.bottom, view.safeAreaInsets.bottom, accuracy: 0.5,
                                   "with keys down the list honors UIKit's bottom safe area. \(facts)", file: file, line: line)
                }
                return
            }
            let end = max(-list.adjustedContentInset.top, list.contentSize.height + list.adjustedContentInset.bottom - list.bounds.height)
            list.setContentOffset(CGPoint(x: list.contentOffset.x, y: end), animated: false)
            list.layoutIfNeeded()
            let last = try XCTUnwrap(rows().last, facts, file: file, line: line), top = try XCTUnwrap(fixture.session.presenter.keyboardTop)
            let keysDepth = max(0, area.maxY - top)
            if view.safeAreaInsets.bottom > keysDepth + 0.5 {
                XCTAssertEqual(list.adjustedContentInset.bottom, view.safeAreaInsets.bottom, accuracy: 0.5,
                               "when UIKit includes the search field in safeAreaInsets.bottom, the list takes UIKit's clearance directly. \(facts)",
                               file: file, line: line)
            }
            XCTAssertLessThanOrEqual(last.maxY, top + 1, "the last row ends above the keys at \(top). \(facts)", file: file, line: line)
        }
        try check("with the keys up", keys: true)

        // The area shrinks and grows back, as a fold changes it, while the keys stay up
        let full = window.frame
        for height in [full.height - 60, full.height] {
            window.frame.size.height = height
            window.rootViewController?.view.subviews.first?.frame = window.bounds
            fixture.settle("the results fit an area \(height) tall")
            try check("in an area \(height) tall", keys: true)
        }

        // The keys going down change the list's insets, never where it is drawn, at any frame
        let drawn = list.layer.presentation()?.frame ?? list.frame
        var moved: Set<String> = []
        let sampler = Timer(timeInterval: 1.0 / 120, repeats: true) { _ in
            let frame = list.layer.presentation()?.frame ?? list.frame
            if frame != drawn { moved.insert("\(frame)") }
        }
        RunLoop.main.add(sampler, forMode: .common)
        let hidden = expectation(forNotification: UIResponder.keyboardDidHideNotification, object: nil)
        XCTAssertTrue(fixture.search.bindEditor().resignFirstResponder())
        wait(for: [hidden], timeout: 15)
        fixture.settle("the keys are down")
        sampler.invalidate()
        XCTAssertEqual(moved, [], "the list keeps its frame \(drawn) as the keys go down")
        try check("with the keys down", keys: false)
    }

    /// In the detail column the results' title is large, as a page's level-1 heading is (LLP 1141.001 D7), and their
    /// list is their controller's content scroll view on its top edge, so UIKit collapses the title as the list scrolls
    /// and opens it again at the list's top. In a regular-width column UIKit (iOS 27) slides the large title up out of
    /// the bar and shows no inline title, as it does over a table view controller's table.
    func testTheResultsLargeTitleCollapsesAsTheirListScrolls() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit presents a search only in a window scene") }
        guard unfolded(scene) else { throw missing("hinge", "the results show in the detail column of the unfolded display") }
        let fixture = try boot(regular: true, fullScreen: true, detailSearch: true)
        let keys = expectation(forNotification: UIResponder.keyboardDidShowNotification, object: nil)
        try fixture.openQuery("Fuji")
        wait(for: [keys], timeout: 15)
        fixture.settle("the keys and the results are in place")
        let window = try XCTUnwrap(window), results = try XCTUnwrap(fixture.search.results)
        let detail = fixture.split.detail, list = try XCTUnwrap(try fixture.node("results-list").scrollView)
        let title = try XCTUnwrap(results.navigationItem.title)
        // The bar's inline title is set in the headline style; its large title is larger
        let inline = UIFont.preferredFont(forTextStyle: .headline, compatibleWith: detail.navigationBar.traitCollection).pointSize
        func shown() -> [CGFloat] { visibleTitleSizes(title, in: detail.view, window: window) }
        func large() -> Bool { shown().contains { $0 > inline } }
        func facts() -> String {
            "titles in sight at \(shown()) points (inline \(inline)), mode \(results.navigationItem.largeTitleDisplayMode.rawValue), top edge "
                + "\(results.contentScrollView(for: .top).map { String(describing: type(of: $0)) } ?? "none"), offset \(list.contentOffset.y), "
                + "insets \(list.adjustedContentInset). \(fixture.searchFacts)"
        }
        XCTAssertTrue(detail.topViewController === results, facts())
        XCTAssertTrue(results.contentScrollView(for: .top) === list, facts())
        waitFor("the title shows large over the results' top", facts: facts) { large() }
        // UIKit moves the title along a scroll it animates or a finger makes, not a jump to an offset
        let top = list.contentOffset
        list.setContentOffset(CGPoint(x: top.x, y: top.y + 200), animated: true)
        waitFor("the large title leaves as the results scroll", facts: facts) { !large() }
        list.setContentOffset(top, animated: true)
        waitFor("the title opens again at the results' top", facts: facts) { large() }
    }

    func testTheResultsInsetFollowsTheirTitleOnTheDragAfterBack() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit presents search in a window scene") }
        guard unfolded(scene) else { throw missing("hinge", "the results show in the detail column of the unfolded display") }
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "the title collapses from a UIKit drag in the hosted app")
        }
        let fixture = try boot(regular: true, fullScreen: true, detailSearch: true)
        try fixture.navigate("/no-back")
        let keys = expectation(forNotification: UIResponder.keyboardDidShowNotification, object: nil)
        try fixture.openQuery("a")
        wait(for: [keys], timeout: 15)
        let window = try XCTUnwrap(window), results = try XCTUnwrap(fixture.search.results)
        let detail = fixture.split.detail, view = try XCTUnwrap(results.view)
        let list = try XCTUnwrap(try fixture.node("results-list").scrollView)
        let title = try XCTUnwrap(results.navigationItem.title)
        let inline = UIFont.preferredFont(forTextStyle: .headline, compatibleWith: detail.navigationBar.traitCollection).pointSize
        let touch = try TouchRunner(self)
        list.keyboardDismissMode = .onDrag
        touch.waitForWindow(window)

        func largeTitleIsVisible() -> Bool { visibleTitleSizes(title, in: detail.view, window: window).contains { $0 > inline } }
        func scrollIsAtRest() -> Bool { !list.isTracking && !list.isDragging && !list.isDecelerating && !fixture.agent.nativeInFlight() }
        func facts() -> String {
            "title visible \(largeTitleIsVisible()), offset \(list.contentOffset.y), top inset \(list.adjustedContentInset.top), "
                + "top safe area \(view.safeAreaInsets.top), top controller \(String(describing: detail.topViewController)). \(fixture.searchFacts)"
        }
        func drag(up points: CGFloat, above bottom: CGFloat) throws {
            let frame = list.convert(list.bounds, to: window)
            // Start above the floating field, which sits above the keyboard's top edge
            let start = CGPoint(x: frame.midX, y: min(frame.midY, bottom - 85))
            let end = CGPoint(x: start.x, y: start.y - points)
            var request = try TouchRunner.aim(start, in: window)
            request["op"] = "drag"
            request["to"] = [end.x, end.y]
            request["screenTo"] = try TouchRunner.aim(end, in: window)["screen"]
            request["press"] = 0.05
            request["velocity"] = 350
            request["hold"] = 0.45
            XCTAssertEqual(try touch.ask(request)["done"] as? Bool, true, facts())
        }
        func tapUIKit(_ element: [String: Any]) throws {
            let frame = try XCTUnwrap(element["frame"] as? [Double])
            let center = CGPoint(x: frame[0] + frame[2] / 2, y: frame[1] + frame[3] / 2)
            var request = try TouchRunner.aim(scene.coordinateSpace.convert(center, from: window.screen.coordinateSpace), in: window)
            request["op"] = "tap"
            XCTAssertEqual(try touch.ask(request)["done"] as? Bool, true, facts())
        }

        waitFor("the large title is visible over the active results", facts: facts) {
            detail.topViewController === results && results.contentScrollView(for: .top) === list && largeTitleIsVisible()
        }
        let expandedTop = view.safeAreaInsets.top
        try drag(up: 95, above: try XCTUnwrap(fixture.session.presenter.keyboardTop))
        waitFor("the title collapses and the results and keyboard come to rest", cap: 8, facts: facts) {
            !largeTitleIsVisible() && view.safeAreaInsets.top < expandedTop - 0.5 && scrollIsAtRest()
                && fixture.session.presenter.keyboardTop == nil
        }

        let rows = try fixture.touchTree(touch)
        let result = try XCTUnwrap(rows.first { $0["identifier"] as? String == "result-b" }, "\(facts()), touch tree \(rows)")
        try tapUIKit(result)
        waitFor("the chosen result covers the search", facts: facts) { detail.topViewController is RouteController && !fixture.agent.nativeInFlight() }
        let chrome = try fixture.touchTree(touch)
        let back = try XCTUnwrap(chrome.first { $0["identifier"] as? String == "BackButton" || $0["label"] as? String == "Back" },
                                "\(facts()), touch tree \(chrome)")
        try tapUIKit(back)
        waitFor("Back restores the large title over the same results", facts: facts) {
            detail.topViewController === results && largeTitleIsVisible() && scrollIsAtRest()
        }

        let returnedOffset = list.contentOffset.y
        try drag(up: 155, above: window.bounds.maxY)
        waitFor("the next drag collapses the title and the list comes to rest", facts: facts) {
            !largeTitleIsVisible() && view.safeAreaInsets.top < expandedTop - 0.5 && list.contentOffset.y > returnedOffset && scrollIsAtRest()
        }
        XCTAssertEqual(list.adjustedContentInset.top, view.safeAreaInsets.top, accuracy: 0.5, facts())
    }

    /// The point sizes of the title's labels that are visible inside their ancestor views' clips.
    private func visibleTitleSizes(_ title: String, in root: UIView, window: UIWindow) -> [CGFloat] {
        var sizes: [CGFloat] = [], pending: [(view: UIView, clip: CGRect)] = [(root, window.bounds)]
        while let (view, clip) = pending.popLast() {
            guard !view.isHidden, view.alpha > 0.01 else { continue }
            let frame = view.convert(view.bounds, to: window)
            if let label = view as? UILabel, label.text == title, clip.intersects(frame) { sizes.append(label.font.pointSize) }
            pending += view.subviews.map { ($0, view.clipsToBounds ? clip.intersection(frame) : clip) }
        }
        return sizes
    }

    /// The route that holds a paired search keeps its own list at its foot while the results show, as with none: UIKit's
    /// results controller holds the results' root out of the route, so the route's list still runs to the route's foot
    /// under the bottom band, the band its inset, and under `resizes-visual` the keys going down change that inset, never
    /// its frame.
    func testAPairedSearchsRouteKeepsItsListAtItsFootWhileTheResultsShow() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search and its keyboard in a window scene") }
        let fixture = try boot(regular: true, detailSearch: true)
        try fixture.navigate("/visual")
        let window = try XCTUnwrap(window)
        let route = fixture.list, books = try fixture.node("books"), list = try XCTUnwrap(books.scrollView)
        func screen(_ v: UIView) -> CGRect { v.convert(v.bounds, to: window) }
        func check(_ moment: String, file: StaticString = #filePath, line: UInt = #line) {
            let foot = screen(route.view).maxY, facts = "\(moment): list \(screen(list)), route \(screen(route.view)), route safe area "
                + "\(route.view.safeAreaInsets), insets \(list.adjustedContentInset), edge scroller \(route.edgeScroll?.props["testId"] ?? "none"), "
                + "books box \(screen(books)), route node \(screen(route.node)) padding \(String(describing: route.node.kernelPadding)) content box \(route.node.contentBox()), "
                + "cover \(String(describing: fixture.host.covers[route.node.id])), books cover \(String(describing: fixture.host.covers[books.id])), "
                + "policy \(fixture.session.presenter.keyboardPolicy). \(fixture.searchFacts)"
            XCTAssertTrue(route.edgeScroll === books, "the route's list takes its foot. \(facts)", file: file, line: line)
            XCTAssertEqual(screen(list).maxY, foot, accuracy: 0.5, "the route's list runs to its foot. \(facts)", file: file, line: line)
            XCTAssertGreaterThanOrEqual(list.adjustedContentInset.bottom, route.view.safeAreaInsets.bottom - 0.5, "the band is its inset. \(facts)", file: file, line: line)
        }
        check("before the search")
        let shown = expectation(forNotification: UIResponder.keyboardDidShowNotification, object: nil)
        try fixture.openQuery("Fuji")
        wait(for: [shown], timeout: 15)
        fixture.settle("the keys and the results are in place")
        XCTAssertTrue(try XCTUnwrap(fixture.search.results).visible, "the results show. \(fixture.searchFacts)")
        check("with the results and the keys up")

        let drawn = list.layer.presentation()?.frame ?? list.frame
        var moved: Set<String> = []
        let sampler = Timer(timeInterval: 1.0 / 120, repeats: true) { _ in
            let frame = list.layer.presentation()?.frame ?? list.frame
            if frame != drawn { moved.insert("\(frame)") }
        }
        RunLoop.main.add(sampler, forMode: .common)
        let hidden = expectation(forNotification: UIResponder.keyboardDidHideNotification, object: nil)
        XCTAssertTrue(fixture.search.bindEditor().resignFirstResponder())
        wait(for: [hidden], timeout: 15)
        fixture.settle("the keys are down")
        sampler.invalidate()
        XCTAssertEqual(moved, [], "the route's list keeps its frame \(drawn) as the keys go down")
        check("with the results and the keys down")
    }

    /// The visible fallback list, the route's own list while a paired search's results hide,
    /// takes the paired search rule (LLP 1123, "Paired search"): the route keeps its size, so its list still runs to
    /// the route's foot, and the list's inset, not its frame, clears the keys and the field.
    func testTheFallbackListRunsToItsFootAndItsInsetClearsTheKeys() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search and its keyboard in a window scene") }
        let fixture = try boot(regular: true, detailSearch: true)
        try fixture.navigate("/visual")
        let window = try XCTUnwrap(window)
        let route = fixture.list, list = try XCTUnwrap(try fixture.node("books").scrollView)
        func screen(_ v: UIView) -> CGRect { v.convert(v.bounds, to: window) }
        let shown = expectation(forNotification: UIResponder.keyboardDidShowNotification, object: nil)
        try fixture.openQuery("")
        wait(for: [shown], timeout: 15)
        fixture.settle("the keys are up over the list")
        XCTAssertNotEqual(fixture.search.results?.visible, true, "no query shows no results. \(fixture.searchFacts)")
        let top = try XCTUnwrap(fixture.session.presenter.keyboardTop)
        waitFor("the list runs to the route's foot and its inset clears the keys", facts: {
            "list \(screen(list)), route \(screen(route.view)), inset \(list.adjustedContentInset), keys at \(top). \(fixture.searchFacts)"
        }) {
            abs(screen(list).maxY - screen(route.view).maxY) < 0.5 && screen(list).maxY - list.adjustedContentInset.bottom <= top + 0.5
        }
    }

    /// Under the default `resizes-content` policy, a paired search in the sidebar leaves the detail column on its own
    /// D7 rule while the results hide (LLP 1123 D3, D7, "Paired search"): a bottom-anchored child in the detail rises
    /// above the keys during UIKit's keyboard animation and returns on hide, the detail scroller keeps drawing to the
    /// route's foot with its inset clearing the keys, and a bottom-anchored child in the sidebar stays at its resting
    /// place because the sidebar keeps the paired-search rule.
    func testDetailContentRootShortensAndAnimatesWithTheKeysUnderPairedSidebarSearch() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit presents search and its keyboard in a window scene") }
        guard unfolded(scene) else { throw missing("hinge", "the scene must be the unfolded display's") }
        let fixture = try boot(regular: true, fullScreen: true, detailSearch: true)
        try fixture.navigate("/long-detail")
        try fixture.navigate("/book/a")
        let window = try XCTUnwrap(window)
        let detail = try XCTUnwrap(fixture.split.detail.topViewController as? RouteController)
        let footer = try fixture.node("detail-footer")
        let sidebarFooter = try fixture.node("sidebar-footer")
        let detailScroll = try XCTUnwrap(try fixture.node("detail-scroll").scrollView)
        let sidebar = fixture.list
        func screen(_ v: UIView) -> CGRect { v.convert(v.bounds, to: window) }
        func presented(_ view: UIView) -> CGRect {
            guard let p = view.layer.presentation(), let w = window.layer.presentation() else { return screen(view) }
            return p.convert(p.bounds, to: w)
        }
        XCTAssertEqual(fixture.session.presenter.keyboardPolicy, "resizes-content")
        let restingFooterBottom = screen(footer).maxY
        let restingSidebarFooterBottom = screen(sidebarFooter).maxY
        XCTAssertEqual(restingFooterBottom, screen(detail.view).maxY - detail.view.safeAreaInsets.bottom - 16, accuracy: 1,
                       "at rest the detail footer sits 16pt above the route's safe foot")
        XCTAssertEqual(restingSidebarFooterBottom, screen(sidebar.view).maxY - sidebar.view.safeAreaInsets.bottom - 16, accuracy: 1,
                       "at rest the sidebar footer sits 16pt above the sidebar's safe foot")

        var riseBeforeDidShow: [CGFloat] = [], keysUp = false
        let up = NotificationCenter.default.addObserver(forName: UIResponder.keyboardDidShowNotification, object: nil, queue: .main) { _ in keysUp = true }
        defer { NotificationCenter.default.removeObserver(up) }
        let riseSampler = SearchFrameSampler {
            if !keysUp { riseBeforeDidShow.append(presented(footer).maxY) }
        }
        defer { riseSampler.stop() }
        fixture.search.controller.isActive = true
        XCTAssertTrue(fixture.search.bindEditor().becomeFirstResponder())
        waitFor("the keys rise", cap: 15) { keysUp && !fixture.agent.nativeInFlight() }
        riseSampler.stop()
        fixture.settle("the keys are up with no query")
        XCTAssertNotEqual(fixture.search.results?.visible, true, "no query shows no results. \(fixture.searchFacts)")
        let top = try XCTUnwrap(fixture.session.presenter.keyboardTop)
        let targetFooterBottom = top - 16
        let riseFacts = "rest \(restingFooterBottom), keys top \(top), footer \(screen(footer)), sidebarFooter \(screen(sidebarFooter)), "
            + "detail \(screen(detail.view)), beforeDidShow \(riseBeforeDidShow.map { Int($0.rounded()) })"
        XCTAssertLessThan(top, restingFooterBottom - 80, "the keyboard covers the detail column. \(riseFacts)")
        XCTAssertEqual(screen(footer).maxY, targetFooterBottom, accuracy: 1, "the detail footer rises above the keyboard. \(riseFacts)")
        XCTAssertTrue(riseBeforeDidShow.contains { $0 > targetFooterBottom + 10 && $0 < restingFooterBottom - 10 },
                      "the detail footer animates upward during UIKit's keyboard show instead of jumping after it rests. \(riseFacts)")
        let sidebarOrdinaryBottom = screen(fixture.split.list.view).maxY - fixture.split.list.view.safeAreaInsets.bottom
        XCTAssertEqual(screen(sidebarFooter).maxY, sidebarOrdinaryBottom - 16, accuracy: 1,
                       "the sidebar footer stays at the sidebar's ordinary safe foot under the paired-search rule. \(riseFacts)")
        XCTAssertGreaterThan(screen(sidebarFooter).maxY, top + 100,
                             "the sidebar footer does not shorten above the keyboard under the paired-search rule. \(riseFacts)")
        XCTAssertEqual(screen(detailScroll).maxY, screen(detail.view).maxY, accuracy: 0.5,
                       "the detail scroller still reaches to the route's foot under the keys. \(riseFacts)")
        let maxOffset = max(-detailScroll.adjustedContentInset.top, detailScroll.contentSize.height + detailScroll.adjustedContentInset.bottom - detailScroll.bounds.height)
        detailScroll.setContentOffset(CGPoint(x: detailScroll.contentOffset.x, y: maxOffset), animated: false)
        detailScroll.layoutIfNeeded()
        let lastLine = try fixture.node("line-39")
        XCTAssertLessThanOrEqual(screen(lastLine).maxY, top + 1, "the last detail line scrolls clear above the keys. \(riseFacts)")

        var hideBeforeDidHide: [CGFloat] = [], keysDown = false
        let down = NotificationCenter.default.addObserver(forName: UIResponder.keyboardDidHideNotification, object: nil, queue: .main) { _ in keysDown = true }
        defer { NotificationCenter.default.removeObserver(down) }
        let hideSampler = SearchFrameSampler {
            if !keysDown { hideBeforeDidHide.append(presented(footer).maxY) }
        }
        defer { hideSampler.stop() }
        fixture.search.controller.isActive = false
        waitFor("the keys hide", cap: 15) { keysDown && !fixture.agent.nativeInFlight() }
        hideSampler.stop()
        fixture.settle("search closes and the detail restores")
        let hideFacts = "rest \(restingFooterBottom), keys top \(top), footer \(screen(footer)), "
            + "beforeDidHide \(hideBeforeDidHide.map { Int($0.rounded()) })"
        XCTAssertEqual(screen(footer).maxY, restingFooterBottom, accuracy: 1, "the detail footer returns to its resting place. \(hideFacts)")
        XCTAssertTrue(hideBeforeDidHide.contains { $0 > targetFooterBottom + 10 && $0 < restingFooterBottom - 10 },
                      "the detail footer animates downward during UIKit's keyboard hide instead of jumping after it rests. \(hideFacts)")
    }

    /// Under `resizes-content`, an inspector column beside the detail also takes D7's keyboard clearance when the
    /// overlaid sidebar's paired search raises the keyboard with results hidden (LLP 1123 D3, D7).
    func testInspectorContentRootShortensToTheKeysUnderPairedSidebarSearch() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit presents search and its keyboard in a window scene") }
        guard unfolded(scene) else { throw missing("hinge", "the scene must be the unfolded display's") }
        guard #available(iOS 26.0, *) else { throw XCTSkip("the inspector's column is iOS 26's") }
        let fixture = try boot(regular: true, fullScreen: true, detailSearch: true)
        try fixture.navigate("/book/a")
        try fixture.navigate("/inspect")
        let window = try XCTUnwrap(window)
        fixture.split.controller.show(.primary)
        waitFor("the overlaid sidebar exposes search beside the inspector", facts: { fixture.searchFacts }) {
            fixture.split.showsList && fixture.split.controller.transitionCoordinator == nil
        }
        fixture.settle("the overlaid sidebar settles")
        let inspectorRoute = try XCTUnwrap(fixture.split.inspector?.topViewController as? RouteController)
        let inspectorFooter = try fixture.node("inspector-footer")
        func screen(_ v: UIView) -> CGRect { v.convert(v.bounds, to: window) }
        let restingFooterBottom = screen(inspectorFooter).maxY
        XCTAssertEqual(restingFooterBottom, screen(inspectorRoute.view).maxY - inspectorRoute.view.safeAreaInsets.bottom - 16, accuracy: 1,
                       "at rest the inspector footer sits 16pt above the inspector's safe foot")
        let shown = expectation(forNotification: UIResponder.keyboardDidShowNotification, object: nil)
        try fixture.openQuery("")
        wait(for: [shown], timeout: 15)
        fixture.settle("the keys are up beside the inspector")
        let top = try XCTUnwrap(fixture.session.presenter.keyboardTop)
        XCTAssertLessThan(top, restingFooterBottom - 80, "the keyboard covers the inspector column")
        XCTAssertEqual(screen(inspectorFooter).maxY, top - 16, accuracy: 1,
                       "the inspector footer rises above the keyboard: footer \(screen(inspectorFooter)), keys \(top)")
    }

    /// Paired-search fallback applies only to the split's visible search owner at the top of `split.list` while
    /// results hide, in both `pairedFallback(in:)` and `RouteController.fitContentViewport(in:)`, and never to the
    /// detail column, an inspector, a modal sheet, a compact detail, or a covered search owner.
    func testPairedFallbackAppliesOnlyToTheVisibleSearchOwnerAndItsPageViewport() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "UIKit presents search and its keyboard in a window scene") }
        let fixture = try boot(regular: true, detailSearch: true)
        try fixture.navigate("/tip")
        let window = try XCTUnwrap(window)
        let owner = fixture.list
        let detail = try XCTUnwrap(fixture.split.detail.topViewController as? RouteController)
        let shown = expectation(forNotification: UIResponder.keyboardDidShowNotification, object: nil)
        try fixture.openQuery("")
        wait(for: [shown], timeout: 15)
        fixture.settle("the keys are up with no query")
        XCTAssertNotEqual(fixture.search.results?.visible, true, fixture.searchFacts)

        // Expanded split: search owner takes paired fallback; detail does not, and its page viewport gets no
        // double clearance under resizes-content or phantom sidebar bar clearance under resizes-visual.
        XCTAssertNotNil(fixture.host.pairedFallback(in: owner.surface), "visible search owner takes paired fallback")
        XCTAssertNil(fixture.host.pairedFallback(in: detail.surface), "detail column never takes paired fallback")

        detail.usesPageViewport = true
        detail.mount()
        detail.fitContentViewport()
        XCTAssertEqual(try XCTUnwrap(detail.contentViewport).contentInset.bottom, 0, accuracy: 0.5,
                       "resizes-content detail page viewport gets no paired-fallback double clearance")

        try fixture.navigate("/visual")
        fixture.settle("switched to resizes-visual")
        owner.fitContentViewport()
        XCTAssertEqual(try XCTUnwrap(owner.contentViewport).contentInset.bottom, 0, accuracy: 0.5,
                       "search owner's page viewport skips visual inset while paired fallback defers to its list")
        // Results beside the sidebar leave it the paired search's owner: its page viewport takes no keyboard inset of
        // its own over the one its list takes
        try fixture.openQuery("Fuji")
        XCTAssertTrue(fixture.search.results?.visible == true && fixture.search.results?.coversList != true, fixture.searchFacts)
        owner.fitContentViewport()
        XCTAssertEqual(try XCTUnwrap(owner.contentViewport).contentInset.bottom, 0, accuracy: 0.5,
                       "search owner's page viewport takes no second keyboard inset while results show beside it")
        try fixture.openQuery("")
        detail.fitContentViewport()
        XCTAssertEqual(try XCTUnwrap(detail.contentViewport).contentInset.bottom, 0, accuracy: 0.5,
                       "resizes-visual detail page viewport gets no sidebar search-bar inset")

        // When a field inside detail itself owns the keyboard under resizes-visual, detail still takes its normal
        // resizes-visual page-viewport inset even while the sidebar search stays active.
        let field = UITextField(frame: CGRect(x: 16, y: 16, width: 120, height: 32))
        detail.surface.addSubview(field)
        defer { field.removeFromSuperview() }
        XCTAssertTrue(field.becomeFirstResponder())
        if !fixture.search.controller.isActive { fixture.search.controller.isActive = true }
        fixture.settle("detail field owns keyboard")
        XCTAssertTrue(fixture.session.presenter.ownsKeyboard(in: detail.surface))
        detail.fitContentViewport()
        let top = try XCTUnwrap(fixture.session.presenter.keyboardTop)
        let allocation = fixture.session.presenter.owners.block(in: detail.surface)
        let keys = detail.surface.convert(CGPoint(x: 0, y: top), from: window).y
        XCTAssertEqual(try XCTUnwrap(detail.contentViewport).contentInset.bottom, min(allocation.height, max(0, allocation.maxY - keys)), accuracy: 1,
                       "detail's own editor keeps the keys' resizes-visual clearance, without the sidebar's search field, while sidebar search is active")
        field.resignFirstResponder()
        field.removeFromSuperview()
        try fixture.navigate("/layout")
        fixture.search.controller.isActive = true
        XCTAssertTrue(fixture.search.bindEditor().becomeFirstResponder())
        fixture.settle("restored resizes-content with sidebar search active")

        // Inspector beside detail with overlaid sidebar: never takes paired fallback or page-viewport overlap.
        if #available(iOS 26.0, *) {
            try fixture.navigate("/inspect")
            fixture.split.controller.show(.primary)
            waitFor("overlaid sidebar exposes search beside inspector", facts: { fixture.searchFacts }) {
                fixture.split.showsList && fixture.split.controller.transitionCoordinator == nil
            }
            if !fixture.search.controller.isActive { fixture.search.controller.isActive = true }
            XCTAssertTrue(fixture.search.bindEditor().becomeFirstResponder())
            waitFor("the keys are up beside the inspector", facts: { fixture.searchFacts }) { fixture.session.presenter.keyboardTop != nil }
            fixture.settle("overlaid sidebar active beside inspector")
            let inspector = try XCTUnwrap(fixture.split.inspector?.topViewController as? RouteController)
            XCTAssertNotNil(fixture.host.pairedFallback(in: owner.surface), "precondition: sidebar search owner still takes paired fallback")
            XCTAssertNil(fixture.host.pairedFallback(in: inspector.surface), "inspector never takes paired fallback")
            inspector.usesPageViewport = true
            inspector.mount()
            inspector.fitContentViewport()
            XCTAssertEqual(try XCTUnwrap(inspector.contentViewport).contentInset.bottom, 0, accuracy: 0.5,
                           "inspector page viewport gets no paired-fallback overlap")
            try fixture.navigate("/tip")
            if !fixture.search.controller.isActive { fixture.search.controller.isActive = true }
            fixture.settle("returned to detail after inspector")
        }

        // Modal sheet over the split: neither the sheet nor the covered search owner takes paired fallback.
        try fixture.navigate("/sheet")
        let sheet = try XCTUnwrap(fixture.host.modalNavigation?.topViewController as? RouteController)
        XCTAssertNil(fixture.host.pairedFallback(in: sheet.surface), "modal sheet never takes paired fallback")
        XCTAssertNil(fixture.host.pairedFallback(in: owner.surface), "modal sheet suspends the sidebar's paired fallback")
        try fixture.navigate("/tip")
        if !fixture.search.controller.isActive { fixture.search.controller.isActive = true }
        fixture.settle("dismissed sheet")

        // Compact split: nested detail and covered search owner take none; visible compact list takes paired fallback.
        resize(regular: false)
        waitFor("compact split shows detail", facts: { fixture.splitFacts }) {
            fixture.split.controller.isCollapsed && fixture.split.nested
        }
        if !fixture.search.controller.isActive { fixture.search.controller.isActive = true }
        fixture.settle("compact detail settled")
        let compactDetail = try XCTUnwrap(fixture.split.detail.topViewController as? RouteController)
        XCTAssertNil(fixture.host.pairedFallback(in: compactDetail.surface), "compact detail never takes paired fallback")
        XCTAssertNil(fixture.host.pairedFallback(in: owner.surface), "covered compact search owner takes no paired fallback")

        try fixture.navigate("/")
        waitFor("compact split shows list", facts: { fixture.splitFacts }) {
            fixture.split.controller.isCollapsed && !fixture.split.nested
        }
        if !fixture.search.controller.isActive { fixture.search.controller.isActive = true }
        fixture.settle("compact list settled")
        XCTAssertNotNil(fixture.host.pairedFallback(in: owner.surface), "compact visible search owner takes paired fallback")

        // Route pushed onto split.list over searchOwner: ends paired fallback immediately even while searchOwner is still in the window.
        let pushed = UIViewController()
        fixture.split.list.pushViewController(pushed, animated: true)
        XCTAssertTrue(fixture.split.list.topViewController === pushed)
        XCTAssertTrue(owner.surface.window === window, "mid-push the departing search owner is still in the window")
        XCTAssertNil(fixture.host.pairedFallback(in: owner.surface), "pushing over search owner ends paired fallback immediately")
        fixture.split.list.popToRootViewController(animated: false)
    }

    /// Focusing a search field that kept its query brings its results back as they were, without animating their rows,
    /// as UIKit fades a search's results in (LLP 1127.000 D2): at each display frame until the keys are up and the list
    /// rests, each row and each view UIKit lays out in it (its background, its content) is drawn where it is laid out,
    /// never on its way from where an earlier layout put it, and the list and its rows end as wide and as far in as they were.
    func testAKeptQuerysResultsComeBackWithoutAnimatingTheirRows() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search and its keyboard in a window scene") }
        let fixture = try boot(regular: true, detailSearch: true)
        try fixture.navigate("/visual")
        let window = try XCTUnwrap(window)
        let shown = expectation(forNotification: UIResponder.keyboardDidShowNotification, object: nil)
        try fixture.openQuery("Fuji")
        wait(for: [shown], timeout: 15)
        fixture.settle("the keys and the results are in place")
        let list = try XCTUnwrap(try fixture.node("results-list").scrollView)
        func sides(_ view: UIView) -> [CGFloat] { let r = view.convert(view.bounds, to: window); return [r.minX, r.width] }
        func rowSides() -> Set<[CGFloat]> { Set(list.subviews.filter { $0 is UICollectionViewCell && !$0.isHidden }.map(sides)) }
        let before = (list: sides(list), rows: rowSides())
        fixture.search.controller.isActive = false
        fixture.settle("the search closes with its query kept")
        XCTAssertEqual(try fixture.value(), "Fuji", "the query stays. \(fixture.searchFacts)")
        func presented(_ view: UIView) -> CGRect {
            guard let p = view.layer.presentation(), let w = window.layer.presentation() else { return view.convert(view.bounds, to: window) }
            return p.convert(p.bounds, to: w)
        }
        func differ(_ a: CGRect, _ b: CGRect) -> Bool {
            abs(a.minX - b.minX) > 0.5 || abs(a.minY - b.minY) > 0.5 || abs(a.width - b.width) > 0.5 || abs(a.height - b.height) > 0.5
        }
        // Each display frame from the focus until the keys are up and the shown results have not moved for ten frames:
        // each row, its content view and the other views UIKit lays out in it and in them, drawn against laid out
        var rows = 0, contents = 0, others = 0, still = 0, keysUp = false, moving: [String] = [], parts: [String] = []
        var lastRows: [CGRect] = []
        let up = NotificationCenter.default.addObserver(forName: UIResponder.keyboardDidShowNotification, object: nil, queue: .main) { _ in keysUp = true }
        defer { NotificationCenter.default.removeObserver(up) }
        let start = CACurrentMediaTime()
        let sampler = SearchFrameSampler {
            let at = String(format: "%.3f", CACurrentMediaTime() - start)
            var animating = list.layer.animationKeys() != nil, shownRows: [CGRect] = []
            for case let cell as UICollectionViewCell in list.subviews where !cell.isHidden && cell.window != nil {
                rows += 1
                let shown = presented(cell), laid = cell.convert(cell.bounds, to: window)
                shownRows.append(laid)
                if differ(shown, laid) { moving.append("\(at) row \(Int(laid.minY)) drawn \(shown) laid \(laid)") }
                animating = animating || cell.layer.animationKeys() != nil
                for part in cell.subviews + cell.subviews.flatMap(\.subviews) {
                    // A part not yet committed has no presentation; it is compared from its first commit on
                    guard let shown = part.layer.presentation()?.frame else { continue }
                    if part === cell.contentView { contents += 1 } else { others += 1 }
                    animating = animating || part.layer.animationKeys() != nil
                    if differ(shown, part.frame) { parts.append("\(at) row \(Int(laid.minY)) \(part === cell.contentView ? "content" : String(describing: type(of: part))) drawn \(shown) laid \(part.frame)") }
                }
            }
            let rests = keysUp && !animating && !shownRows.isEmpty && fixture.search.results?.visible == true && !fixture.agent.nativeInFlight()
                && shownRows == lastRows
            still = rests ? still + 1 : 0
            lastRows = shownRows
        }
        XCTAssertTrue(fixture.search.bindEditor().becomeFirstResponder())
        waitFor("the keys are up and the shown results rest for ten frames", cap: 10) { still >= 10 }
        sampler.stop()
        XCTAssertGreaterThan(rows, 0, "rows were sampled. \(fixture.searchFacts)")
        XCTAssertGreaterThan(contents, rows / 2, "the rows' content views were compared as drawn")
        XCTAssertGreaterThan(others, 0, "the rows' backgrounds were compared as drawn")
        XCTAssertEqual(moving.count, 0, "rows drawn on their way at \(moving.count) of \(rows) samples: " + moving.prefix(12).joined(separator: "; "))
        XCTAssertEqual(parts.count, 0, "rows' backgrounds and contents drawn on their way at \(parts.count) samples: " + parts.prefix(6).joined(separator: "; "))
        XCTAssertEqual(sides(list), before.list, "the list comes back across the width it had")
        XCTAssertEqual(rowSides(), before.rows, "the rows come back as wide and as far in as they were")
    }

    /// Focusing again a search field that kept its query moves the rows of the route's own list once, to where they
    /// rest: at each display frame until the keys are up and the rows rest, a row never goes back the way it came, and
    /// once it has stopped (a frame's step of half a point or less) it does not jump on (a step of more than 2 points,
    /// which a frame the display skipped at the end of an ease does not reach); a fresh layout then leaves it there. Unfolded on the iPhone Duo the rows once rose partway with the field, stopped and then jumped the rest
    /// at the layout after UIKit's animation. The route keeps the keys out of its layout, as a UIKit sidebar's list keeps
    /// its frame under them.
    func testAKeptQuerysFocusMovesTheRoutesRowsOnceToWhereTheyRest() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search and its keyboard in a window scene") }
        let fixture = try boot(regular: true, detailSearch: true)
        try fixture.navigate("/keys-over-sidebar")
        let window = try XCTUnwrap(window)
        let shown = expectation(forNotification: UIResponder.keyboardDidShowNotification, object: nil)
        try fixture.openQuery("Fuji")
        wait(for: [shown], timeout: 15)
        fixture.settle("the keys and the results are in place")
        let hidden = expectation(forNotification: UIResponder.keyboardDidHideNotification, object: nil)
        fixture.search.controller.isActive = false
        wait(for: [hidden], timeout: 15)
        fixture.settle("the search closes with its query kept")
        XCTAssertEqual(try fixture.value(), "Fuji", "the query stays. \(fixture.searchFacts)")
        let collection = try XCTUnwrap(try fixture.node("books").scrollView as? UICollectionView, "the route's list is a grouped list")
        func presented(_ view: UIView) -> CGRect {
            guard let p = view.layer.presentation(), let w = window.layer.presentation() else { return view.convert(view.bounds, to: window) }
            return p.convert(p.bounds, to: w)
        }
        // Each row's top on screen as drawn, keyed by its index path
        func tops() -> [IndexPath: CGFloat] {
            Dictionary(collection.indexPathsForVisibleItems.compactMap { path in collection.cellForItem(at: path).map { (path, presented($0).minY) } }) { a, _ in a }
        }
        // Each display frame from the focus until the keys are up and the rows have not moved for ten frames
        var samples: [(at: String, tops: [IndexPath: CGFloat])] = [], still = 0, keysUp = false
        let up = NotificationCenter.default.addObserver(forName: UIResponder.keyboardDidShowNotification, object: nil, queue: .main) { _ in keysUp = true }
        defer { NotificationCenter.default.removeObserver(up) }
        let start = CACurrentMediaTime()
        let sampler = SearchFrameSampler {
            let now = tops()
            still = keysUp && !now.isEmpty && !fixture.agent.nativeInFlight() && now == samples.last?.tops ? still + 1 : 0
            samples.append((String(format: "%.3f", CACurrentMediaTime() - start), now))
        }
        XCTAssertTrue(fixture.search.bindEditor().becomeFirstResponder())
        waitFor("the keys are up and the route's rows rest for ten frames", cap: 10) { still >= 10 }
        sampler.stop()
        let rest = try XCTUnwrap(samples.last).tops
        XCTAssertFalse(rest.isEmpty, "the route's rows were sampled. \(fixture.searchFacts)")

        var again: [String] = [], reversals: [String] = [], direction: [IndexPath: CGFloat] = [:], stopped: Set<IndexPath> = []
        for (before, after) in zip(samples, samples.dropFirst()) {
            for (path, top) in after.tops {
                guard let was = before.tops[path] else { continue }
                let step = top - was
                guard abs(step) > 0.5 else {
                    if direction[path] != nil { stopped.insert(path) }
                    continue
                }
                if stopped.contains(path), abs(step) > 2 { again.append("\(after.at) row \(path.item) \(was) to \(top)") }
                if let way = direction[path], way * step < 0 { reversals.append("\(after.at) row \(path.item) \(was) to \(top)") }
                direction[path] = step
            }
        }
        let moved = rest.compactMap { path, top in samples.first?.tops[path].map { abs(top - $0) } }.max() ?? 0
        let facts = "moved up to \(moved) points over \(samples.count) frames. \(fixture.searchFacts)"
        XCTAssertEqual(again, [], "rows moved again after they had stopped. \(facts)")
        XCTAssertEqual(reversals, [], "rows went back the way they came. \(facts)")

        window.setNeedsLayout()
        window.layoutIfNeeded()
        fixture.settle("a fresh layout")
        let after = tops()
        for (path, top) in rest {
            guard let now = after[path] else { continue }
            XCTAssertEqual(now, top, accuracy: 0.5, "row \(path.item) stays where it rested. \(facts)")
        }
    }

    /// Results in the detail column clear the search field UIKit carries above the keys from the sidebar's bar: UIKit
    /// fits that field into the safe area of the sidebar's own views, not the detail's, so the results' list takes it
    /// into its inset, and its last row ends above the field.
    func testDetailResultsClearTheSearchFieldAboveTheKeys() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search and its keyboard in a window scene") }
        let fixture = try boot(regular: true, detailSearch: true)
        try fixture.navigate("/visual")
        let window = try XCTUnwrap(window)
        let shown = expectation(forNotification: UIResponder.keyboardDidShowNotification, object: nil)
        try fixture.openQuery("Fuji")
        wait(for: [shown], timeout: 15)
        fixture.settle("the keys and the results are in place")
        if let keys = KeyboardSampleIOS.existing(in: window)?.sample, !keys.frame.intersects(window.bounds) {
            throw XCTSkip("the simulator laid the keyboard out at \(keys.frame), outside this window \(window.bounds); run this class alone")
        }
        let results = try XCTUnwrap(fixture.search.results)
        XCTAssertTrue(results.parent === fixture.split.detail, fixture.searchFacts)
        let list = try XCTUnwrap(try fixture.node("results-list").scrollView)
        func screen(_ v: UIView) -> CGRect { v.convert(v.bounds, to: window) }
        let insets = list.adjustedContentInset
        list.setContentOffset(CGPoint(x: list.contentOffset.x, y: max(-insets.top, list.contentSize.height + insets.bottom - list.bounds.height)), animated: false)
        list.layoutIfNeeded()
        let row = try XCTUnwrap(list.subviews.filter { $0 is UICollectionViewCell && !$0.isHidden }.map(screen).max { $0.maxY < $1.maxY })
        let field = fixture.search.bindEditor(), drawn = screen(field)
        let chain = sequence(first: field as UIView, next: \.superview).prefix(8).map { "\(type(of: $0)) \(screen($0))" }.joined(separator: " < ")
        let keysTop = try XCTUnwrap(fixture.session.presenter.keyboardTop)
        let capsule = sequence(first: field.superview, next: { $0?.superview })
            .prefix(6)
            .compactMap { $0.map(screen) }
            .first { $0.height > drawn.height + 0.5 && $0.height < 3 * drawn.height && $0.maxY <= keysTop + 1 }
        let bottomEdge = screen(list).maxY - list.adjustedContentInset.bottom
        let clearance = keysTop - bottomEdge
        let facts = "last row \(row), bottom edge \(bottomEdge), field \(drawn), capsule \(String(describing: capsule)), keys top \(keysTop), clearance \(clearance), list \(screen(list)) "
            + "insets \(list.adjustedContentInset), field's views \(chain)"
        XCTAssertTrue(drawn.minX < row.maxX && drawn.maxX > row.minX, "the field lies over the results' column. \(facts)")
        XCTAssertLessThanOrEqual(bottomEdge, (capsule ?? drawn).minY + 0.5, "the list's bottom inset clears the field's glass capsule. \(facts)")
        XCTAssertGreaterThanOrEqual(bottomEdge, (capsule ?? drawn).minY - 12, "the list's bottom inset stays within 12 pt of the field's glass capsule. \(facts)")
        XCTAssertLessThanOrEqual(row.maxY, (capsule ?? drawn).minY + 0.5, "the last row ends above the field's glass capsule. \(facts)")
        XCTAssertTrue(field.subviews.allSatisfy { Bundle(for: type(of: $0)) != Bundle(for: HeaderSearch.self) },
                      "no Exact view is injected into UIKit's search text field. \(facts)")
    }

    /// The results' inset follows the field UIKit floats above the keys wherever UIKit moves it. Back from the background
    /// on an open iPhone Duo, UIKit first shows the field as wide as the sidebar and reaching past the keys' top, as it
    /// laid it out for the system's snapshots, then lifts and widens it above the keys on an animation of its own, with
    /// no layout of the session's views. No test can send its app to the background, so this one moves the view that
    /// holds the field as UIKit does: reaching past the keys' top, the field is not one the results clear, and above the
    /// keys at its full width it is again.
    func testDetailResultsFollowTheFieldAboveTheKeysWhereverUIKitMovesIt() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search and its keyboard in a window scene") }
        let fixture = try boot(regular: true, detailSearch: true)
        try fixture.navigate("/visual")
        let window = try XCTUnwrap(window)
        let shown = expectation(forNotification: UIResponder.keyboardDidShowNotification, object: nil)
        try fixture.openQuery("Fuji")
        wait(for: [shown], timeout: 15)
        fixture.settle("the keys and the results are in place")
        guard let keys = KeyboardSampleIOS.existing(in: window)?.sample, keys.frame.intersects(window.bounds) else {
            throw XCTSkip("the simulator laid the keyboard out outside this window \(window.bounds); run this class alone")
        }
        let field = fixture.search.bindEditor(), holder = try XCTUnwrap(field.superview)
        let list = try XCTUnwrap(try fixture.node("results-list").scrollView)
        func screen(_ v: UIView) -> CGRect { v.convert(v.bounds, to: window) }
        let wide = holder.frame, port = screen(list), sidebar = screen(try XCTUnwrap(fixture.split.list.viewIfLoaded))
        // The edge the results' rows scroll under at the bottom, on screen
        func edge() -> CGFloat { port.maxY - list.adjustedContentInset.bottom }
        func facts() -> String { "field \(screen(field)), list \(port) insets \(list.adjustedContentInset), keys \(keys.frame)" }
        XCTAssertLessThanOrEqual(edge(), screen(field).minY + 0.5, "the results clear the field. \(facts())")

        let lower = keys.frame.minY - field.bounds.height + 3 - screen(field).minY
        holder.frame = CGRect(x: wide.minX, y: wide.minY + lower, width: sidebar.width - 40, height: wide.height)
        waitFor("the results take only the keys with the field reaching past their top", cap: 5, facts: facts) {
            screen(field).maxY > keys.frame.minY + 1 && abs(edge() - keys.frame.minY) < 0.5
        }
        holder.frame = wide
        waitFor("the results clear the field above the keys again", cap: 5, facts: facts) {
            screen(field).maxY <= keys.frame.minY && edge() <= screen(field).minY + 0.5
        }
    }

    /// On the folded iPhone Duo the list a search covers keeps its rows as the search opens and closes: the results
    /// cover it and go, and its rows are drawn as they were, never laid out at another width or moving while the results
    /// fade.
    func testAFoldedListKeepsItsRowsAsItsSearchOpensAndCloses() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search and its keyboard in a window scene") }
        let fixture = try boot(fullScreen: true)
        try fixture.navigate("/visual")
        let window = try XCTUnwrap(window)
        let list = try XCTUnwrap(try fixture.node("books").scrollView)
        func screen(_ v: UIView) -> CGRect { v.convert(v.bounds, to: window) }
        func rows() -> [CGRect] { list.subviews.filter { $0 is UICollectionViewCell && !$0.isHidden }.map(screen).sorted { $0.minY < $1.minY } }
        func facts(_ moment: String) -> String {
            "\(moment): rows \(rows().map { "\(Int($0.minX))..\(Int($0.maxX))@\(Int($0.minY))" }), list \(screen(list)), list safe area \(list.safeAreaInsets), "
                + "route safe area \(fixture.list.view.safeAreaInsets), window \(window.bounds), traits \(window.traitCollection.horizontalSizeClass.rawValue)"
        }
        let before = rows(), atRest = facts("before")
        let shown = expectation(forNotification: UIResponder.keyboardDidShowNotification, object: nil)
        try fixture.openQuery("Fuji")
        wait(for: [shown], timeout: 15)
        fixture.settle("the keys and the results are in place")
        let during = facts("during")
        func presented(_ view: UIView) -> CGRect {
            guard let p = view.layer.presentation(), let w = window.layer.presentation() else { return screen(view) }
            return p.convert(p.bounds, to: w)
        }
        var moving: [String] = []
        let start = CACurrentMediaTime()
        let sampler = Timer(timeInterval: 1.0 / 120, repeats: true) { _ in
            for cell in list.subviews where cell is UICollectionViewCell && !cell.isHidden && cell.window != nil {
                let drawn = presented(cell), laid = screen(cell)
                if abs(drawn.minX - laid.minX) > 0.5 || abs(drawn.width - laid.width) > 0.5 || abs(drawn.minY - laid.minY) > 0.5 {
                    moving.append(String(format: "%.3f", CACurrentMediaTime() - start) + " drawn \(drawn) laid \(laid)")
                }
            }
        }
        RunLoop.main.add(sampler, forMode: .common)
        fixture.search.controller.isActive = false
        fixture.settle("the search closes")
        RunLoop.main.run(until: Date().addingTimeInterval(0.8))
        sampler.invalidate()
        let after = facts("after")
        XCTAssertEqual(rows().map(\.width), before.map(\.width), "the rows keep their width. \(atRest) | \(during) | \(after)")
        XCTAssertEqual(moving.count, 0, "rows drawn on their way at \(moving.count) samples: " + moving.prefix(3).joined(separator: "; ") + " | \(atRest) | \(during) | \(after)")
    }

    /// Closing compact search (for example on a folded iPhone Duo cover screen where UIKit briefly widens the vertical
    /// bar's safe area during search dismissal) never re-measures or animates the route's list rows to a different
    /// width: neither the leaf keyboard guide nor a transient safe-area callback lays out the split or route mid-close.
    func testClosingCompactSearchKeepsTheRoutesRowsAtTheirWidth() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else {
            throw missing("scene", "UIKit presents search and its keyboard in a window scene")
        }
        guard #available(iOS 26.0, *) else { throw XCTSkip("integrated search is available from iOS 26") }
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "build.mjs --test --ios starts the XCTest touch runner")
        }
        try closingCompactSearchKeepsRowWidth(queries: ["", "Fuji"])
    }

    @available(iOS 26.0, *)
    private func closingCompactSearchKeepsRowWidth(queries: [String]) throws {
        let fixture = try boot(fullScreen: true)
        let sceneWindow = try XCTUnwrap(window)
        let scene = try XCTUnwrap(sceneWindow.windowScene)
        try fixture.navigate("/cover-search")
        try fixture.navigate("/keys-over-sidebar")
        fixture.settle("the compact home route is settled")

        let books = try fixture.node("books")
        let collection = try XCTUnwrap(books.scrollView as? UICollectionView, "the route's list is a grouped list")
        let searchNode = try fixture.node("search")
        let resting = try XCTUnwrap(collection.visibleCells.sorted { $0.frame.minY < $1.frame.minY }.first).frame.width
        XCTAssertGreaterThan(resting, 0, "rows have a laid-out width before search opens")

        let touch = try TouchRunner(self)
        defer { touch.connection.cancel() }
        func closeButtonFrame() throws -> CGRect? {
            let elements = (try touch.ask(["op": "tree"])["elements"] as? [[String: Any]]) ?? []
            return elements.first {
                ["Button", "ToolbarButton"].contains($0["type"] as? String ?? "")
                    && ["close", "cancel"].contains(($0["label"] as? String ?? "").lowercased())
                    && $0["enabled"] as? Bool == true
            }.flatMap { el -> CGRect? in
                guard let f = el["frame"] as? [Double], f.count == 4 else { return nil }
                return CGRect(x: f[0], y: f[1], width: f[2], height: f[3])
            }
        }

        for query in queries {
            let shown = expectation(forNotification: UIResponder.keyboardDidShowNotification, object: nil)
            XCTAssertNil(fixture.agent.tap(["id": Int(searchNode.id)])["error"], fixture.searchFacts)
            wait(for: [shown], timeout: 15)
            waitFor("search opens", facts: { fixture.searchFacts }) { fixture.search.controller.isActive }
            fixture.settle("search is open")
            if !query.isEmpty {
                XCTAssertNil(fixture.agent.type(["id": Int(searchNode.id), "text": query])["error"], fixture.searchFacts)
                fixture.settle("query is delivered")
            }

            var samples = 0, still = 0, keysDown = false
            var deviations: [String] = []
            let down = NotificationCenter.default.addObserver(forName: UIResponder.keyboardDidHideNotification, object: nil, queue: .main) { _ in keysDown = true }
            defer { NotificationCenter.default.removeObserver(down) }
            let start = CACurrentMediaTime()
            let sampler = SearchFrameSampler {
                let at = String(format: "%.3f", CACurrentMediaTime() - start)
                var animating = false
                for cell in collection.visibleCells where !cell.isHidden && cell.window != nil {
                    samples += 1
                    let laid = cell.frame.width
                    let shownWidth = cell.layer.presentation()?.frame.width ?? laid
                    if abs(laid - resting) > 0.5 || abs(shownWidth - resting) > 0.5 {
                        deviations.append("\(at) laid \(String(format: "%.1f", laid)) drawn \(String(format: "%.1f", shownWidth)) rest \(String(format: "%.1f", resting)) anim \(cell.layer.animationKeys() ?? [])")
                    }
                    animating = animating || cell.layer.animationKeys() != nil
                }
                let rests = keysDown && !fixture.search.controller.isActive && !animating && !fixture.agent.nativeInFlight()
                still = rests ? still + 1 : 0
            }
            if let btn = try closeButtonFrame() {
                let point = scene.coordinateSpace.convert(CGPoint(x: btn.midX, y: btn.midY), from: sceneWindow.screen.coordinateSpace)
                var request = try TouchRunner.aim(point, in: sceneWindow)
                request["op"] = "tap"
                XCTAssertEqual(try touch.ask(request)["done"] as? Bool, true, "tapping native Close button \(btn)")
            } else {
                fixture.search.controller.isActive = false
            }
            waitFor("search closes and rows rest for ten frames", cap: 10, facts: { fixture.searchFacts }) { still >= 10 }
            sampler.stop()

            XCTAssertGreaterThan(samples, 0, "rows were sampled during search close (query='\(query)')")
            XCTAssertEqual(deviations, [], "rows changed width while closing search (query='\(query)'): " + deviations.prefix(10).joined(separator: "; "))
        }
    }

    /// Opening search in an expanded split hides the sidebar's navigation bar and slides the sidebar's first row up
    /// smoothly across intermediate frames rather than jumping in one frame (#3726, LLP 1123 D13, D14).
    func testSidebarListSlidesSmoothlyWhenSearchHidesTheNavigationBar() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search in a window scene") }
        let fixture = try boot(regular: true, detailSearch: true)
        try fixture.navigate("/keys-over-sidebar")
        let window = try XCTUnwrap(window)
        // Warm UIKit's search and keyboard daemon once before measuring the open transition
        let warmUp = expectation(forNotification: UIResponder.keyboardDidShowNotification, object: nil)
        XCTAssertTrue(fixture.search.bindEditor().becomeFirstResponder())
        wait(for: [warmUp], timeout: 15)
        fixture.settle("search warmed up")
        let warmDown = expectation(forNotification: UIResponder.keyboardDidHideNotification, object: nil)
        fixture.search.controller.isActive = false
        wait(for: [warmDown], timeout: 15)
        fixture.settle("search closed before measuring")

        let collection = try XCTUnwrap(try fixture.node("books").scrollView as? UICollectionView, "the sidebar list is a grouped list")
        func firstRowY() -> CGFloat? {
            guard let cell = collection.cellForItem(at: IndexPath(item: 0, section: 0)) else { return nil }
            if let p = cell.layer.presentation(), let w = window.layer.presentation() {
                return p.convert(p.bounds, to: w).minY
            }
            return cell.convert(cell.bounds, to: window).minY
        }
        let startY = try XCTUnwrap(firstRowY(), "first sidebar cell is visible before search")
        var ys: [CGFloat] = [startY], moved = false, still = 0, keysUp = false
        let up = NotificationCenter.default.addObserver(forName: UIResponder.keyboardDidShowNotification, object: nil, queue: .main) { _ in keysUp = true }
        defer { NotificationCenter.default.removeObserver(up) }
        let sampler = SearchFrameSampler {
            if let y = firstRowY() {
                if abs(y - startY) > 1 { moved = true }
                let same = ys.last.map { abs($0 - y) <= 0.1 } ?? false
                still = moved && keysUp && fixture.search.controller.isActive && !fixture.agent.nativeInFlight() && same ? still + 1 : 0
                ys.append(y)
            }
        }
        defer { sampler.stop() }
        XCTAssertTrue(fixture.search.bindEditor().becomeFirstResponder())
        waitFor("search opens and sidebar rows rest for ten frames", cap: 10, facts: { fixture.searchFacts }) { still >= 10 }
        sampler.stop()

        let endY = try XCTUnwrap(ys.last)
        XCTAssertLessThan(endY, startY - 10, "sidebar rows moved up when the navigation bar hid (start=\(startY), end=\(endY))")
        let intermediates = Set(ys.filter { $0 < startY - 1 && $0 > endY + 1 }.map { ($0 * 2).rounded() / 2 })
        XCTAssertGreaterThanOrEqual(intermediates.count, 2, "sidebar rows slide across intermediate frames (start=\(startY), end=\(endY), samples=\(ys.prefix(30)))")
    }

    /// Layouts of `HeaderSearchResults` that change nothing they sample tell the runner nothing, and a change of what they
    /// sample is told. The layouts start once the keys rest, so no fit of the keys' own lands among them.
    func testUnchangedSearchResultsLayoutsTellNothing() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else {
            throw missing("scene", "UIKit presents search and its keyboard in a window scene")
        }
        let fixture = try boot(regular: true, detailSearch: true)
        let shown = expectation(forNotification: UIResponder.keyboardDidShowNotification, object: nil)
        try fixture.openQuery("Fuji")
        wait(for: [shown], timeout: 15)
        fixture.settle("search results settled")
        let results = try XCTUnwrap(fixture.search.results)
        XCTAssertTrue(results.visible, "results should be visible. \(fixture.searchFacts)")
        let view = try XCTUnwrap(results.view), root = try XCTUnwrap(results.root)
        let owners = fixture.session.presenter.owners
        view.setNeedsLayout()
        view.layoutIfNeeded()
        waitForMainQueue()
        waitForMainQueue()

        let batches = fixture.session.appliedBatches, told = owners.toldUpdates[root.id]
        for _ in 0..<20 {
            view.setNeedsLayout()
            view.layoutIfNeeded()
        }
        waitForMainQueue()
        XCTAssertEqual(fixture.session.appliedBatches, batches, "unchanged search results layouts tell nothing")
        XCTAssertEqual(owners.toldUpdates[root.id], told, "the results' told update stays")

        results.additionalSafeAreaInsets.top += 10
        view.setNeedsLayout()
        view.layoutIfNeeded()
        waitForMainQueue()
        XCTAssertNotEqual(owners.toldUpdates[root.id]?.band, told?.band, "the results' new safe area is told")
    }

    /// `HeaderSearch.fieldResized()` tells where the floating field now is, on the main queue's next turn: the results'
    /// paired field follows the field from A to B and back, and the telling installs the window's keyboard sampler.
    func testAFieldResizeTellsWhereTheFieldNowIs() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else {
            throw missing("scene", "UIKit presents search and its keyboard in a window scene")
        }
        let fixture = try boot(regular: true, detailSearch: true)
        try fixture.openQuery("Fuji")
        fixture.settle("detail search results settled")
        let results = try XCTUnwrap(fixture.search.results)
        let root = try XCTUnwrap(results.root)
        let view = try XCTUnwrap(results.view)
        let window = try XCTUnwrap(view.window)
        let owners = fixture.session.presenter.owners
        XCTAssertTrue(results.visible, "results should be visible. \(fixture.searchFacts)")

        // Float the search bar directly in the window so moving it does not lay out `results.view`,
        // matching UIKit's floating search field above the keyboard during an interactive dismiss.
        let bar = fixture.search.controller.searchBar
        let origSuperview = bar.superview
        let origFrame = bar.frame
        defer {
            if let origSuperview {
                origSuperview.addSubview(bar)
                bar.frame = origFrame
            }
        }
        window.addSubview(bar)
        func resize(to frame: CGRect) throws -> CGRect {
            bar.frame = frame
            fixture.search.fieldResized()
            waitForMainQueue()
            waitForMainQueue()
            return try XCTUnwrap(owners.toldUpdates[root.id]?.paired ?? nil, "the floating field at \(frame) is told as the paired field")
        }
        let pairedA = try resize(to: CGRect(x: 20, y: window.bounds.maxY - 120, width: 320, height: 52))
        let pairedB = try resize(to: CGRect(x: 20, y: window.bounds.maxY - 60, width: 320, height: 52))
        XCTAssertNotEqual(pairedB, pairedA, "the paired field follows the field to B")
        XCTAssertEqual(try resize(to: CGRect(x: 20, y: window.bounds.maxY - 120, width: 320, height: 52)), pairedA,
                       "and back to A")

        KeyboardSampleIOS.resetForTesting(in: window)
        XCTAssertNil(KeyboardSampleIOS.existing(in: window))
        _ = try resize(to: CGRect(x: 20, y: window.bounds.maxY - 120, width: 320, height: 52))
        XCTAssertNotNil(KeyboardSampleIOS.existing(in: window), "the telling installs the window's keyboard sampler")
    }

    /// While a paired search stays editing, a keyboard-only `fit(layoutOwner: false)` with unchanged
    /// `ExactView` bounds and `SessionUpdateWire` publishes floating search bar translations and
    /// keyboard height changes without requiring a `layoutOwner: true` fit.
    func testKeyboardOnlyFitPublishesPairedSearchBandAndFieldWithoutFullLayout() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else {
            throw missing("scene", "UIKit presents search and its keyboard in a window scene")
        }
        let fixture = try boot(regular: true, detailSearch: true)
        try fixture.openQuery("Fuji")
        fixture.settle("detail search results settled")
        let results = try XCTUnwrap(fixture.search.results)
        let root = try XCTUnwrap(results.root)
        let view = try XCTUnwrap(results.view)
        let window = try XCTUnwrap(view.window)
        let exactView = try XCTUnwrap(fixture.session.view)
        let owners = fixture.session.presenter.owners
        XCTAssertTrue(results.visible, "results should be visible. \(fixture.searchFacts)")

        let bar = fixture.search.controller.searchBar
        let origSuperview = bar.superview
        let origFrame = bar.frame
        defer {
            KeyboardGeometryCoordinatorIOS.shared.resetForTests()
            if let origSuperview {
                origSuperview.addSubview(bar)
                bar.frame = origFrame
            }
        }
        window.addSubview(bar)
        let frameA = CGRect(x: 20, y: window.bounds.maxY - 120, width: 320, height: 52)
        let frameB = CGRect(x: 20, y: window.bounds.maxY - 68, width: 320, height: 52)
        let frameC = CGRect(x: 20, y: window.bounds.maxY - 290, width: 320, height: 52)
        bar.frame = frameA
        exactView.fit(layoutOwner: true)
        let pairedA = try XCTUnwrap(owners.toldUpdates[root.id]?.paired ?? nil, "floating bar at A must publish paired rect")
        let sessionBefore = owners.toldSession

        // 1. Translate the floating search bar vertically (same size, so bounds observer does not fire)
        // with unchanged ExactView bounds and SessionUpdateWire while search stays editing.
        bar.frame = frameB
        XCTAssertEqual(fixture.session.presenter.sessionUpdate(of: exactView), sessionBefore,
                       "bar translation must not alter SessionUpdateWire")
        XCTAssertEqual(owners.toldUpdates[root.id]?.paired ?? nil, pairedA,
                       "nothing has published the translated bar before the keyboard-only fit")

        // Only a keyboard-only fit runs (no layoutOwner: true fit after it); published paired and band must match live.
        exactView.fit(layoutOwner: false)
        let liveB = try XCTUnwrap(results.sampleAsOwner())
        let pairedB = try XCTUnwrap(owners.toldUpdates[root.id]?.paired ?? nil)
        let bottomB = try XCTUnwrap(owners.toldUpdates[root.id]?.band?.bottom)
        XCTAssertNotEqual(pairedB, pairedA, "translated floating bar must publish a new paired rect")
        XCTAssertEqual(pairedB, try XCTUnwrap(liveB.field), "published paired rect must match live occupancy")
        XCTAssertEqual(bottomB, liveB.bottom, accuracy: 0.5, "published band.bottom must match live bottom band")

        // 2. Keyboard height changes while search keeps editing and floating bar moves above the new keys,
        // with only a keyboard-only fit (no layoutOwner: true fit after it).
        KeyboardGeometryCoordinatorIOS.shared.guideOverlapOverrideForTests = { _ in 220 }
        bar.frame = frameC
        exactView.fit(layoutOwner: false)
        let liveC = try XCTUnwrap(results.sampleAsOwner())
        XCTAssertEqual(try XCTUnwrap(owners.toldUpdates[root.id]?.paired ?? nil), try XCTUnwrap(liveC.field),
                       "published paired rect after keyboard height change must match live occupancy")
        XCTAssertEqual(try XCTUnwrap(owners.toldUpdates[root.id]?.band?.bottom), liveC.bottom, accuracy: 0.5,
                       "published band.bottom after keyboard height change must match live bottom band")
    }

    /// Keyboard-only `fit(layoutOwner: false)` publishes paired-search fallback route `(bottom, field)`
    /// updates and search close, expanded results appearing and disappearing while the controller is
    /// inactive, and missing-sampler installation once search is active with the primary column exposed.
    func testKeyboardOnlyFitTracksFallbackInactiveResultsAndMissingSampler() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else {
            throw missing("scene", "UIKit presents search and its keyboard in a window scene")
        }
        let fixture = try boot(regular: true, detailSearch: true)
        let exactView = try XCTUnwrap(fixture.session.view)
        let owners = fixture.session.presenter.owners
        let owner = fixture.list
        let window = try XCTUnwrap(owner.surface.window)
        let bar = fixture.search.controller.searchBar
        let origSuperview = bar.superview
        let origFrame = bar.frame
        let origListBottom = fixture.split.list.additionalSafeAreaInsets.bottom
        defer {
            fixture.split.controller.preferredDisplayMode = .automatic
            fixture.split.list.additionalSafeAreaInsets.bottom = origListBottom
            if let origSuperview {
                origSuperview.addSubview(bar)
                bar.frame = origFrame
            }
        }

        // 1. Fallback route (results hidden): floating bar translation publishes without layoutOwner: true,
        // and deactivating search clears stale `paired` on the fallback route.
        try fixture.openQuery("")
        fixture.settle("paired search fallback active")
        let results = try XCTUnwrap(fixture.search.results)
        XCTAssertFalse(results.visible, fixture.searchFacts)
        // Ensure `ordinaryBottom` covers UIKit's toolbar band so `searchOccupancy` reads the floating bar directly.
        fixture.split.list.additionalSafeAreaInsets.bottom = origListBottom + 120
        fixture.split.list.view.layoutIfNeeded()
        window.addSubview(bar)
        let frameA = CGRect(x: 20, y: window.bounds.maxY - 120, width: 320, height: 52)
        let frameB = CGRect(x: 20, y: window.bounds.maxY - 68, width: 320, height: 52)
        bar.frame = frameA
        exactView.fit(layoutOwner: true)
        let fallbackA = try XCTUnwrap(owners.toldUpdates[owner.node.id]?.paired ?? nil,
                                      "fallback route at A must publish paired rect")

        bar.frame = frameB
        let liveFallback = try XCTUnwrap(fixture.host.pairedFallback(in: owner.surface))
        XCTAssertNotEqual(try XCTUnwrap(liveFallback.field), fallbackA, "precondition: live fallback field moved to B")
        exactView.fit(layoutOwner: false)
        let fallbackB = try XCTUnwrap(owners.toldUpdates[owner.node.id]?.paired ?? nil)
        XCTAssertNotEqual(fallbackB, fallbackA)
        XCTAssertEqual(fallbackB, try XCTUnwrap(liveFallback.field), "fallback published paired must match live field")
        XCTAssertEqual(try XCTUnwrap(owners.toldUpdates[owner.node.id]?.band?.bottom), liveFallback.bottom, accuracy: 0.5,
                       "fallback published band.bottom must match live bottom band")

        // Deactivate search without a layoutOwner: true fit: stale `paired` on fallback route must clear.
        fixture.search.controller.isActive = false
        exactView.fit(layoutOwner: false)
        XCTAssertNil(owners.toldUpdates[owner.node.id]?.paired,
                     "deactivating search must clear stale paired on fallback route via keyboard-only fit")
        waitFor("search dismissal transition ends") {
            !fixture.search.controller.isActive && !fixture.host.transitioning && !fixture.host.changing && !Agent(session: fixture.session).nativeInFlight()
        }
        fixture.split.list.additionalSafeAreaInsets.bottom = origListBottom
        fixture.split.list.view.layoutIfNeeded()

        // 2. Expanded results visible while `search.controller.isActive == false` (hiding the sidebar in
        // `.secondaryOnly` makes UIKit's dismissal a cover close that keeps detail results visible):
        // disappearing clears toldUpdates and reappearing publishes toldUpdates.
        if let origSuperview { origSuperview.addSubview(bar); bar.frame = origFrame }
        try fixture.openQuery("Fuji")
        fixture.settle("expanded detail results visible")
        let root = try XCTUnwrap(results.root)
        XCTAssertTrue(results.visible, fixture.searchFacts)

        fixture.split.controller.preferredDisplayMode = .secondaryOnly
        waitFor("sidebar hidden in secondaryOnly") { !fixture.host.splitPrimaryExposed && !Agent(session: fixture.session).nativeInFlight() }
        if fixture.search.controller.isActive { fixture.search.controller.isActive = false }
        waitFor("controller inactive while detail results remain visible") {
            !fixture.search.controller.isActive && !fixture.host.transitioning && !fixture.host.changing && !Agent(session: fixture.session).nativeInFlight()
        }
        results.publishVisibility()
        XCTAssertTrue(results.visible, "expanded detail results stay visible while controller is inactive")
        exactView.fit(layoutOwner: true)
        XCTAssertNotNil(owners.toldUpdates[root.id], "inactive-controller visible results must be in toldUpdates")

        // Disappearing while inactive clears toldUpdates[root.id] on keyboard-only fit.
        results.view.isHidden = true
        defer { results.view.isHidden = false }
        results.publishVisibility()
        XCTAssertFalse(results.visible)
        exactView.fit(layoutOwner: false)
        XCTAssertNil(owners.toldUpdates[root.id], "disappearing inactive-controller results must clear toldUpdates")

        // Reappearing while inactive publishes toldUpdates[root.id] on keyboard-only fit.
        results.view.isHidden = false
        results.publishVisibility()
        XCTAssertTrue(results.visible)
        exactView.fit(layoutOwner: false)
        XCTAssertNotNil(owners.toldUpdates[root.id], "reappearing inactive-controller results must publish on keyboard-only fit")

        // 3. Missing KeyboardSampleIOS sampler (with keys down so `fitKeyboard` does not install
        // the sampler ahead of `take()`): stays uninstalled while search occupancy is inactive/hidden
        // in `.secondaryOnly`, and installs on keyboard-only fit once search is active and primary is exposed.
        _ = fixture.search.bindEditor().resignFirstResponder()
        waitFor("no active keyboard editor in secondaryOnly") { !fixture.session.presenter.hasKeyboardEditor }
        KeyboardSampleIOS.resetForTesting(in: window)
        exactView.fit(layoutOwner: false)
        XCTAssertNil(KeyboardSampleIOS.existing(in: window),
                     "keyboard-only fit while search occupancy is inactive/hidden must not install KeyboardSampleIOS")

        fixture.split.controller.preferredDisplayMode = .automatic
        waitFor("sidebar restored in automatic mode") { fixture.host.splitPrimaryExposed && !Agent(session: fixture.session).nativeInFlight() }
        try fixture.openQuery("Fuji")
        fixture.settle("active detail results for sampler check")
        _ = fixture.search.bindEditor().resignFirstResponder()
        waitFor("search stays active with no keyboard editor") {
            !fixture.session.presenter.hasKeyboardEditor && !Agent(session: fixture.session).nativeInFlight()
        }
        XCTAssertTrue(fixture.search.controller.isActive && fixture.host.splitPrimaryExposed && results.visible, fixture.searchFacts)
        exactView.fit(layoutOwner: true)
        KeyboardSampleIOS.resetForTesting(in: window)
        XCTAssertNil(KeyboardSampleIOS.existing(in: window))
        exactView.fit(layoutOwner: false)
        XCTAssertNotNil(KeyboardSampleIOS.existing(in: window),
                        "keyboard-only fit with active search and exposed primary must install KeyboardSampleIOS")
    }
    /// Detail-placed search results' grouped layout is made with the insets reference their list's card shadows use, so
    /// the shadows' first cast, after the list's first layout in the detail column, does not lay it out again.
    func testDetailPlacedSearchResultsLayoutIsNotInvalidatedByItsFirstCardShadows() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search in a window scene") }
        let fixture = try boot(regular: true, detailSearch: true)
        let layout = try XCTUnwrap((try fixture.node("results-list").scrollView as? UICollectionView)?.collectionViewLayout as? GroupedLayout)
        let before = layout.testWholeInvalidations
        try fixture.openQuery("Fuji")
        XCTAssertTrue(try XCTUnwrap(fixture.search.results).visible, fixture.searchFacts)
        // A layout made with UIKit's default reference (`.safeArea`) is switched to `.automatic` by the first
        // `castCardShadows()`, a fourth whole invalidation
        XCTAssertLessThanOrEqual(layout.testWholeInvalidations - before, 3, "the query invalidates the results' layout whole at most three times")
    }
    /// A touch on UIKit's floating search bar just above its field, which UIKit forwards up the responder chain to the
    /// node that hosts the split, leaves the search field editing, as a hand-built search screen leaves it; so does the
    /// agent's tap there.
    func testATouchOnTheFloatingSearchBarKeepsTheSearchEditing() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search and its keyboard in a window scene") }
        let (fixture, window, field, results) = try editingDetailResults()
        let fieldFrame = field.convert(field.bounds, to: window), resultsFrame = results.convert(results.bounds, to: window)
        let point = CGPoint(x: resultsFrame.midX, y: fieldFrame.minY - 5)
        let bar = try XCTUnwrap(window.hitTest(point, with: nil))
        XCTAssertTrue(field.isDescendant(of: bar) && !(bar is NodeView), "5 points above the field the touch lands on UIKit's bar that holds it")
        let node = try XCTUnwrap(NodeView.innermost(bar))
        let touch = ViewTouch(bar, at: bar.convert(point, from: window))
        node.touchesBegan([touch], with: nil)
        node.touchesEnded([touch], with: nil)
        fixture.settle("the touch lifts")
        XCTAssertTrue(field.isFirstResponder, "the search field keeps the keys. \(fixture.searchFacts)")
        let local = node.convert(point, from: window)
        XCTAssertNil(fixture.agent.tap(["id": Int(node.id), "at": [Double(local.x), Double(local.y)]])["error"])
        fixture.settle("the agent's tap lifts")
        XCTAssertTrue(field.isFirstResponder, "the search field keeps the keys after the agent's tap. \(fixture.searchFacts)")
        XCTAssertTrue(fixture.search.controller.isActive, "the search stays open. \(fixture.searchFacts)")
    }
    /// A touch on detail-placed search results that presses nothing, on a result's ground or on a results scroller's
    /// blank ground, leaves the search field editing, as UIKit's search results leave it.
    func testATouchOnTheResultsThatPressesNothingKeepsTheSearchEditing() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search and its keyboard in a window scene") }
        let (fixture, window, field, results) = try editingDetailResults("/dates")
        let row = try fixture.node("tail-0"), list = try XCTUnwrap(try fixture.node("results-list").scrollView)
        // The search field floats over the results' foot, above the keys, in a capsule that takes a touch around it.
        // The results scroll just far enough to bring the row above it, as a person would: where the bar's large title
        // is a phone's, taller than a regular-width column's, it lowers the row under the field.
        let floating = field.convert(field.bounds, to: window).insetBy(dx: 0, dy: -12)
        let below = row.convert(row.bounds, to: window).maxY - floating.minY
        list.setContentOffset(CGPoint(x: list.contentOffset.x, y: list.contentOffset.y + max(0, below)), animated: false)
        fixture.settle("the row lies clear of the search field")
        let frame = row.convert(row.bounds, to: window), point = CGPoint(x: frame.midX, y: frame.midY)
        XCTAssertLessThan(point.y, floating.minY, "the row \(frame) lies above the search field \(floating)")
        let node = try XCTUnwrap(window.hitTest(point, with: nil) as? NodeView, "a result's ground takes the touch at \(point), "
            + "the search field at \(floating). \(fixture.searchFacts)")
        XCTAssertTrue(node.isDescendant(of: results))
        let touch = ViewTouch(node, at: node.convert(point, from: window))
        node.touchesBegan([touch], with: nil)
        node.touchesEnded([touch], with: nil)
        fixture.settle("the touch lifts")
        XCTAssertTrue(field.isFirstResponder, "the search field keeps the keys after a touch on a result. \(fixture.searchFacts)")
        let scroller = try XCTUnwrap(try fixture.node("results-scroll").scrollView)
        let ground = ViewTouch(scroller, at: CGPoint(x: scroller.bounds.midX, y: scroller.bounds.maxY - 10))
        scroller.touchesBegan([ground], with: nil)
        scroller.touchesEnded([ground], with: nil)
        fixture.settle("the touch lifts")
        XCTAssertTrue(field.isFirstResponder, "the search field keeps the keys after a touch on a scroller's ground. \(fixture.searchFacts)")
        XCTAssertTrue(fixture.search.controller.isActive, "the search stays open. \(fixture.searchFacts)")
    }
    /// Under a route's page viewport (`resizes-visual`), where the results cover their owner route at compact width, a
    /// touch on a result that presses nothing keeps the search editing, on its way up to the route's viewport too.
    func testATouchOnTheResultsUnderARoutesPageViewportKeepsTheSearchEditing() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search and its keyboard in a window scene") }
        let fixture = try boot()
        let window = try XCTUnwrap(self.window)
        try fixture.navigate("/visual")
        try fixture.navigate("/clearance")
        let shown = expectation(forNotification: UIResponder.keyboardDidShowNotification, object: nil)
        try fixture.openQuery("Fuji")
        wait(for: [shown], timeout: 15)
        fixture.settle("the keys and the results are in place")
        let field = fixture.search.controller.searchBar.searchTextField
        let row = try fixture.node("clearance-row-0")
        let point = row.convert(CGPoint(x: row.bounds.midX, y: row.bounds.midY), to: window)
        let node = try XCTUnwrap(window.hitTest(point, with: nil) as? NodeView, "a result's ground takes the touch")
        let touch = ViewTouch(node, at: node.convert(point, from: window))
        node.touchesBegan([touch], with: nil)
        node.touchesEnded([touch], with: nil)
        fixture.settle("the touch lifts")
        XCTAssertTrue(field.isFirstResponder, "the search field keeps the keys. \(fixture.searchFacts)")
        XCTAssertTrue(fixture.search.controller.isActive, "the search stays open. \(fixture.searchFacts)")
    }
    /// A date field's picker opening in the search results ends the search's editing, as its popover puts a hand-built
    /// results table's keys away (LLP 1116.019 D5).
    func testADatePickerOpeningInTheResultsEndsTheSearchEditing() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents search and its keyboard in a window scene") }
        let (fixture, _, field, _) = try editingDetailResults("/dates")
        func picker(in view: UIView) -> UIDatePicker? { view as? UIDatePicker ?? view.subviews.lazy.compactMap(picker).first }
        let date = try XCTUnwrap(picker(in: try fixture.node("results-date")), "the date field shows UIKit's compact picker")
        date.sendActions(for: .editingDidBegin)
        fixture.settle("the picker opens")
        XCTAssertFalse(field.isFirstResponder, "the search field gives up the keys. \(fixture.searchFacts)")
        XCTAssertTrue(fixture.search.controller.isActive, "the search stays open. \(fixture.searchFacts)")
    }
    /// A tap on a route's own ground beside its content, a route set in from its block, ends the editing, by a finger and
    /// by the agent alike: the route's controller view is Exact's ground, where a hand-built screen's background tap
    /// ends the editing (LLP 1115.000 D9.4), not UIKit's.
    func testATapOnARoutesOwnGroundBesideItEndsTheEditing() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents the stack in a window scene") }
        let fixture = try boot()
        let window = try XCTUnwrap(self.window)
        XCTAssertTrue(fixture.session.navigate("/margin-route"))
        XCTAssertTrue(fixture.session.navigate("/book/a"))
        fixture.settle("the book route is in place")
        let route = try fixture.node("book-a")
        let mount = try XCTUnwrap(route.superview as? PresentationMount, "the route sits in its controller's view")
        XCTAssertTrue(mount.next is UIViewController)
        let field = try XCTUnwrap(try fixture.node("route-field").field)
        let point = mount.convert(CGPoint(x: 20, y: mount.bounds.midY), to: window)
        XCTAssertTrue(window.hitTest(point, with: nil) === mount, "beside the route the touch lands on its controller's view")
        // UIKit forwards the finger's touch up the responder chain to the node that holds the stack
        let node = try XCTUnwrap(NodeView.innermost(mount))
        XCTAssertTrue(field.becomeFirstResponder())
        fixture.settle("the field edits")
        let touch = ViewTouch(mount, at: mount.convert(point, from: window))
        node.touchesBegan([touch], with: nil)
        node.touchesEnded([touch], with: nil)
        fixture.settle("the finger lifts")
        XCTAssertFalse(field.isFirstResponder, "a finger's tap beside the route ends the editing")
        XCTAssertTrue(field.becomeFirstResponder())
        fixture.settle("the field edits again")
        let local = node.convert(point, from: window)
        XCTAssertNil(fixture.agent.tap(["id": Int(node.id), "at": [Double(local.x), Double(local.y)]])["error"])
        fixture.settle("the agent's tap lifts")
        XCTAssertFalse(field.isFirstResponder, "the agent's tap beside the route ends the editing")
    }

    /// Under a page viewport (`resizes-visual` or a scrolling navigation root), a route sits in a
    /// `Viewport` inside its controller's `PresentationMount`. A tap beside a route set in from its
    /// block lands on that `Viewport` and must end editing through the agent just as a finger does.
    func testATapOnARoutesPageViewportBesideItEndsTheEditing() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit presents the stack in a window scene") }
        let fixture = try boot()
        let window = try XCTUnwrap(self.window)
        XCTAssertTrue(fixture.session.navigate("/margin-route"))
        XCTAssertTrue(fixture.session.navigate("/book/a"))
        fixture.settle("the book route is in place")
        let route = try fixture.node("book-a")
        let controller = try XCTUnwrap(fixture.session.presenter.navigationHost.controllers[route.id])
        controller.usesPageViewport = true
        controller.mount()
        controller.view.layoutIfNeeded()
        let viewport = try XCTUnwrap(controller.contentViewport, "the route sits in its page Viewport")
        XCTAssertTrue(viewport.superview is PresentationMount)
        XCTAssertFalse(NodeView.landing(viewport).inHostedController, "a route's page viewport is Exact's ground, not UIKit's")

        let field = try XCTUnwrap(try fixture.node("route-field").field)
        let point = viewport.convert(CGPoint(x: 20, y: viewport.bounds.midY), to: window)
        XCTAssertTrue(window.hitTest(point, with: nil) === viewport, "beside the route the touch lands on its page viewport")
        let node = try XCTUnwrap(NodeView.innermost(viewport))
        XCTAssertTrue(field.becomeFirstResponder())
        fixture.settle("the field edits")
        let local = node.convert(point, from: window)
        XCTAssertNil(fixture.agent.tap(["id": Int(node.id), "at": [Double(local.x), Double(local.y)]])["error"])
        fixture.settle("the agent's tap lifts")
        XCTAssertFalse(field.isFirstResponder, "the agent's tap beside a page-viewport route ends the editing")
    }

    /// Status-bar taps target split search results' top-edge scroller while the results occupy
    /// the detail column, and return to the active route's scroller once search closes.
    func testStatusBarTapTargetsSplitSearchResultsInDetailColumn() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else {
            throw missing("scene", "UIKit presents split search only in a window scene")
        }
        let fixture = try boot(regular: true, detailSearch: true)
        let presenter = fixture.session.presenter
        let results = try XCTUnwrap(fixture.search.results)
        try fixture.openQuery("Fuji")
        fixture.settle("the split search results occupy the detail column")
        XCTAssertTrue(fixture.split.detail.topViewController === results, fixture.searchFacts)
        let resultsScroll = try XCTUnwrap(results.contentScrollView(for: .top), fixture.searchFacts)
        XCTAssertTrue(presenter.scrollsToTopTarget() === resultsScroll, "status-bar tap targets split search results")
        XCTAssertTrue(resultsScroll.scrollsToTop, "results scroller enables scrollsToTop")
        let other = presenter.navigationHost.activeRouteSurface.flatMap { presenter.navigationHost.contentScrollView(of: $0) }
        if let other, other !== resultsScroll {
            XCTAssertFalse(other.scrollsToTop, "covered route scroller yields scrollsToTop while results show")
        }
        fixture.search.closeFromAgent()
        fixture.settle("search closes and detail route returns")
        XCTAssertFalse(presenter.scrollsToTopTarget() === resultsScroll, "closed results stop owning status-bar tap")
        XCTAssertFalse(resultsScroll.scrollsToTop, "closed results disable scrollsToTop")
    }

    /// Detail-column split search results open with a large title on iOS 26 and iPad (deferring pre-iOS-27
    /// top scroll-view selection until the detail stack lays out in a window) and filter top safe-area stretch
    /// during a pull past the resting top, matching `NavigationHost.filterOwnerUpdate` on routes.
    func testTheResultsLargeTitleOpensAndFiltersPullStretchBeforeIOS27AndOnIPad() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else {
            throw missing("scene", "UIKit presents search and its keyboard in a window scene")
        }
        let (fixture, window, _, resultsView) = try editingDetailResults()
        let results = try XCTUnwrap(fixture.search.results)
        let detail = fixture.split.detail
        let listNode = try fixture.node("results-list")
        let list = try XCTUnwrap(listNode.scrollView)
        let title = try XCTUnwrap(results.navigationItem.title)
        let inline = UIFont.preferredFont(forTextStyle: .headline, compatibleWith: detail.navigationBar.traitCollection).pointSize

        func shownTitleSizes() -> [CGFloat] {
            var sizes: [CGFloat] = [], pending: [(view: UIView, clip: CGRect)] = [(detail.view, window.bounds)]
            while let (view, clip) = pending.popLast() {
                guard !view.isHidden, view.alpha > 0.01 else { continue }
                let frame = view.convert(view.bounds, to: window)
                if let label = view as? UILabel, label.text == title, clip.intersects(frame) { sizes.append(label.font.pointSize) }
                pending += view.subviews.map { ($0, view.clipsToBounds ? clip.intersection(frame) : clip) }
            }
            return sizes
        }
        func hasLargeTitle() -> Bool { shownTitleSizes().contains { $0 > inline } }

        XCTAssertTrue(detail.topViewController === results, fixture.searchFacts)
        XCTAssertEqual(results.navigationItem.largeTitleDisplayMode, .always, fixture.searchFacts)
        XCTAssertTrue(results.contentScrollView(for: .top) === list, fixture.searchFacts)
        waitFor("large title opens on first show") { hasLargeTitle() }

        // Establish resting top band at top of results list.
        let topOffset = CGPoint(x: list.contentOffset.x, y: -list.adjustedContentInset.top)
        list.setContentOffset(topOffset, animated: false)
        window.layoutIfNeeded()
        let owner = try XCTUnwrap(fixture.session.presenter.navigation.sampleSearchResults())
        let restingSample = try XCTUnwrap(fixture.session.presenter.owners.sampleSearchResultsUpdate(session: fixture.session))
        let restingTop = try XCTUnwrap(restingSample.update.band?.top)
        XCTAssertGreaterThan(restingTop, 0, "resting detail results sit below the navigation bar")
        XCTAssertEqual(listNode.scrollOrigin, list.adjustedContentInset.top, accuracy: 0.5,
                       "scrollOrigin records resting top inset")
        XCTAssertEqual(results.restingIncomingTop?.top ?? -1, restingTop, accuracy: 0.5,
                       "restingIncomingTop records resting top band")

        // Pull past top and feed a stretched top safe-area sample (as UIKit stretches large titles on pull before iOS 27).
        list.setContentOffset(CGPoint(x: topOffset.x, y: topOffset.y - 60), animated: false)
        var stretched = restingSample.update
        stretched.band?.top = restingTop + 30
        if var m = stretched.margins { m.root.top += 30; stretched.margins = m }
        if !stretched.chain.isEmpty, let top = stretched.chain[0].target.insets?.top {
            stretched.chain[0].target.insets?.top = top + 30
        }
        if var ordinary = resultsView.ordinaryBand { ordinary.top = restingTop + 30; resultsView.ordinaryBand = ordinary }
        results.filterSearchResultsUpdate(&stretched, view: owner.view)
        XCTAssertEqual(stretched.band?.top ?? -1, restingTop, accuracy: 0.5,
                       "pulling past top must hold resting band.top (\(restingTop)), got \(stretched.band?.top ?? -1)")
        XCTAssertEqual(stretched.margins?.root.top ?? -1, restingSample.update.margins?.root.top ?? -2, accuracy: 0.5,
                       "pull stretch is subtracted from root layout margins")
        XCTAssertEqual(stretched.chain.first?.target.insets?.top ?? -1,
                       restingSample.update.chain.first?.target.insets?.top ?? -2, accuracy: 0.5,
                       "pull stretch is subtracted from owner chain target insets")
        XCTAssertEqual(resultsView.ordinaryBand?.top ?? -1, restingTop, accuracy: 0.5,
                       "ordinaryBand.top stays held across pull stretch")
        XCTAssertEqual(listNode.scrollOrigin, list.adjustedContentInset.top, accuracy: 0.5,
                       "pull stretch leaves resting scrollOrigin intact")
        list.setContentOffset(topOffset, animated: false)
    }

    /// Detail-placed search results open on "Fuji" (after `path`, a fixture mode, when given), the keys up: the
    /// fixture, its window, the search field and the results' view.
    private func editingDetailResults(_ path: String? = nil) throws -> (Fixture, UIWindow, UISearchTextField, UIView) {
        let fixture = try boot(regular: true, detailSearch: true)
        if let path { try fixture.navigate(path) }
        let shown = expectation(forNotification: UIResponder.keyboardDidShowNotification, object: nil)
        try fixture.openQuery("Fuji")
        wait(for: [shown], timeout: 15)
        fixture.settle("the keys and the results are in place")
        return (fixture, try XCTUnwrap(window), fixture.search.controller.searchBar.searchTextField, try XCTUnwrap(fixture.search.results?.viewIfLoaded))
    }
}

/// A finger's touch at a fixed point of a view, as UIKit hands it to the view and forwards it up the responder chain
private final class ViewTouch: UITouch {
    let target: UIView, point: CGPoint
    init(_ target: UIView, at point: CGPoint) { self.target = target; self.point = point; super.init() }
    override var view: UIView? { target }
    override func location(in view: UIView?) -> CGPoint { target.convert(point, to: view) }
}

/// Runs `body` on each display frame until `stop`, which ends the display link's hold on it.
final class SearchFrameSampler: NSObject {
    private let body: () -> Void
    private var link: CADisplayLink?
    init(_ body: @escaping () -> Void) {
        self.body = body
        super.init()
        link = CADisplayLink(target: self, selector: #selector(tick))
        link?.add(to: .main, forMode: .common)
    }
    @objc private func tick() { body() }
    func stop() { link?.invalidate(); link = nil }
}
#endif
