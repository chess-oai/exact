#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

/// Where the search tab is drawn (LLP 1141.002 D3, #3326), held to a plain
/// `UITabBarController` beside Exact's in the same scene (`plainSights`). Each
/// bar is read whole in its key window, shown and then once a real tap selects
/// its search tab; the plain bar's keyboard is down before Exact's tap.
extension TabsIOSTests {
    /// What a person sees of a bar whose last tab is the search tab.
    private struct SearchTabSight {
        var frames: [CGRect]
        /// Whether the bar names a tab in `prominentTabIdentifier` (iOS 27).
        var prominent: Bool
        /// Whether the search root's navigation item has a search controller, and where UIKit places its bar.
        var searchController: Bool
        var placement: UINavigationItem.SearchBarPlacement
        /// Whether a keyboard was asked for since the bar was shown, or since the selection.
        var keyboard: Bool
        var focus: String
    }

    /// LLP 1141.002 D3, the issue's case: a root with no field leaves the flag
    /// false, and the bar is UIKit's with it, the tab among the others on iOS
    /// 27 and apart on iOS 26.
    func testASearchTabWithNoFieldIsDrawnAsUIKitDrawsIt() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a scene for the plain bar beside Exact's") }
        guard tapsReach else { throw missing("touch", "a person's tap selects each bar's search tab") }
        try assertRow(mode: "none", activates: false, in: scene)
    }

    func testASearchTabWithAFieldIsDrawnAsUIKitDrawsIt() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a scene for the plain bar beside Exact's") }
        guard tapsReach else { throw missing("touch", "a person's tap selects each bar's search tab") }
        try assertRow(mode: "plain", activates: false, in: scene)
    }

    func testASearchTabWithAnAutofocusFieldIsDrawnAsUIKitDrawsIt() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a scene for the plain bar beside Exact's") }
        guard tapsReach else { throw missing("touch", "a person's tap selects each bar's search tab") }
        try assertRow(mode: "autofocus", activates: true, in: scene)
    }

    /// On iOS 27.2's iPhone Duo vertical rail, toggling a search tab's root field
    /// `autofocus` true -> false -> true must not raise UIKit's
    /// "View has already been loaned out" exception (#3326), and tapping the
    /// search tab afterward still activates its field.
    func testSearchTabAutofocusToggleTrueFalseTrueDoesNotCrash() throws {
        guard #available(iOS 26.0, *) else { throw XCTSkip("automaticallyActivatesSearch is iOS 26") }
        guard UIDevice.current.userInterfaceIdiom == .phone else { throw XCTSkip("the phone's tab bar") }
        guard hostedWindowScene() != nil else { throw missing("scene", "a hosted scene so iPhone Duo draws its vertical rail") }
        guard tapsReach else { throw missing("touch", "a real tap selects the search tab after toggling autofocus") }
        let session = try fixture("EXACT_SEARCH_TAB_FORMS_PLAN", standalone: true)
        until("the search root is built") { self.searchRoot(session) != nil }
        let agent = Agent(session: session)
        let currentSearch: () -> UISearchTab? = {
            session.presenter.navigationHost.tabController?.tabs.last as? UISearchTab
        }
        let step = { (mode: String, activates: Bool) throws in
            let reply = agent.tap(["id": Int(try self.node(session, "mode-\(mode)-home").id)])
            XCTAssertNil(reply["error"], "press mode-\(mode)-home: \(reply)")
            self.until("mode \(mode) sets automaticallyActivatesSearch=\(activates)") {
                self.searchRoot(session)?.navigationItem.searchController != nil
                    && currentSearch()?.automaticallyActivatesSearch == activates
            }
            if let tabs = session.presenter.navigationHost.tabController {
                _ = self.settledFrames(of: tabs)
            }
        }
        try step("autofocus", true)
        try step("plain", false)
        try step("autofocus", true)
        try step("plain", false)
        try step("autofocus", true)
        let tabs = try XCTUnwrap(session.presenter.navigationHost.tabController)
        let touch = try TouchRunner(self)
        let selected = try selection(of: session, tabs, touch)
        XCTAssertEqual(selected.focus, "search field")
        XCTAssertTrue(selected.keyboard)
    }

    /// The app's word for a search tab apart with no field (iOS 27): a `tabs`
    /// hatch names it in `prominentTabIdentifier` at `built`. Exact keeps the
    /// write; its bar, settled and selected, is UIKit's with the write made
    /// before it shows, nothing focused, and so is its first displayed frame
    /// when the module connected first. No hatch runs before first pixel (LLP
    /// 1075.003 Q3 (c)), so a cold launch's module that connects after that
    /// frame leaves it UIKit's without the write (#3326).
    func testATabsHatchSetsAFieldlessSearchTabApart() throws {
        guard #available(iOS 27.0, *) else { throw XCTSkip("prominentTabIdentifier is iOS 27") }
        guard UIDevice.current.userInterfaceIdiom == .phone else { throw XCTSkip("the phone's tab bar") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "a scene for the plain bar beside Exact's") }
        guard tapsReach else { throw missing("touch", "a person's tap selects each bar's search tab") }
        let touch = try TouchRunner(self)
        // Animated, as an app runs, so the first displayed frame carries what a person would see (tearDown restores the setting)
        UIView.setAnimationsEnabled(true)
        for connected in [true, false] {
            let moment = connected ? "a bar built after the module connected" : "a cold launch"
            let module = SearchHatchStub(connected: connected)
            var writes = 0, first: [CGRect]?
            module.onTabs = { controller, event in
                guard event == 0, let tabs = controller as? UITabBarController else { return }
                tabs.prominentTabIdentifier = tabs.tabs.last?.identifier
                writes += 1
            }
            let keyboard = KeyboardAsks()
            let session = try fixture("EXACT_SEARCH_TAB_FORMS_PLAN", natives: module, standalone: true) { tabs in
                XCTAssertEqual(writes, connected ? 1 : 0, "\(moment): the hatch wrote before the bar's first commit only if connected")
                NextFrame.hear { first = self.presentedFrames(of: tabs) }
            }
            if !module.hatchesConnected {
                until("\(moment): first pixel prepared the module, and the bar's first frame is read") { module.prepared && first != nil }
                module.connect()
            }
            let tabs = try XCTUnwrap(session.presenter.navigationHost.tabController)
            let search = try XCTUnwrap(tabs.tabs.last as? UISearchTab)
            until("\(moment): the search root is built and the hatch has run") { self.searchRoot(session) != nil && writes > 0 }
            XCTAssertEqual(writes, 1, "\(moment): the hatch wrote once")
            XCTAssertFalse(search.automaticallyActivatesSearch, "\(moment): no field, so the flag stays false")
            let exact = try sight(of: tabs, root: searchRoot(session), keyboard, in: window)
            let plain = try plainSights(like: tabs, field: false, prominent: true, in: scene, touch)
            let firstUIKit = connected ? plain.first : try plainSights(like: tabs, field: false, prominent: false, in: scene, touch).first
            XCTAssertTrue(framesMatch(first ?? [], firstUIKit), "\(moment): the first displayed frame \(first ?? []) is UIKit's, \(firstUIKit)")
            assertSight(exact, equals: plain.shown, moment)
            assertSight(try selection(of: session, tabs, touch), equals: plain.selected, "\(moment), selected")
            XCTAssertFalse(plain.selected.keyboard, "\(moment): UIKit asks for no keyboard for a fieldless search tab")
            XCTAssertEqual(plain.selected.focus, "none", "\(moment): and focuses nothing")
            XCTAssertEqual(tabs.prominentTabIdentifier, search.identifier, "\(moment): Exact never wrote over the hatch")
            session.destroy()
        }
    }

    /// Whether the XCTest touch runner serves this run (`TouchRunner`).
    private var tapsReach: Bool { ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil }

    /// A row: Exact's bar, shown and with the search tab selected, is the
    /// plain bar's with Exact's flag, which `autofocus` alone sets.
    private func assertRow(mode: String, activates: Bool, in scene: UIWindowScene) throws {
        guard #available(iOS 26.0, *) else { throw XCTSkip("automaticallyActivatesSearch is iOS 26") }
        guard UIDevice.current.userInterfaceIdiom == .phone else { throw XCTSkip("the phone's tab bar") }
        let touch = try TouchRunner(self)
        let keyboard = KeyboardAsks()
        let session = try fixture("EXACT_SEARCH_TAB_FORMS_PLAN", standalone: true)
        let tabs = try XCTUnwrap(session.presenter.navigationHost.tabController)
        let search = try XCTUnwrap(tabs.tabs.last as? UISearchTab)
        let field = mode != "none"
        until("the search root is built") { self.searchRoot(session) != nil }
        if field {
            let reply = Agent(session: session).tap(["id": Int(try node(session, "mode-\(mode)-home").id)])
            XCTAssertNil(reply["error"], "press mode-\(mode)-home: \(reply)")
        }
        until("the \(mode) root's field and flag") {
            (self.searchRoot(session)?.navigationItem.searchController != nil) == field
                && search.automaticallyActivatesSearch == activates
        }
        let row = "a root with \(mode == "none" ? "no field" : mode == "plain" ? "a field" : "an autofocus field")"
        let exact = try sight(of: tabs, root: searchRoot(session), keyboard, in: window)
        let plain = try plainSights(like: tabs, field: field, prominent: false, in: scene, touch)
        assertSight(exact, equals: plain.shown, row)
        assertSight(try selection(of: session, tabs, touch), equals: plain.selected, "\(row), selected")
    }

    private func assertSight(_ exact: SearchTabSight, equals plain: SearchTabSight, _ row: String) {
        XCTAssertTrue(framesMatch(exact.frames, plain.frames), "\(row): Exact's tab frames \(exact.frames), UIKit's \(plain.frames)")
        XCTAssertEqual(exact.prominent, plain.prominent, "\(row): a tab named prominent")
        XCTAssertEqual(exact.searchController, plain.searchController, "\(row): a search controller on the root")
        XCTAssertEqual(exact.placement, plain.placement, "\(row): the search bar's placement")
        XCTAssertEqual(exact.keyboard, plain.keyboard, "\(row): a keyboard asked for")
        XCTAssertEqual(exact.focus, plain.focus, "\(row): the first responder")
    }

    /// Exact's sight once a tap selects its search tab.
    @available(iOS 26.0, *)
    private func selection(of session: ExactSession, _ tabs: UITabBarController, _ touch: TouchRunner) throws -> SearchTabSight {
        let activates = (tabs.tabs.last as? UISearchTab)?.automaticallyActivatesSearch == true
            && searchRoot(session)?.navigationItem.searchController != nil
        let keyboard = try selectSearchTab(of: tabs, activates: activates, touch) {
            self.topRoute(session) == "route-find" && tabs.transitionCoordinator == nil && !Agent(session: session).nativeInFlight()
        }
        return try sight(of: tabs, root: searchRoot(session), keyboard, in: window)
    }

    /// The plain bar's frames at its first displayed frame, and its sights,
    /// shown and then with its search tab selected, in a key window of its own
    /// in the scene, which is taken down after with its keyboard. Its search
    /// tab is named prominent before it shows when `prominent`.
    @available(iOS 26.0, *)
    private func plainSights(like exact: UITabBarController, field: Bool, prominent: Bool, in scene: UIWindowScene,
                             _ touch: TouchRunner) throws -> (first: [CGRect], shown: SearchTabSight, selected: SearchTabSight) {
        let exactSearch = try XCTUnwrap(exact.tabs.last as? UISearchTab)
        let page = { (title: String, field: Bool) -> UINavigationController in
            let root = UIViewController()
            root.title = title
            if field { root.navigationItem.searchController = UISearchController(searchResultsController: nil) }
            return UINavigationController(rootViewController: root)
        }
        var all: [UITab] = exact.tabs.dropLast().map { tab in
            UITab(title: tab.title, image: tab.image, identifier: tab.identifier) { _ in page(tab.title, false) }
        }
        let search = UISearchTab { _ in page(exactSearch.title, field) }
        search.title = exactSearch.title
        search.image = exactSearch.image
        search.automaticallyActivatesSearch = exactSearch.automaticallyActivatesSearch
        all.append(search)
        let tabs = UITabBarController(tabs: all)
        // Its root's view loaded before the bar shows, as Exact's is; unloaded, a process's first selection at times activated no search (27.0)
        (search.viewController as? UINavigationController)?.viewControllers.first?.loadViewIfNeeded()
        if #available(iOS 27.0, *), prominent { tabs.prominentTabIdentifier = search.identifier }
        let plainWindow = UIWindow(windowScene: scene)
        plainWindow.frame = scene.screen.bounds
        plainWindow.rootViewController = tabs
        let keyboard = KeyboardAsks()
        plainWindow.makeKeyAndVisible()
        defer {
            plainWindow.endEditing(true)
            // Exact's selection begins with no keyboard, as the plain bar's did
            if keyboard.shown { waitFor("the plain bar's keyboard is down") { !keyboard.shown } }
            plainWindow.isHidden = true
            plainWindow.rootViewController = nil
            plainWindow.windowScene = nil
            window?.makeKey()
        }
        CATransaction.flush()
        var first: [CGRect]?
        NextFrame.hear { first = self.presentedFrames(of: tabs) }
        let root = { (search.viewController as? UINavigationController)?.viewControllers.first }
        let shown = try sight(of: tabs, root: root(), keyboard, in: plainWindow)
        waitFor("the plain bar's first displayed frame") { first != nil }
        let selected = try selectSearchTab(of: tabs, activates: search.automaticallyActivatesSearch && field, touch) {
            root()?.viewIfLoaded?.window != nil && tabs.transitionCoordinator == nil
        }
        return (first ?? [], shown, try sight(of: tabs, root: root(), selected, in: plainWindow))
    }

    /// Taps `tabs`' search tab and waits until the selection has `settled`;
    /// when the tab `activates`, until its field is first responder and a
    /// keyboard is asked for, within the 10 s the keyboard tests beside these
    /// allow, since iOS 26.5 asks several turns after the focus. Returns the
    /// keyboards asked for since the tap. The tap is a real one: on iOS 26.5 a
    /// plain bar's search tab selected in code activated no search in 13 of 64
    /// selections; tapped, 24 of 24.
    @available(iOS 18.0, *)
    private func selectSearchTab(of tabs: UITabBarController, activates: Bool, _ touch: TouchRunner, settled: () -> Bool) throws -> KeyboardAsks {
        let window = try XCTUnwrap(tabs.view.window, "the bar's window")
        touch.waitForWindow(window)
        let tab = try XCTUnwrap(tabs.tabs.last?.frame(in: window), "the search tab's frame")
        var tap = try TouchRunner.aim(CGPoint(x: tab.midX, y: tab.midY), in: window)
        tap["op"] = "tap"
        let keyboard = KeyboardAsks()
        XCTAssertEqual(try touch.ask(tap)["done"] as? Bool, true, "a real tap on the search tab")
        waitFor("the search tab's selection settles") { settled() }
        waitForMainQueue("the selection's turn")
        if activates {
            waitFor("the search tab's field is first responder") { self.firstResponder() == "search field" }
            waitFor("a keyboard is asked for", cap: 10) { keyboard.count > 0 }
        }
        return keyboard
    }

    /// What `window` shows of `tabs`, read whole: the settled frames, the
    /// search root's search bar, whether `keyboard` heard one asked for, and the
    /// first responder, which UIKit's action reaches only in the key window.
    @available(iOS 18.0, *)
    private func sight(of tabs: UITabBarController, root: UIViewController?, _ keyboard: KeyboardAsks,
                       in window: UIWindow?) throws -> SearchTabSight {
        let frames = settledFrames(of: tabs)
        let item = try XCTUnwrap(root, "the search tab's root").navigationItem
        XCTAssertTrue(window?.isKeyWindow == true, "the bar is read in the key window")
        var prominent = false
        if #available(iOS 27.0, *) { prominent = tabs.prominentTabIdentifier != nil }
        return SearchTabSight(frames: frames, prominent: prominent, searchController: item.searchController != nil,
                              placement: item.searchBarPlacement, keyboard: keyboard.count > 0, focus: firstResponder())
    }

    private func firstResponder() -> String {
        guard let responder = FirstResponder.current else { return "none" }
        return responder is UISearchTextField ? "search field" : "\(type(of: responder))"
    }

    /// Each tab's frame in the bar's view as last laid out, with no layout
    /// forced. The fixture's three tabs each have one, or a comparison could
    /// pass without the search tab.
    @available(iOS 18.0, *)
    private func tabFrames(of tabs: UITabBarController) -> [CGRect] {
        let frames = tabs.tabs.map { $0.frame(in: tabs.view) ?? .null }
        XCTAssertTrue(frames.count == 3 && !frames.contains(where: \.isEmpty), "a frame for each of the bar's three tabs: \(frames)")
        return frames
    }

    /// `tabs`' frames once three display frames in a row leave them exactly
    /// where they were. UIKit lays out a changed bar on a later turn, and a
    /// tapped tab springs back over many frames, where one still frame at the
    /// spring's turn read it mid-motion (iOS 27.2).
    @available(iOS 18.0, *)
    private func settledFrames(of tabs: UITabBarController) -> [CGRect] {
        var frames = tabFrames(of: tabs), still = 0
        for _ in 0..<600 {
            let frame = NextFrame.hear {}
            waitFor("the display's next frame") { frame.came }
            let next = tabFrames(of: tabs)
            still = next == frames ? still + 1 : 0
            frames = next
            if still == 3 { return frames }
        }
        XCTFail("the bar's tab frames still moved after 600 display frames: \(frames)")
        return frames
    }

    /// The tabs as the display presents them now: each tab's frame, or where a shown
    /// layer under the controller's view that frames it is presented while a property
    /// animation moves it or an ancestor. A rail places its tabs outside the bar's view
    /// (`presentedTabItem`), and a moving layer may frame no one tab (a capsule of
    /// several). A match of another layer's position, as glass makes, is no motion.
    @available(iOS 18.0, *)
    private func presentedFrames(of tabs: UITabBarController) -> [CGRect] {
        func tween(_ animation: CAAnimation) -> Bool {
            animation is CAPropertyAnimation || (animation as? CAAnimationGroup)?.animations?.contains(where: tween) == true
        }
        func moving(_ layer: CALayer) -> Bool { (layer.animationKeys() ?? []).compactMap(layer.animation(forKey:)).contains(where: tween) }
        let root = tabs.view.layer, shownRoot = root.presentation() ?? root, models = tabFrames(of: tabs)
        var frames = models, layers = [(root, false)], visited = 0
        while case let (layer, above)? = layers.popLast() {
            visited += 1
            guard visited <= 4096 else { XCTFail("more than 4,096 layers under the bar's controller"); break }
            guard !layer.isHidden, layer.opacity > 0.01 else { continue }
            let moves = above || moving(layer)
            layers += (layer.sublayers ?? []).map { ($0, moves) }
            guard moves, !layer.bounds.isEmpty, let shown = layer.presentation() else { continue }
            let model = layer.convert(layer.bounds, to: root), at = shown.convert(shown.bounds, to: shownRoot)
            for index in models.indices where framesMatch([models[index]], [model]) { frames[index] = at }
        }
        return frames
    }

    private func framesMatch(_ a: [CGRect], _ b: [CGRect]) -> Bool {
        !a.isEmpty && a.count == b.count
            && zip(a, b).allSatisfy { l, r in [l.minX - r.minX, l.minY - r.minY, l.width - r.width, l.height - r.height].allSatisfy { abs($0) <= 0.5 } }
    }

    private func searchRoot(_ session: ExactSession) -> RouteController? {
        let navigation = session.presenter.navigationHost
        guard let index = navigation.builtSearch else { return nil }
        return (navigation.tabSplits[navigation.tabPanels[index]]?.list ?? navigation.routesStack(index))?.stackRoutes.first as? RouteController
    }
}

/// The display's next frame, heard once. Armed just after a commit, before the
/// main loop runs again, it hears the first frame that can show the commit.
private final class NextFrame: NSObject {
    private let heard: () -> Void
    private(set) var came = false
    private init(_ heard: @escaping () -> Void) { self.heard = heard }
    @discardableResult static func hear(_ heard: @escaping () -> Void) -> NextFrame {
        let frame = NextFrame(heard)
        CADisplayLink(target: frame, selector: #selector(tick(_:))).add(to: .main, forMode: .common)
        return frame
    }
    @objc private func tick(_ link: CADisplayLink) {
        link.invalidate()
        came = true
        heard()
    }
}

/// The keyboards UIKit asks for in any window while it lives, and whether one is up.
private final class KeyboardAsks {
    private(set) var count = 0
    private(set) var shown = false
    private var tokens: [NSObjectProtocol] = []
    init() {
        let center = NotificationCenter.default
        tokens = [
            center.addObserver(forName: UIResponder.keyboardWillShowNotification, object: nil, queue: nil) { [weak self] _ in
                self?.count += 1
                self?.shown = true
            },
            center.addObserver(forName: UIResponder.keyboardDidHideNotification, object: nil, queue: nil) { [weak self] _ in self?.shown = false },
        ]
    }
    deinit { tokens.forEach(NotificationCenter.default.removeObserver) }
}

/// A native module with a `tabs` hatch and a `tabContainer` that keeps Exact's
/// container, as the default module's does. `connected`, it is from the first
/// build. Else, prepared before first pixel, it connects at once, as a loaded
/// library does; prepared after, at `connect()`, as one that loads late.
private final class SearchHatchStub: NativeModuleHosting {
    init(connected: Bool) { hatchesConnected = connected }
    private(set) var prepared = false
    /// As `NativeHatches.connectHatches` does once the module's library has loaded.
    func connect() {
        XCTAssertTrue(prepared && !hatchesConnected, "the module connects once, after it is prepared")
        hatchesConnected = true
        DispatchQueue.main.async { [weak self] in self?.onHatchesConnected?() }
    }
    var onTabs: ((AnyObject?, UInt32) -> Void)?
    weak var session: ExactSession?
    var diagnostics: (any HatchDiagnosing)? { nil }
    var hatchIncarnation: UInt32 { 1 }
    var isEmpty: Bool { false }
    private(set) var hatchesConnected: Bool
    var hasAppModule: Bool { true }
    var onHatchesConnected: (() -> Void)?
    var activationQueued: Bool { false }
    var quitWorkPending: Bool { false }
    var ownsWindow = false
    var ownsProcess = false
    func artifactFailure() -> String? { nil }
    var firstFrameTags: Set<String> { [] }
    var holds: ((NodeView) -> Bool)?
    var measured: ((String, TimeInterval) -> Void)?
    func installAppModule() {}
    func prepareAppModule() {
        prepared = true
        if session?.firstDrawMs == nil, !hatchesConnected { connect() }
    }
    func activateAfterCommit(_ live: @escaping () -> Bool) {}
    func loadIfNeeded() {}
    func endViewBindings() {}
    func destroyModule() {}
    func sessionViewChanged() {}
    func willQuit() {}
    func formaMoved() {}
    func imageEntry() -> (UnsafeMutableRawPointer, PackageImageFn)? { nil }
    func authenticator() -> (UnsafeMutableRawPointer, PresenceAuthenticateFn)? { nil }
    func hatchSeq(_ seq: UInt64) {}
    func resetHatchClock() {}
    func beginHatchCommand() {}
    func refreshHatchClock(at now: Double) -> String? { nil }
    var hatchNextAfter: Double? { nil }
    var hatchNextInstant: Double? { nil }
    func fireHatchClock(at now: Double) -> String? { nil }
    func hatchesPresented(_ now: Double) -> Bool { false }
    var liveTickets: Int { 0 }
    func scopesChanged() {}
    func flushScopes() {}
    func windowLeaving(_ window: FocusWindow?) {}
    var hasTabContainerHatch: Bool { hatchesConnected }
    func tabsHatch(_ controller: AnyObject?, event: UInt32, index: Int) { onTabs?(controller, event) }
    func tabContainerHatch(names: [String], nodes: [UInt32], selected: Int, controllers: [AnyObject]) -> AnyObject? { nil }
    func tabNodesChanged(_ nodes: [UInt32]) {}
    func navigationHatch(_ controller: AnyObject, built: Bool, showsBar: Bool, label: String) -> Bool { showsBar }
    func routeHatch(_ event: RouteHatchEvent, controller: AnyObject, navigation: AnyObject?, scroll: AnyObject?, key: String, dataset: String?) {}
    func toolbarHatch(_ toolbar: AnyObject, window: AnyObject) {}
    func create(owner: NodeView) {}
    func update(_ owner: NodeView) {}
    func syncSafeArea(_ owner: NodeView, terms: ScrollTerms?) {}
    func destroy(id: UInt32) {}
    func laidOut(_ owner: NodeView) {}
    func release(_ owner: NodeView) {}
    func recycleFar(hide: CGFloat, release: CGFloat, _ distance: (NodeView) -> CGFloat?) -> [NodeView] { [] }
    var snapshotViews: [UInt32: NativePlatformView] { [:] }
    func snapshots() -> [UInt32: NativeImage] { [:] }
    func decorate(_ tree: [String: Any]) -> [String: Any] { tree }
    func redrawForCapture() {}
    var observation: [String: Any] { [:] }
    func speaksForItself(_ owner: NodeView) -> Bool { false }
    func declined(_ owner: NodeView, at point: CGPoint, with event: UIEvent?) -> Bool { false }
    func refreshWorldGeometry() {}
    var hasScreens: Bool { false }
    func setScreensMounted(_ mounted: Bool, in subtree: UIView) {}
    func prepareScreenMove(_ subtree: UIView, into container: UIView) -> (() -> Void)? { nil }
    func retryWaitingScreens(in subtree: NodeView) {}
    func moved(_ subtree: NodeView) {}
    func leaving(_ subtree: NodeView) {}
    func resize(_ owner: NodeView, inAnimation resize: () -> Void) { resize() }
}
#endif
