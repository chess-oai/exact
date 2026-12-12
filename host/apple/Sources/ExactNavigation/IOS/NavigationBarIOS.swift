// @ref LLP 1075.003 §3.5, §3.7 — Exact's navigation bar on iOS: the
// header-shaped route's projection, the content area the bar leaves
// (`HostCover`), the authored elements a hatch acts on, and the development
// check of what Exact owns. The delegate slot is NavigationDelegateIOS.swift's;
// when the hatches run is NavigationIOS.swift's; the module side is
// ExactNativeModule.swift.
// @ref LLP 1115.000 D5.3 — whether the bar shows is each route's, never
// decided once for its stack (`routeShowsBar`, NavigationTitleIOS.swift).
#if os(iOS) || os(tvOS)
import UIKit
import ExactKit

/// What a route's bar item is projected from: what it shows of the bar
/// (its header, the system Back alone, nothing) and that header's parts. A
/// change projects it again.
struct BarSource: Hashable {
    let bar: NavigationRules.Bar
    var family: Int? = nil
    let authored: [UInt32], placed: [UInt32]
    let header: UInt32?, heading: UInt32?, title: String, level: Int, leading: [String], trailing: [String], group: String, canGoBack: Bool
    var pushed: Bool
    var authoredBack: Bool
}

/// The inputs the route hatch last ran with. A change runs it again.
struct HatchSource: Hashable {
    let bar: BarSource, navigation: ObjectIdentifier, dataset: String, scroll: ObjectIdentifier?
}

/// The bar of each navigation controller Exact builds. UIKit's bar takes
/// every touch in its frame, its empty areas included; this one leaves a
/// touch on none of its own controls to a shown control the top route's
/// header keeps authored (`appearance="none"`, LLP 1075.003 §9.10) where
/// that control lies under the bar, as a route drawn under its bar places it.
/// At a transparent route's clear edge, the empty band also leaves touches
/// to the page; the title, items and scrolled material keep theirs.
final class RouteNavigationBar: UINavigationBar {
    #if os(iOS)
    override func layoutSubviews() {
        super.layoutSubviews()
        shownRoute?.reconcileHostedBarEdges()
        let hasBadge = ((topItem?.leftBarButtonItems ?? []) + (topItem?.rightBarButtonItems ?? []))
            .contains { ($0 as? BadgeBarItem)?.paintBadge != nil }
        BarBadgeOverlay.invalidate(in: self, prepare: hasBadge)
    }

    var appearanceChanged: (() -> Void)?
    override var standardAppearance: UINavigationBarAppearance { didSet { appearanceChanged?() } }
    override var compactAppearance: UINavigationBarAppearance? { didSet { appearanceChanged?() } }
    override var scrollEdgeAppearance: UINavigationBarAppearance? { didSet { appearanceChanged?() } }
    override var compactScrollEdgeAppearance: UINavigationBarAppearance? { didSet { appearanceChanged?() } }
    #endif
    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        guard let hit = super.hitTest(point, with: event) else { return nil }
        let onControl = sequence(first: hit, next: { $0 === self ? nil : $0.superview }).contains { $0 is UIControl || $0 is UISearchBar }
        if onControl { return hit }
        if authoredControl(at: point) != nil { return nil }
        guard let route = shownRoute, RouteGeometry.transparentBar(route.node) else { return hit }
        if let scroll = route.contentScrollView(for: .top), scroll.contentOffset.y + scroll.adjustedContentInset.top > 0.5 { return hit }
        let item = route.navigationItem
        // Follow UINavigationBar's appearance fallback order; a hatch can
        // replace the clear edge with a visible background.
        let edge = item.scrollEdgeAppearance ?? scrollEdgeAppearance
        var appearance = edge ?? item.standardAppearance ?? standardAppearance
        #if os(iOS)
        if traitCollection.verticalSizeClass == .compact {
            appearance = item.compactScrollEdgeAppearance ?? compactScrollEdgeAppearance ?? edge
                ?? item.compactAppearance ?? compactAppearance ?? item.standardAppearance ?? standardAppearance
        }
        #endif
        guard appearance.backgroundEffect == nil, appearance.backgroundImage == nil,
              (appearance.backgroundColor?.resolvedColor(with: traitCollection).cgColor.alpha ?? 0) == 0 else { return hit }
        if let title = item.titleView, !title.isHidden,
           ((title as? HeaderTitleView)?.visibleOpacity ?? title.alpha) >= UIView.hitTestAlphaFloor,
           title.bounds.contains(title.convert(point, from: self)) { return hit }
        if ((item.leftBarButtonItems ?? []) + (item.rightBarButtonItems ?? [])).contains(where: { item in
            guard let view = item.customView, view.window != nil, view.window === self.window,
                  view.isHitTestVisible else { return false }
            return view.bounds.contains(view.convert(point, from: self))
        }) { return hit }
        // UIKit's plain title is a noninteractive label, so it is not the
        // view returned by hitTest. Use its visible bounds, without naming
        // the private views UIKit wraps it in.
        func hasLabel(_ view: UIView) -> Bool {
            guard view.isHitTestVisible else { return false }
            if let label = view as? UILabel, label.text?.isEmpty == false,
               label.bounds.contains(label.convert(point, from: self)) { return true }
            return view.subviews.contains(where: hasLabel)
        }
        return hasLabel(self) ? hit : nil
    }

    /// The route whose item the bar shows: its stack's top, or the top of a
    /// stack nested in it (a collapsed split's detail column, LLP 1127 D7).
    private var shownRoute: RouteController? {
        let top = (delegate as? UINavigationController)?.topViewController
        return top as? RouteController ?? (top as? UINavigationController)?.topViewController as? RouteController
    }

    /// The shown authored control of the top route's header under `point`,
    /// in the bar's coordinates.
    func authoredControl(at point: CGPoint) -> NodeView? {
        guard let route = shownRoute, let ids = route.projectedSource?.authored, let views = route.host?.presenter.views else { return nil }
        return ids.lazy.compactMap { views[$0] }.first { node in
            node.window != nil && node.window === self.window && node.bounds.contains(node.convert(point, from: self))
                && node.isHitTestVisibleInAncestry()
        }
    }
}

/// The header's tablist as a route's title view (§9.8), kept beside the
/// controller rather than in it.
final class TitleSegments: NSObject {
    let control = LabelledSegmentedControl()
    /// What it was last sized for: its titles and the traits that size text.
    private(set) var sized: (titles: [String], traits: [AnyHashable])?
    let press: SegmentPress
    init(host: NavigationHost) {
        press = SegmentPress(host: host)
        super.init()
        control.addTarget(press, action: #selector(SegmentPress.changed(_:)), for: .valueChanged)
        // Sized again when text size or weight changes, no batch needed.
        MainActor.assumeIsolated {
            control.registerForTraitChanges([UITraitPreferredContentSizeCategory.self, UITraitLegibilityWeight.self]) { [weak self] (_: UISegmentedControl, _: UITraitCollection) in
                if let titles = self?.sized?.titles { self?.fit(titles) }
            }
        }
    }
    /// Sized for `titles` unless it already is: sizing lays it out, and
    /// every batch projects every tab's routes. Its width is its own, the
    /// one UIKit fits it to (LLP 1115.000 D11.6); Exact held each segment to
    /// 90 points at least.
    func fit(_ titles: [String]) {
        let t = control.traitCollection
        let traits: [AnyHashable] = [t.preferredContentSizeCategory, t.legibilityWeight.rawValue]
        guard sized?.titles != titles || sized?.traits != traits else { return }
        sized = (titles, traits)
        control.sizeToFit()
    }
}
private var titleSegmentsKey: UInt8 = 0
extension RouteController {
    var titleSegments: TitleSegments? {
        get { objc_getAssociatedObject(self, &titleSegmentsKey) as? TitleSegments }
        set { objc_setAssociatedObject(self, &titleSegmentsKey, newValue, .OBJC_ASSOCIATION_RETAIN_NONATOMIC) }
    }
}

/// A title-view segment's tap presses its authored tab.
final class SegmentPress: NSObject {
    private weak var hostRef: NavigationHost?
    var host: NavigationHost? {
        get { hostRef?.livePresenter != nil ? hostRef : nil }
        set { hostRef = newValue }
    }
    var tabs: [UInt32] = []
    /// The selection last reported or applied (`ExactSegmentedControl.settled`).
    var settled = UISegmentedControl.noSegment
    init(host: NavigationHost) { self.hostRef = host }
    @objc func changed(_ control: UISegmentedControl) {
        let i = control.selectedSegmentIndex
        settled = i
        guard tabs.indices.contains(i) else { return }
        host?.presenter.pressFromBar(tabs[i], origin: NavigationMarks.shared.personNow())
    }
}

/// What a projected bar item presses: its authored button, as a tap would.
final class BarPress: NSObject {
    let id: UInt32
    private weak var hostRef: NavigationHost?
    var host: NavigationHost? {
        get { hostRef?.livePresenter != nil ? hostRef : nil }
        set { hostRef = newValue }
    }
    struct SavedForeground { let value: Any? }
    var activeForeground: SavedForeground?
    init(_ id: UInt32, _ host: NavigationHost) { self.id = id; self.hostRef = host }
    @objc func press() {
        // An item `visibility` has hidden since its bar was projected (a transition holds the projection) presses nothing.
        guard let host, let node = host.presenter.views[id], !node.hiddenWhole else { return }
        // A popover that is no menu, named with no press of its own, opens
        // from the item (`MenuHost.openFromBar`); with a press, after it
        // (`MenuHost.invoke`).
        if !node.handlers.contains("press"), let invocation = host.presenter.invocation(of: node) {
            if invocation.opensPopover, !host.presenter.menus.pullsDown(invocation.target) {
                if !node.disabled, !node.inert { _ = host.presenter.menus.openFromBar(node) }
                return
            }
            // A dialog it shows modally or closes, as its command says (`MenuHost.invoke`'s bar item).
            if invocation.action == .showModal || invocation.action == .close {
                if !node.disabled, !node.inert { host.presenter.press(id) }
                return
            }
        }
        // A link with no press of its own follows its `href`, as a tap does.
        if node.defaultLink != nil {
            if !node.disabled, !node.inert { host.presenter.press(id) }
            return
        }
        host.presenter.pressFromBar(id, origin: NavigationMarks.shared.personNow())
    }
}

/// One stack Exact built: its controller, its delegate, whether its routes may show the bar (they may unless the
/// app's `navigation` hatch says no; which of them shows it is each route's, LLP 1115.000 D5.3), the
/// tint it last gave the bar, its top route's accent (nil: none), and whether a hatch tinted the bar,
/// which Exact then leaves alone.
final class NavigationStack {
    weak var controller: UINavigationController?
    let proxy = NavigationDelegateProxy()
    let faceTint = BarFaceTintView()
    #if os(iOS)
    var toolbarBadges: UIView?
    #endif
    var showingRouteToolbar = false
    var showsBar: Bool
    /// Exact hid this stack's bar for a bar-less route or opt-out (distinct from UIKit's search presentation hiding).
    var hidBar = false
    let order: Int
    let label: String
    var observesHeaderFonts = false
    var barPrepared = false
    var hatched = false
    var barTint: UIColor?, hatchTintsBar = false
    #if os(iOS)
    /// Whether a route of the stack has been laid out in a window, which `RouteController.finishInitialTitleLayout`
    /// records before iOS 27.
    var laidOutInWindow = false
    #endif
    init(showsBar: Bool, order: Int) { (self.showsBar, self.order, label) = (showsBar, order, "#\(order)") }

    func retire() {
        #if os(iOS)
        toolbarBadges?.removeFromSuperview()
        #endif
        proxy.host = nil
        proxy.retire()
    }
}

extension NavigationHost {
    /// Lay a stack out now, unless its root's large title waits for the stack's first layout in a window
    /// (`RouteController.waitsForInitialTitleLayout`).
    func layoutNavigation(_ stack: UIViewController) {
        #if os(iOS)
        if #unavailable(iOS 27.0), let nav = stack as? UINavigationController,
           (nav.topViewController as? RouteController)?.waitsForInitialTitleLayout(in: nav) == true
               || (nav.topViewController as? HeaderSearchResults)?.waitsForInitialTitleLayout(in: nav) == true { return }
        #endif
        stack.view.layoutIfNeeded()
    }

    /// Whether a stack's routes may show the bar: they may, unless the app's
    /// hatch chose otherwise, and never under the agent's own chrome, where
    /// the authored header paints (LLP 1075.003 §3.4). Whether one route
    /// shows it is `routeShowsBar`.
    func barShows(_ nav: UINavigationController) -> Bool {
        !ExactEnv.authoredChrome && stacks[ObjectIdentifier(nav)]?.showsBar == true
    }

    /// The agent's tap on an authored control a native bar stands for, under
    /// `--chrome platform`: a tab the tab bar shows, or a control in the
    /// header a shown bar replaces (its items, its back button). Pressed as
    /// its item presses it (host activation: the agent names the node, UIKit
    /// owns its pixels); nil when no bar shows `node`.
    func activateChrome(_ node: NodeView, before: (CGPoint?) -> Bool = { _ in true }) -> [String: Any]? {
        guard !ExactEnv.authoredChrome else { return nil }
        let id = Int(node.id)
        #if os(iOS) && EXACT_AGENT
        if let button = collapsedSearch(node) {
            let point = button.view.convert(CGPoint(x: button.box.midX, y: button.box.midY), to: nil)
            guard before(point), !node.disabled, !node.inert, presenter.views[node.id] === node,
                  let current = collapsedSearch(node), current.view === button.view, current.activate() else {
                return ["error": "The native Search button requires a platform touch or has moved."]
            }
            return ["tapped": id, "delivery": "host-activation", "native": "search-button"]
        }
        // Begin editing in UIKit's field where it is drawn, as a touch on it does
        if let field = drawnSearch(node) {
            let point = field.convert(CGPoint(x: field.bounds.midX, y: field.bounds.midY), to: nil)
            guard before(point), !node.disabled, !node.inert, presenter.views[node.id] === node, drawnSearch(node) === field else {
                return ["error": "UIKit's search field left the screen during the tap's pointer handlers. Run clock settle and tap it again."]
            }
            guard field.isFirstResponder || field.becomeFirstResponder() else {
                return ["error": "UIKit's search field declined to begin editing. Run clock settle and tap it again."]
            }
            return ["tapped": id, "delivery": "host-activation", "native": "search-field"]
        }
        #endif
        if tabBarShows, let root = container, let tabs = NavigationTabs.of(root, presenter), let index = tabs.tabs.firstIndex(where: { $0 === node }) {
            guard !node.disabled else { return ["error": "tab #\(id) is disabled"] }
            guard before(nil), !node.disabled, !node.inert, presenter.views[node.id] === node else { return ["error": "tab #\(id) changed during its pointer handlers"] }
            let reply: [String: Any] = ["tapped": id, "pressed": id, "delivery": "host-activation", "native": barItem(ofTab: index) != nil ? "tab-bar-item" : "more-list-row"]
            // Tap a tab whose item the bar shows as a person's tap runs: UIKit's sequence through Exact's delegate
            // (`TabDelegateProxy`; the order measured with real touches, as `tapTab` replays it)
            if let tabsController = tabController, let controller = tabStack(index), barItem(ofTab: index) != nil {
                let reselect = controller === tabsController.selectedViewController
                // Ask the app's delegate, then `mayShow`, as `TabDelegateProxy` does, so the reply can say which declined
                if appDeclinesTab(tabsController, controller) {
                    return ["error": "tab #\(id): the app's tab bar delegate declined the tap (its shouldSelect returned false), so UIKit selects nothing"]
                }
                guard mayShow(tabsController, controller) else {
                    // Above the selected tab's root, UIKit pops only where Back goes; another tab's press left the
                    // router off that tab, and UIKit shows the router's (`mayShow`)
                    return reselect ? ["error": "tab #\(id): \(backRefusal)"] : reply
                }
                if reselect { (controller as? UINavigationController)?.popToRootViewController(animated: !ExactEnv.agentFreezes) }
                else { selectInUIKit(index, in: tabsController) }
                // A container built from `UITab`s sends `didSelectTab` for the selection itself, not for a reselect
                if reselect { sendReselect(tabsController, controller) } else if builtTabs.isEmpty { tabProxy?.tabBarController(tabsController, didSelect: controller) }
                return reply
            }
            // Pick the router's own tab, which More does not show (its list is on top), as a person picks its row:
            // UIKit selects it and shows it under More, within the tap, as UIKit's layout applies the selection now
            // rather than in a later turn (LLP 1075.003 §9.16)
            if index == routerTab, let tabsController = tabController, let controller = tabStack(index), tabsController.selectedViewController !== controller {
                tabsController.selectedViewController = controller
                tabsController.view.layoutIfNeeded()
                return reply
            }
            // Press any other row's tab: the router selects it, which UIKit shows under More
            pressTab(node, scrolling: reselectedRoot(index))
            return reply
        }
        let shown = controllers.values.filter { c in
            guard let nav = c.navigationController, nav.topViewController === c, barShows(nav) else { return false }
            return c.viewIfLoaded?.window != nil
        }
        #if os(iOS)
        let bottom = bottomItem(node.id) != nil
        let dialogs = shownDialogBars
        #else
        let bottom = false
        let dialogs: [RouteController] = []
        #endif
        // A button `visibility` hides whole has no item in its bar (`HeaderShape.unseen`): nothing takes the
        // tap, as in the page. Asked again after the tap's pointer handlers, which can hide it.
        let unseen = { node.hiddenWhole && self.barLeavesOut(node, of: shown) }
        if unseen() { return ["error": "bar item #\(id) is hidden by `visibility`: its bar shows no item to tap"] }
        guard bottom || shown.contains(where: { c in
            c.barPresses.contains { $0.id == node.id }
                || c.barNodes.contains { $0 === node }
                || c.lifted.map { node === $0 || node.isDescendant(of: $0) } == true
        }) || dialogs.contains(where: { bar in bar.barPresses.contains { $0.id == node.id } }) else { return nil }
        guard !node.disabled, !node.inert, before(nil), !node.disabled, !node.inert, presenter.views[node.id] === node, !unseen() else { return ["error": "bar item #\(id) is unavailable"] }
        // An item whose button only opens a menu is UIKit's pull-down, which
        // no public API opens: under the agent's painted popovers it opens
        // painted (`agentOpen(barItem:)`); under UIKit's menus a real touch opens it.
        if !node.handlers.contains("press"), !node.disabled, let invocation = presenter.invocation(of: node), invocation.opensPopover {
            // A popover that is no menu opens as itself, from the item, as
            // from a native button in the page (LLP 1021 D3 covers menus only).
            if !presenter.menus.pullsDown(invocation.target) {
                return presenter.menus.openFromBar(node)
                    ? ["tapped": id, "delivery": "host-activation", "native": "bar-button-item", "popover": "lifted"]
                    : ["error": "bar item #\(id) opens nothing now: it is ineligible or names no popover"]
            }
            switch presenter.menus.agentOpen(barItem: node) {
            case true?: return ["tapped": id, "delivery": "host-activation", "native": "bar-pull-down", "menu": "painted"]
            case false?: return ["error": "bar item #\(id) opens nothing now: its menu's button is ineligible or names no popover"]
            case nil: return ["error": "unsupported: bar item #\(id) opens its menu as UIKit's pull-down from the bar, which only a real touch opens: under --touch platform `tap` opens it and `tap <row>` picks a row (LLP 1021 D4)"]
            }
        }
        // A button with no press of its own that shows a dialog modally or
        // closes one, or a link that follows its `href`: as `BarPress` runs it.
        let commands = presenter.invocation(of: node).map { $0.action == .showModal || $0.action == .close } == true
        guard node.handlers.contains("press") || commands || node.defaultLink != nil, !node.disabled, !node.inert else { return ["error": "bar item #\(id) is disabled, inert or presses nothing"] }
        presenter.press(node.id)
        return ["tapped": id, "pressed": id, "delivery": "host-activation", "native": "bar-button-item"]
    }

    /// A navigation controller for a stack whose first route is `first`:
    /// Exact's delegate, the `navigation` hatch (LLP 1075.003 Q3 (c)), then
    /// the bar as the first route has it. The stack's routes may show the
    /// bar whatever its first route is (LLP 1115.000 D5.3: a stack that
    /// opens on a route with no header still shows the bar for a later
    /// route that has one). Large titles are on, and each route's item says
    /// whether its title is large, so a level-1 heading pushed over an
    /// inline one is large; `prefersLargeTitles` is the app's from the
    /// hatch on (§3.5).
    /// The theme's label colour on `nav`'s titles (LLP 1095 D4); its glyphs
    /// take the app's tint, which the theme's `AccentColor` sets. Set again
    /// when a live edit moves the roles (LLP 1121 stage 5).
    /// Only the colour is the theme's: what a native hatch set beside it (a
    /// font, spacing) stays, and so does a colour it set over the theme's.
    func titleInk(_ nav: UINavigationController) {
        guard let ink = ThemeRoles.color("label", in: presenter.root) ?? ThemeRoles.color("CanvasText", in: presenter.root) else { return }
        let bar = nav.navigationBar, before = titleInks.object(forKey: bar)
        func themed(_ attributes: [NSAttributedString.Key: Any]?) -> [NSAttributedString.Key: Any] {
            var attributes = attributes ?? [:]
            let now = attributes[.foregroundColor] as? UIColor
            if now == nil || now === before { attributes[.foregroundColor] = ink }
            return attributes
        }
        bar.titleTextAttributes = themed(bar.titleTextAttributes)
        #if !os(tvOS)
        bar.largeTitleTextAttributes = themed(bar.largeTitleTextAttributes)
        #endif
        titleInks.setObject(ink, forKey: bar)
    }

    /// Every bar this host made, its titles' ink set again, and each rich
    /// title's subtitle.
    func retheme() {
        var seen = Set<ObjectIdentifier>()
        for nav in (split?.columnNavigations ?? [primaryNavigation].compactMap({ $0 })) + presentedNavigations + tabStacks.values.compactMap({ $0 as? UINavigationController })
        where seen.insert(ObjectIdentifier(nav)).inserted && stacks[ObjectIdentifier(nav)]?.barPrepared != false { titleInk(nav) }
        #if os(iOS)
        for bar in dialogBars.values { if let nav = bar.navigationController { titleInk(nav) } }
        #endif
        for c in controllers.values {
            c.titleView?.retheme()
            c.search?.ink()
        }
    }

    /// Materialize `nav.navigationBar` once when a stack gets routes, shows, or runs a hatch.
    /// Leaving empty unselected tabs untouched avoids constructing their UIKit bar chrome at launch.
    func prepareBar(_ nav: UINavigationController) {
        guard let stack = stacks[ObjectIdentifier(nav)], !stack.barPrepared else { return }
        stack.barPrepared = true
        nav.navigationBar.addSubview(stack.faceTint)
        #if !os(tvOS)
        nav.navigationBar.prefersLargeTitles = true
        #endif
        titleInk(nav)
    }

    func makeNavigation(first: NodeView?, lazy: Bool = false) -> UINavigationController {
        let nav = UINavigationController(navigationBarClass: RouteNavigationBar.self, toolbarClass: nil)
        let stack = registerStack(nav)
        let hatches = presenter.session?.natives.hatchesConnected == true
        if lazy, first == nil, !hatches {
            stack.hidBar = true
            return nav
        }
        prepareBar(nav)
        if hatches {
            stack.hatched = true
            let nextShows = hatching(nav) { presenter.session?.natives.navigationHatch(nav, built: true, showsBar: stack.showsBar, label: stack.label) } ?? stack.showsBar
            guard stacks[ObjectIdentifier(nav)] === stack else { return nav }
            stack.showsBar = nextShows
        }
        // Hidden for a first route that shows none, before UIKit shows it;
        // `showBar` follows every route from `willShow` on.
        let shows = barShows(nav) && first.map { bar(of: $0, pushed: false) != .hidden } ?? false
        nav.setNavigationBarHidden(!shows, animated: false)
        stack.hidBar = !shows
        return nav
    }

    /// Exact's record of `nav`, a stack it keeps, and its delegate. More is
    /// one too (iOS), its list UIKit's.
    @discardableResult
    func registerStack(_ nav: UINavigationController) -> NavigationStack {
        stackCount += 1
        let stack = NavigationStack(showsBar: true, order: stackCount)
        stack.controller = nav
        stack.proxy.host = self
        stacks[ObjectIdentifier(nav)] = stack
        stack.proxy.fill(nav) { [weak presenter = livePresenter, label = stack.label] in presenter?.session?.log("hatch navigation \(label): \($0)") }
        stack.faceTint.changed = { [weak self, weak presenter = livePresenter, weak nav] in
            if presenter != nil, let nav { self?.retintBarFaces(in: nav) }
        }
        return stack
    }

    /// Remove `nav`'s Exact stack record, pop watchers, and delegate without firing the
    /// retirement hatch yet, returning the stack when its retirement hatch still needs to run.
    func retireStackRecord(_ nav: UINavigationController) -> NavigationStack? {
        let id = ObjectIdentifier(nav)
        stackWrites.removeValue(forKey: id)
        stackWriteRefusals.removeValue(forKey: id)
        exhaustedStackWrites.removeValue(forKey: id)
        prepareSweeps.removeValue(forKey: id)
        preparePasses.removeValue(forKey: id)
        unwatchPops(nav)
        guard let stack = stacks.removeValue(forKey: id) else { return nil }
        stack.retire()
        return stack.hatched ? stack : nil
    }

    /// A stack Exact retired: its delegate slot leaves Exact, and its handle
    /// goes.
    func retireStack(_ nav: UINavigationController) {
        guard let stack = retireStackRecord(nav) else { return }
        _ = presenter.session?.natives.navigationHatch(nav, built: false, showsBar: stack.showsBar, label: stack.label)
    }

    /// Empty `nav`'s routes and synchronously flush its navigation bar layout so the outgoing bar
    /// cannot retain references to `UINavigationItem`s that move to a successor stack.
    func emptyNavigationController(_ nav: UINavigationController, preservingFront: Bool = false) {
        let kept = preservingFront ? nav.stackFront.filter { !($0 is PlainTab || $0 is PendingTab) } : []
        nav.setViewControllers(kept, animated: false)
        if nav.isViewLoaded {
            UIView.performWithoutAnimation {
                nav.navigationBar.setNeedsLayout()
                nav.navigationBar.layoutIfNeeded()
            }
        }
    }

    /// Detach `nav` from Exact and empty its routes (flushing its navigation bar) before any
    /// retirement hatch callback can install a successor stack adopting those routes.
    func detachReleasedStack(_ nav: UINavigationController) -> NavigationStack? {
        let hatched = retireStackRecord(nav)
        emptyNavigationController(nav, preservingFront: true)
        return hatched
    }

    /// Detach every stack owned by a retiring tab set without firing app callbacks yet,
    /// returning hatched navigation controllers whose retirement hatches run after teardown.
    func detachRetiringStacks(splits: [SplitIOS], stacks retiringStacks: [UIViewController],
                              replacedPinned: [ReplacedPinnedStack],
                              more retiringMore: UINavigationController?) -> [(UINavigationController, NavigationStack)] {
        var hatched: [(UINavigationController, NavigationStack)] = []
        for columns in splits {
            #if os(iOS)
            FrameClock.shared.drop(columns.searchState)
            columns.searchState.showInstalledDetail()
            columns.searchOwner?.detachSearch()
            #endif
            columns.empty.releasePlaceholder()
            for nav in columns.allNavigations {
                if let s = detachReleasedStack(nav) { hatched.append((nav, s)) }
            }
        }
        for owner in retiringStacks {
            let stack = (owner as? PendingTab)?.children.first ?? owner
            if let nav = stack as? UINavigationController {
                if let s = detachReleasedStack(nav) { hatched.append((nav, s)) }
            } else {
                (stack as? PlainTab)?.show(nil)
                prepareSweeps[ObjectIdentifier(stack)] = nil
                preparePasses[ObjectIdentifier(stack)] = nil
                if stack !== owner {
                    prepareSweeps[ObjectIdentifier(owner)] = nil
                    preparePasses[ObjectIdentifier(owner)] = nil
                }
            }
        }
        for entry in replacedPinned {
            if let origNav = entry.original as? UINavigationController, let s = retireStackRecord(origNav) {
                hatched.append((origNav, s))
            } else if let origSplit = entry.originalSplit {
                origSplit.empty.releasePlaceholder()
                for nav in origSplit.allNavigations {
                    if let s = retireStackRecord(nav) { hatched.append((nav, s)) }
                }
            }
        }
        if let retiringMore, let s = detachReleasedStack(retiringMore) {
            hatched.append((retiringMore, s))
        }
        return hatched
    }

    /// `nav` leaves Exact: its record and its delegate go, and its routes and
    /// a plain tab leave it, as they may go into the next containers (a
    /// remount, new tabs); More keeps its list.
    func release(_ nav: UINavigationController) {
        guard let stack = detachReleasedStack(nav) else { return }
        _ = presenter.session?.natives.navigationHatch(nav, built: false, showsBar: stack.showsBar, label: stack.label)
    }

    /// The `navigation` hatch for a stack built before the module connected
    /// (a cold launch's), before any of its routes' hatches run. A changed
    /// `showsBar` moves the content once, journaled (LLP 1075.003 Q3 (c)).
    func hatchNavigation(_ nav: UINavigationController) {
        guard nav !== more, let natives = presenter.session?.natives, natives.hatchesConnected,
              let stack = stacks[ObjectIdentifier(nav)], !stack.hatched else { return }
        prepareBar(nav)
        let before = barShows(nav)
        stack.hatched = true
        let nextShows = hatching(nav) { natives.navigationHatch(nav, built: true, showsBar: stack.showsBar, label: stack.label) }
        guard stacks[ObjectIdentifier(nav)] === stack else { return }
        stack.showsBar = nextShows
        guard barShows(nav) != before else { return }
        showBar(nav, animated: false)
        for case let c as RouteController in nav.viewControllers { c.projectedSource = nil; c.projectedFaces = nil }
        presenter.session?.log("hatch navigation \(stack.label): showsBar changed after the first frame; the content moves once")
    }

    /// Project each route of a stack into its navigation item when its
    /// authored source changed, then run the route hatch — before UIKit lays
    /// the stack out (LLP 1075.003 §3.2, §3.5 "projected defaults"). A plain
    /// tab (PlainTabIOS) has no bar: its route's header is its content.
    @discardableResult
    func prepareRoutes(_ routes: [RouteController], in stack: UIViewController,
                       splitDetail: SplitDetailProjection = .installed, splitListRoot: RouteController? = nil,
                       replacesRoutes: Bool = false) -> [RouteController] {
        let stackID = ObjectIdentifier(stack)
        let nav = stack as? UINavigationController
        let wasRegistered = nav.map { stacks[ObjectIdentifier($0)] != nil } == true
        func stackRetired() -> Bool { wasRegistered && nav.map { stacks[ObjectIdentifier($0)] == nil } == true }
        let initialNavRoutes = nav?.stackRoutes.compactMap { $0 as? RouteController } ?? []
        let initialFront = nav?.stackFront.count ?? 0
        // A split's pushed column (`.supplementary` or `.secondary`) counts as pushed, its first route included (LLP 1127 D7)
        let columns = nav.flatMap { n in (split?.isPushedColumn(n) == true ? split : nil) ?? tabSplits.values.first { $0.detail === n } }
        let detail = columns != nil
        let initialListRoot = liveSplitListRoot(columns)
        var pass = preparePasses[stackID] ?? PreparePass()
        pass.depth += 1
        let depth = pass.depth
        let installedChanged = nav != nil && depth > 1
            && !initialNavRoutes.elementsEqual(pass.baselineNavRoutes, by: ===)
        let routesAuthoritative = replacesRoutes || depth == 1 || installedChanged
        let splitDetailOverride = depth > 1 && splitDetail != .installed && splitDetail != pass.splitDetail
        let listRootOverrideChanged = depth > 1 && splitListRoot != nil && splitListRoot !== pass.splitListRoot
        let liveListRootChanged = depth > 1 && columns != nil && initialListRoot !== pass.baselineListRoot
        let updatesAuthoritative = routesAuthoritative || splitDetailOverride || listRootOverrideChanged || liveListRootChanged
        if updatesAuthoritative {
            pass.epoch &+= 1
            if routesAuthoritative {
                pass.routes = (replacesRoutes || depth == 1) ? routes : initialNavRoutes
                pass.baselineNavRoutes = initialNavRoutes
            }
            pass.baselineListRoot = initialListRoot
            if let splitListRoot {
                pass.splitListRoot = splitListRoot
            } else if replacesRoutes || depth == 1 || liveListRootChanged {
                pass.splitListRoot = nil
            }
            if splitDetail != .installed || replacesRoutes || depth == 1 {
                pass.splitDetail = splitDetail
            }
        }
        preparePasses[stackID] = pass
        let entryStackEpoch = pass.epoch
        defer {
            if var current = preparePasses[stackID] {
                current.depth -= 1
                if current.depth <= 0 {
                    preparePasses.removeValue(forKey: stackID)
                } else {
                    preparePasses[stackID] = current
                }
            }
        }
        let authoritativeRoutes = preparePasses[stackID]?.routes ?? routes
        var snap = PrepareSnapshot(
            seenEpoch: entryStackEpoch,
            seenNavRoutes: initialNavRoutes,
            seenNavFront: initialFront,
            activeRoutes: authoritativeRoutes,
            activeListRoot: preparePasses[stackID]?.splitListRoot,
            activeSplitDetail: preparePasses[stackID]?.splitDetail ?? splitDetail,
            activeFront: initialFront
        )
        snap.rebuildIndices()
        if let nav {
            let wasHatched = stacks[ObjectIdentifier(nav)]?.hatched == true
            hatchNavigation(nav)
            guard !stackRetired() else { return [] }
            if !wasHatched && stacks[ObjectIdentifier(nav)]?.hatched == true { snap.dirty = true }
            if !authoritativeRoutes.isEmpty { prepareBar(nav) }
            #if os(iOS)
            // A bar item's menu (MenuFocusIOS): the next touch on the page under the bar, a sheet's included, restores
            // the focus it set aside
            if stacks[ObjectIdentifier(nav)]?.barPrepared == true { presenter.menus.focus.watch(nav.navigationBar) }
            #endif
        }
        followTablist(authoritativeRoutes, in: stack)
        guard !stackRetired() else { return [] }

        struct ProjectedPosition: Equatable {
            let index: Int
            let count: Int
            let front: Int
            let listRootID: ObjectIdentifier?
            let ownsBack: Bool
            let expandedSplitRoot: Bool
            let successorID: ObjectIdentifier?
        }
        func positionKey(at idx: Int) -> ProjectedPosition {
            let next: RouteController? = if let nav {
                snap.activeRoutes.indices.contains(idx + 1) ? snap.activeRoutes[idx + 1]
                    : idx == 0 ? splitFirstDetail(of: nav, snap.activeSplitDetail) : nil
            } else {
                nil
            }
            let effectiveListRoot = snap.activeListRoot ?? liveSplitListRoot(columns)
            #if os(iOS)
            let ownsBack = routerOwnsBack(at: idx, in: columns, nav: nav,
                                          columnRoutes: detail ? snap.activeRoutes : nil,
                                          listRoot: snap.activeListRoot)
            let expandedSplitRoot = idx == 0 && snap.activeFront == 0
                && columns.map { !$0.isNested(nav) && !$0.settledCollapsed } == true
            #else
            let ownsBack = idx > 0
            let expandedSplitRoot = false
            #endif
            return ProjectedPosition(
                index: idx,
                count: snap.activeRoutes.count,
                front: snap.activeFront,
                listRootID: effectiveListRoot.map(ObjectIdentifier.init),
                ownsBack: ownsBack,
                expandedSplitRoot: expandedSplitRoot,
                successorID: next.map(ObjectIdentifier.init)
            )
        }
        var projectedPositions: [ObjectIdentifier: ProjectedPosition] = [:]
        var deferredIDs = Set<ObjectIdentifier>()
        func markRetry(_ id: ObjectIdentifier) {
            projectedPositions.removeValue(forKey: id)
            if var current = preparePasses[stackID] {
                current.retryRouteIDs.insert(id)
                preparePasses[stackID] = current
            }
        }
        var pending = authoritativeRoutes
        var sweep = 0
        while !pending.isEmpty && sweep < 4 {
            sweep += 1
            for c in pending {
                guard !stackRetired() else { return [] }
                let wasManaged = isLiveRoute(c)
                guard isProjectableRoute(c, wasManaged: wasManaged) else { continue }
                if var current = preparePasses[stackID] {
                    current.retryRouteIDs.remove(ObjectIdentifier(c))
                    preparePasses[stackID] = current
                }
                var activeIndex = 0
                func syncRoutePosition(force: Bool) -> Bool {
                    refreshPrepareSnapshot(&snap, stackID: stackID, nav: nav, columns: columns, force: force)
                    guard let newIndex = snap.activeIndices[ObjectIdentifier(c)] else { return false }
                    activeIndex = newIndex
                    // The bar is each route's (LLP 1115.000 D5.2, D5.3): its header,
                    // the system Back alone on a pushed route with none of its own,
                    // or no bar where the route says so or has nothing to go back to.
                    c.pushed = activeIndex + snap.activeFront > 0 || detail
                    #if os(iOS)
                    c.expandedSplitRoot = activeIndex == 0 && snap.activeFront == 0 && columns.map { !$0.isNested(nav) && !$0.settledCollapsed } == true
                    #endif
                    c.followAllocation()
                    return true
                }
                guard syncRoutePosition(force: false) else { continue }
                c.arriving = nav
                func resolveRouteHeader() -> (transparent: Bool, shape: HeaderShape?, bar: NavigationRules.Bar, shows: Bool, authoredBack: Bool, canGoBack: Bool) {
                    let transparent = RouteGeometry.transparentBar(c.node)
                    let (shape, bar) = barShape(of: c, in: nav)
                    let shows = bar != .hidden
                    let hasAuthoredBack = self.authoredBack(of: c, shape: shape)
                    // Let a root under More go back: UIKit's Back returns to More's list
                    let canGoBack = (activeIndex > 0 || detail ? canInvokeBack(from: c.node) : snap.activeFront > 0) && !hasAuthoredBack
                    return (transparent, shape, bar, shows, hasAuthoredBack, canGoBack)
                }
                #if os(iOS)
                c.prepareEpoch &+= 1
                // Let the enclosing `prepareRoutes` settle loop (or `titleInk`'s post-apply replay) recompute
                // once UIKit's `hidesBackButton` or appearance setter commits.
                if c.writingHidesBack || c.titleInk.applyingAppearance {
                    if c.titleInk.applyingAppearance {
                        markRetry(ObjectIdentifier(c))
                        c.titleInk.recordDeferredPrepare(
                            host: self, stack: stack, routes: snap.activeRoutes,
                            splitDetail: snap.activeSplitDetail, splitListRoot: snap.activeListRoot,
                            replacesRoutes: replacesRoutes
                        )
                    }
                    deferredIDs.insert(ObjectIdentifier(c))
                    continue
                }
                let resolved: ResolvedRouteHeader
                switch settleRouteBack(
                    c,
                    wasManaged: wasManaged,
                    columns: columns,
                    nav: nav,
                    detail: detail,
                    resolve: {
                        let r = resolveRouteHeader()
                        return ResolvedRouteHeader(transparent: r.transparent, shape: r.shape, bar: r.bar,
                                                   shows: r.shows, authoredBack: r.authoredBack, canGoBack: r.canGoBack)
                    },
                    position: { (activeIndex, snap.activeFront, snap.activeRoutes, snap.activeListRoot) },
                    syncPosition: { force in syncRoutePosition(force: force) },
                    stackRetired: stackRetired
                ) {
                case .settled(let header): resolved = header
                case .deferNextTurn:
                    deferredIDs.insert(ObjectIdentifier(c))
                    continue
                case .dropped:
                    guard !stackRetired() else { return [] }
                    continue
                }
                guard !stackRetired() else { return [] }
                let prepareEpoch = c.prepareEpoch
                let transparent = resolved.transparent, shape = resolved.shape, bar = resolved.bar
                let shows = resolved.shows, authoredBack = resolved.authoredBack, canGoBack = resolved.canGoBack
                #else
                let (transparent, shape, bar, shows, authoredBack, canGoBack) = resolveRouteHeader()
                #endif
                if shows {
                    for entry in (shape?.leading ?? []) + (shape?.trailing ?? []) where entry.menu {
                        if let source = presenter.views[entry.id], let invocation = presenter.invocation(of: source), !presenter.menus.isConfirmation(invocation.target) {
                            presenter.menus.rejectActiveMenuProperties(in: invocation.target)
                        }
                    }
                }
                var wroteItem = false
                #if os(iOS)
                if projectBottomToolbar(c, in: nav) { wroteItem = true }
                guard !stackRetired() else { return [] }
                guard isProjectableRoute(c, wasManaged: wasManaged) else { continue }
                if let nav, !nav.stackRoutes.compactMap({ $0 as? RouteController }).elementsEqual(snap.seenNavRoutes, by: ===) {
                    refreshPrepareSnapshot(&snap, stackID: stackID, nav: nav, columns: columns, force: true)
                    guard snap.activeIndices[ObjectIdentifier(c)] != nil else { continue }
                    markRetry(ObjectIdentifier(c))
                    continue
                }
                if c.prepareEpoch != prepareEpoch {
                    markRetry(ObjectIdentifier(c))
                    continue
                }
                #endif
                let scroll = contentScrollView(of: c)
                func makeBarSource(_ key: (HeaderShape.Item) -> String, bar: NavigationRules.Bar,
                                   shape: HeaderShape?, canGoBack: Bool, authoredBack: Bool) -> BarSource {
                    BarSource(bar: bar, family: shape?.family, authored: shape?.authored.map(\.id) ?? [], placed: shape?.placed.map(\.id) ?? [], header: shape?.header.id, heading: shape?.heading?.id, title: shape?.itemTitle(in: c) ?? "", level: shape?.level ?? 0, leading: shape?.leading.map(key) ?? [],
                              trailing: shape?.trailing.map(key) ?? [], group: shape?.group?.source ?? "", canGoBack: canGoBack, pushed: c.pushed, authoredBack: authoredBack)
                }
                let usedPos = positionKey(at: activeIndex)
                let source = makeBarSource(\.source, bar: bar, shape: shape, canGoBack: canGoBack, authoredBack: authoredBack)
                #if os(iOS)
                if let nav {
                    let next = snap.activeRoutes.indices.contains(activeIndex + 1) ? snap.activeRoutes[activeIndex + 1] : activeIndex == 0 ? splitFirstDetail(of: nav, snap.activeSplitDetail) : nil
                    if projectBack(c, before: next, heading: shows ? shape?.title : nil, in: nav) {
                        snap.dirty = true
                        wroteItem = true
                    }
                    guard !stackRetired() else { return [] }
                    guard isProjectableRoute(c, wasManaged: wasManaged) else { continue }
                    if !nav.stackRoutes.compactMap({ $0 as? RouteController }).elementsEqual(snap.seenNavRoutes, by: ===) {
                        refreshPrepareSnapshot(&snap, stackID: stackID, nav: nav, columns: columns, force: true)
                        guard snap.activeIndices[ObjectIdentifier(c)] != nil else { continue }
                        markRetry(ObjectIdentifier(c))
                        continue
                    }
                    if c.prepareEpoch != prepareEpoch {
                        markRetry(ObjectIdentifier(c))
                        continue
                    }
                }
                #endif
                // Defer any nested projection on `c` while an enclosing `project`/`enable` setter is active
                // so UIKit's uncommitted outer write cannot clobber a newer nested value.
                if let inFlight = c.inFlightProject {
                    if inFlight.source != source {
                        c.projectedSource = nil
                        c.projectedFaces = nil
                        c.projectEpoch &+= 1
                    }
                    markRetry(ObjectIdentifier(c))
                    continue
                }
                if c.projectedSource != source {
                    c.projectedSource = nil
                    let prevInFlight = c.inFlightProject
                    defer { c.inFlightProject = prevInFlight }
                    // A button that only turned enabled or disabled (Refresh while it refreshes) changes on its kept
                    // item, as UIKit's own `isEnabled` does, and the header is not projected again.
                    let faces = makeBarSource(\.face, bar: bar, shape: shape, canGoBack: canGoBack, authoredBack: authoredBack)
                    var handledByEnable = false
                    if shows && c.projectedFaces == faces, let shape {
                        c.projectEpoch &+= 1
                        let enableEpoch = c.projectEpoch
                        c.inFlightProject = (source, enableEpoch)
                        let isLive = { !stackRetired() && !c.ended && self.presenter.views[c.node.id] === c.node }
                        switch enable(shape, in: c, stillCurrent: { isLive() && c.projectEpoch == enableEpoch }) {
                        case .applied:
                            c.projectedSource = source
                            handledByEnable = true
                        case .aborted:
                            snap.dirty = true
                            guard !stackRetired() else { return [] }
                            markRetry(ObjectIdentifier(c))
                            continue
                        case .skipped:
                            break
                        }
                    }
                    if !handledByEnable {
                        // Publish cached source/faces only after the full projection completes so
                        // nested re-entrant refreshes cannot run `routeHatch` or `enable` on a partial bar.
                        c.projectedFaces = nil
                        if project(shape, into: c, shows: shows, inFlightSource: source, stackRetired: stackRetired) {
                            c.projectedSource = source
                            c.projectedFaces = faces
                        } else {
                            snap.dirty = true
                            guard !stackRetired() else { return [] }
                            markRetry(ObjectIdentifier(c))
                            continue
                        }
                    }
                    snap.dirty = true
                    wroteItem = true
                    guard !stackRetired() else { return [] }
                    guard isProjectableRoute(c, wasManaged: wasManaged) else { continue }
                    #if os(iOS)
                    if c.prepareEpoch != prepareEpoch {
                        markRetry(ObjectIdentifier(c))
                        continue
                    }
                    #endif
                }
                #if os(iOS)
                c.reconcileHostedBarEdges()
                let field = shows ? shape?.search : nil
                let detailSearch = field?.props["searchResultsPlacement"] == "detail"
                let optedIn = detailSearch || field?.props["accessibilityControls"]?.contains { !$0.isWhitespace } == true
                let ownsResults = split?.searchOwner === c || (detailSearch && tabSplits.values.contains { $0.searchOwner === c })
                let resultsOwner = optedIn && ownsResults ? c : nil
                scope(c, shape: shows && resultsOwner == nil ? shape : nil)
                #endif
                reselectTop(c)
                #if os(iOS)
                barHosted.show(shows ? shape?.hosted.map(\.id) ?? [] : [], in: c)
                #endif
                reselectBottom(c)
                c.paintBackdrop()
                func routeLive() -> Bool {
                    !stackRetired() && isProjectableRoute(c, wasManaged: wasManaged)
                }
                func routeUnchanged() -> Bool {
                    guard routeLive() else { return false }
                    #if os(iOS)
                    if c.prepareEpoch != prepareEpoch { return false }
                    #endif
                    return true
                }
                #if os(iOS)
                if searchField(field, in: c, stack: stack, covered: activeIndex < snap.activeRoutes.count - 1,
                               resultsOwner: resultsOwner, routeLive: routeLive, stillCurrent: routeUnchanged) {
                    wroteItem = true
                }
                if !routeUnchanged() {
                    guard !stackRetired() else { return [] }
                    markRetry(ObjectIdentifier(c))
                    continue
                }
                #endif
                if segmentedTitle(shows ? shape?.segments : nil, in: c) { wroteItem = true }
                if !routeUnchanged() {
                    guard !stackRetired() else { return [] }
                    markRetry(ObjectIdentifier(c))
                    continue
                }
                if richTitle(shows ? shape : nil, in: c) { wroteItem = true }
                if !routeUnchanged() {
                    guard !stackRetired() else { return [] }
                    markRetry(ObjectIdentifier(c))
                    continue
                }
                #if os(iOS)
                let fonts = shows ? barFonts(of: shape, in: c) : nil
                #else
                let fonts: NavigationTitleInk.Fonts? = nil // tvOS's bar title font is not measured: its own stays.
                #endif
                let color = shows ? shape?.heading?.ownUIColor("text_color") : nil
                #if os(iOS)
                let family = shows && shape?.family != nil ? shape.flatMap(HeaderFamily.init) : nil
                if family != nil, let nav { observeHeaderTypography(in: nav) }
                if family != nil || c.titleInk.hasHeaderFamily {
                    if c.titleInk.updateFamily(family, shape: shape, route: c, bar: nav?.navigationBar, color: color, fonts: fonts, transparent: transparent) { wroteItem = true }
                } else {
                    if c.titleInk.update(color, fonts: fonts, item: c.navigationItem, bar: nav?.navigationBar, transparent: transparent) { wroteItem = true }
                }
                #else
                if c.titleInk.update(color, fonts: fonts, item: c.navigationItem, bar: nav?.navigationBar, transparent: transparent) { wroteItem = true }
                #endif
                if !routeUnchanged() {
                    guard !stackRetired() else { return [] }
                    markRetry(ObjectIdentifier(c))
                    continue
                }
                let navChanged = nav.map { !$0.stackRoutes.compactMap({ $0 as? RouteController }).elementsEqual(snap.seenNavRoutes, by: ===) } ?? false
                if wroteItem || navChanged {
                    refreshPrepareSnapshot(&snap, stackID: stackID, nav: nav, columns: columns, force: true)
                    guard let liveIdx = snap.activeIndices[ObjectIdentifier(c)] else { continue }
                    guard positionKey(at: liveIdx) == usedPos else {
                        markRetry(ObjectIdentifier(c))
                        continue
                    }
                    if wroteItem {
                        let postWriteHeader = resolveRouteHeader()
                        let postSource = makeBarSource(\.source, bar: postWriteHeader.bar, shape: postWriteHeader.shape,
                                                       canGoBack: postWriteHeader.canGoBack, authoredBack: postWriteHeader.authoredBack)
                        guard postSource == source else {
                            if c.projectedSource == source { c.projectedSource = nil }
                            markRetry(ObjectIdentifier(c))
                            continue
                        }
                    }
                }
                if hatchRoute(c, in: stack, source: source, scroll: scroll, afterHatch: {
                    #if os(iOS)
                    if let family {
                        c.titleInk.updateFamily(family, shape: shape, route: c, bar: nav?.navigationBar,
                                                color: color, fonts: fonts, transparent: transparent, afterHatch: true)
                    }
                    #endif
                }) {
                    snap.dirty = true
                }
                guard !stackRetired() else { return [] }
                let needsRetry = preparePasses[stackID]?.retryRouteIDs.contains(ObjectIdentifier(c)) == true
                #if os(iOS)
                let searchDeferred = c.writingSearchControllerDepth > 0 || c.searchPlacementDepth > 0
                let stillCurrentEpoch = c.prepareEpoch == prepareEpoch && !needsRetry && !searchDeferred
                #else
                let stillCurrentEpoch = !needsRetry
                #endif
                if stillCurrentEpoch {
                    projectedPositions[ObjectIdentifier(c)] = usedPos
                } else {
                    markRetry(ObjectIdentifier(c))
                }
            }
            guard !stackRetired() else { return [] }
            guard updatesAuthoritative else { break }
            refreshPrepareSnapshot(&snap, stackID: stackID, nav: nav, columns: columns, force: true)
            let retryIDs = preparePasses[stackID]?.retryRouteIDs ?? []
            pending = snap.activeRoutes.enumerated().compactMap { idx, r in
                let id = ObjectIdentifier(r)
                let pos = positionKey(at: idx)
                guard !deferredIDs.contains(id),
                      projectedPositions[id] != pos || retryIDs.contains(id) else { return nil }
                let wasManaged = isLiveRoute(r)
                return isProjectableRoute(r, wasManaged: wasManaged) ? r : nil
            }
        }
        guard !stackRetired() else { return [] }
        if depth == 1 {
            if pending.isEmpty {
                prepareSweeps.removeValue(forKey: stackID)
            } else if updatesAuthoritative {
                let stateSignature = snap.activeRoutes.enumerated().map { idx, r -> PendingRouteSignature in
                    let pos = positionKey(at: idx)
                    let rPushed = idx + pos.front > 0 || detail
                    let (rShape, rBar) = barShape(of: r, in: nav, pushed: rPushed)
                    let rAuthoredBack = authoredBack(of: r, shape: rShape, pushed: rPushed)
                    let rCanGoBack = (idx > 0 || detail ? canInvokeBack(from: r.node) : pos.front > 0) && !rAuthoredBack
                    let desiredSource = BarSource(
                        bar: rBar, family: rShape?.family,
                        authored: rShape?.authored.map(\.id) ?? [],
                        placed: rShape?.placed.map(\.id) ?? [],
                        header: rShape?.header.id, heading: rShape?.heading?.id,
                        title: rShape?.itemTitle(in: r) ?? "", level: rShape?.level ?? 0,
                        leading: rShape?.leading.map(\.source) ?? [],
                        trailing: rShape?.trailing.map(\.source) ?? [],
                        group: rShape?.group?.source ?? "",
                        canGoBack: rCanGoBack, pushed: rPushed, authoredBack: rAuthoredBack
                    )
                    #if os(iOS)
                    let hidesBack = r.projectedHidesBack
                    let backAllowed = r.projectedBackAction?.allowed
                    let backActive = r.projectedBackAction?.active
                    let backOverridden = r.projectedBackAction?.overriddenByHatch
                    #else
                    let hidesBack: Bool? = nil
                    let backAllowed: Bool? = nil
                    let backActive: Bool? = nil
                    let backOverridden: Bool? = nil
                    #endif
                    return PendingRouteSignature(
                        routeID: ObjectIdentifier(r),
                        index: pos.index,
                        count: pos.count,
                        front: pos.front,
                        pushed: rPushed,
                        listRootID: pos.listRootID,
                        successorID: pos.successorID,
                        desiredSource: desiredSource,
                        projectedSource: r.projectedSource,
                        projectedHatch: r.projected,
                        projectedHidesBack: hidesBack,
                        backAllowed: backAllowed,
                        backActive: backActive,
                        backOverridden: backOverridden
                    )
                }
                finishPrepareSweeps(stackID: stackID, stack: stack, pending: pending,
                                    updatesAuthoritative: updatesAuthoritative, stateSignature: stateSignature)
            }
        }
        let finalRoutes = (preparePasses[stackID]?.routes ?? routes).filter { !$0.ended }
        coverLifted(finalRoutes)
        keepExit(finalRoutes, in: nav)
        // A route's header shown or hidden in place; a push or pop sets the
        // bar in `willShow` instead, with UIKit's transition.
        if let nav, nav.transitionCoordinator == nil, let top = nav.topViewController as? RouteController, finalRoutes.contains(top) {
            showBar(nav, animated: nav.view.window != nil)
        }
        return finalRoutes
    }

    /// Whether `node` is a button the bar of a shown route or dialog gives no item, `visibility` hiding
    /// it whole (`HeaderShape.unseen`).
    private func barLeavesOut(_ node: NodeView, of shown: [RouteController]) -> Bool {
        var shapes = shown.map { barShape(of: $0, in: $0.navigationController).0 }
        #if os(iOS)
        let dialogs = shownDialogBars
        shapes += dialogBars.map { id, bar in dialogs.contains { $0 === bar } ? presenter.views[id].flatMap(HeaderShape.dialogBar) : nil }
        #endif
        return shapes.contains { $0?.unseen.contains { $0 === node } == true }
    }

    /// The header shape and the bar a route shows in its stack
    func barShape(of c: RouteController, in nav: UINavigationController?, pushed: Bool? = nil) -> (HeaderShape?, NavigationRules.Bar) {
        guard nav.map(barShows) ?? false else { return (nil, .hidden) }
        let isPushed = pushed ?? c.pushed
        return (HeaderShape.bar(of: c.node, back: backName, backIsUIKits: isPushed), bar(of: c.node, pushed: isPushed))
    }

    /// An app changed `c`'s top or bottom selection, from a hatch, a menu action or anywhere else,
    /// usually where nothing starts a pass. The call records it and asks for the route's
    /// layout. The route's edge passes and the covers they change follow there, as the route
    /// appears, or where a sync, a push or pop, a presentation or a dismissal under way ends. Run in
    /// the call, the passes would write scroll offsets whose events, like the runtime's answer to
    /// the covers, can be applied there, running the route hatch inside the app's call.
    func scrollEdgesChanged(_ c: RouteController) {
        c.scrollEdgesOwed = true
        c.viewIfLoaded?.setNeedsLayout()
    }

    /// The edge passes and covers that apps' selections owe, outside a sync
    func settleScrollEdges() {
        guard !syncing, runOwedScrollEdges() else { return }
        coversChanged()
    }

    /// Run the edge passes that each route owes an app's selection, unless a push or a pop on screen (More's of a plain
    /// tab included), a presentation or a dismissal is under way, whose end runs them, and say whether any ran. A
    /// transition a stack off screen keeps until its tab shows again holds none (`changing`). The caller reports the covers.
    @discardableResult
    func runOwedScrollEdges() -> Bool {
        guard !changing, !moreChanging, !presenter.modalHost.inTransition else { return false }
        return controllers.values.filter(\.scrollEdgesOwed).reduce(false) { runOwedScrollEdges(of: $1) || $0 }
    }

    /// Run the edge passes that `c` owes an app's selection once it is in a stack, whatever is under way, and say
    /// whether they ran. The positions they carry are written once the covers they change are answered
    /// (`writeCarriedScrollsWhenAnswered`).
    @discardableResult
    func runOwedScrollEdges(of c: RouteController) -> Bool {
        guard c.scrollEdgesOwed, c.inStack else { return false }
        c.scrollEdgesOwed = false
        selectScrollEdges(of: c)
        return true
    }

    /// Select `c`'s top and bottom scroll views again, as its stack's pass does.
    func selectScrollEdges(of c: RouteController) {
        guard c.stack != nil else { return }
        #if os(iOS)
        let registered = presenter.owners.edgeScrollers[c.node.id]
        c.registerEdges(top: registered?.top.flatMap { presenter.views[$0] }, bottom: registered?.bottom.flatMap { presenter.views[$0] })
        #endif
        reselectTop(c)
        reselectBottom(c)
    }

    /// The header a bar stands for takes no room from the turn it is lifted,
    /// before UIKit lays its route out (LLP 1115.000 D11.1). UIKit opens a
    /// pushed large title expanded only when the scroll view it follows is at
    /// its controller's top, under the bar, as the transition's first layout
    /// runs (measured on iOS 27: one 10 points lower arrives collapsed, and
    /// moving it up on the next turn does not open it). The cover reached
    /// layout with `reportCovers`, after the push had begun, so a pushed
    /// route's scroller was still below its header's height then, and every
    /// pushed level-1 title arrived inline and expanded only on a pull. So
    /// every sync holds a stack change until the runtime's answer to the
    /// lift is applied (`liftHeld`), then gives it to UIKit
    /// (`deliverCovers`): an answer that comes after a slice in flight lands
    /// in a later batch than the one that lifted.
    private func coverLifted(_ routes: [RouteController]) {
        var lifted = false
        for c in routes {
            for node in c.coveredBarNodes where covers[node.id] != Self.cover(of: node, in: c) {
                covers[node.id] = Self.cover(of: node, in: c)
                lifted = true
            }
        }
        guard lifted else { return }
        // A lift changes the covers as a report does, and is answered as one (`writeCarriedScrollsWhenAnswered`)
        countReport()
        liftReport = coversReported
        presenter.afterBatch { [weak self, weak presenter = livePresenter] in
            guard let self, presenter != nil else { return }
            deliverCovers()
        }
    }

    /// What the bar's projection covers `node` with: a header or a node the
    /// bar replaces lays out only the blocks of the hosted items inside it
    /// (LLP 1141.004 D2: a readout in a glyph line the title takes, under a
    /// partial lift); the search scope's filter, whole.
    static func cover(of node: NodeView, in c: RouteController) -> HostCover { node === c.scoped ? .whole : .bar }

    /// Write the defaults an authored header gives a navigation item, and
    /// lift the header out of the route's layout while the bar shows it. A
    /// route that shows the bar with no header of the bar's (`shape` nil)
    /// is left UIKit's Back button alone: no title and no items, the
    /// button's title read from the route beneath, as UIKit reads it.
    @discardableResult
    private func project(_ shape: HeaderShape?, into c: RouteController, shows: Bool,
                         inFlightSource: BarSource, stackRetired: @escaping () -> Bool) -> Bool {
        c.projectEpoch &+= 1
        let epoch = c.projectEpoch
        c.inFlightProject = (inFlightSource, epoch)
        func isLive() -> Bool { !stackRetired() && !c.ended && presenter.views[c.node.id] === c.node }
        func stillCurrent() -> Bool { isLive() && c.projectEpoch == epoch }
        let item = c.navigationItem
        // A header the bar stops standing for shows its native buttons.
        defer { presenter.controls.syncShown() }
        // The host's hiding goes; CSS's `display` decides (`NodeView.isHidden`
        // keeps the host's word apart: writing CSS's answer kept it hidden).
        for node in c.barNodes { node.isHidden = false }
        c.barNodes = []
        for id in c.barPictures { presenter.views[id]?.drawnByBar = false }
        c.barPictures = []
        if let lifted = c.lifted, lifted !== shape?.header || shape?.authored.isEmpty == false {
            lifted.isHidden = false
            c.lifted = nil
        }
        guard shows else {
            // No stale items: the agent aims at a bar item by its press.
            c.barPresses = []
            c.barItemsMade = [:]; c.barSpaces = [:]; c.barItemDimmed = [:]
            item.leftBarButtonItems = nil
            guard stillCurrent() else { return false }
            item.rightBarButtonItems = nil
            guard stillCurrent() else { return false }
            #if !os(tvOS)
            // A hidden bar's large title still sets where UIKit rests a pull of the route's scroller: a title's height past the top.
            if item.largeTitleDisplayMode != .never {
                item.largeTitleDisplayMode = .never
                guard stillCurrent() else { return false }
            }
            #endif
            return stillCurrent()
        }
        item.title = shape?.itemTitle(in: c)
        guard stillCurrent() else { return false }
        #if EXACT_INSPECT
        c.shownHeader = shape?.header
        c.itemNodes = [:]
        #endif
        // tvOS has no large titles or back button.
        #if !os(tvOS)
        // @ref LLP 1141.001 D7 — a level-1 heading is large wherever its
        // route is, a sheet's too (a Settings sheet's); a heading of another
        // level or none is inline, as a sheet's title is unless its author
        // says otherwise (LLP 1116.020 D2).
        let large: UINavigationItem.LargeTitleDisplayMode = shape?.level == 1 ? .always : .never
        let opens = item.largeTitleDisplayMode == .never && large == .always
        let closes = item.largeTitleDisplayMode != .never && large == .never
        item.largeTitleDisplayMode = large
        guard stillCurrent() else { return false }
        // UIKit lays the bar out for the new mode only at its next layout,
        // which nothing asks for at rest: the expanded title, its inset and
        // its covers stayed until the reader scrolled.
        if closes, let nav = c.navigationController { nav.navigationBar.setNeedsLayout(); nav.view.setNeedsLayout() }
        // A title that turns large again in place (a selection's count back
        // to its heading) opens over a scroller at its start, as UIKit's
        // opens over a table at its top; one scrolled into its content stays
        // collapsed. Left to UIKit, the scroller kept the inline bar's
        // offset, which the bar reads as scrolled, and the title stayed shut.
        // On the next turn: before UIKit lays the bar out for the new mode,
        // pulling the scroller opens nothing.
        if opens, let sv = contentScrollView(of: c), !sv.scrollsItself, sv.refreshControl?.isRefreshing != true,
           sv.contentOffset.y <= 0.5 - sv.adjustedContentInset.top {
            DispatchQueue.main.async { [weak self, weak presenter = livePresenter, weak c, weak sv] in
                guard let self, presenter != nil, let c, let sv, c.navigationController?.topViewController === c,
                      !sv.scrollsItself, sv.refreshControl?.isRefreshing != true,
                      sv.contentOffset.y <= 0.5 - sv.adjustedContentInset.top else { return }
                self.restAtTop(sv, in: c)
            }
        }
        #endif
        c.barPresses = []
        #if os(iOS)
        let filters = c.filterBarItems
        #else
        let filters: [UIBarButtonItem] = []
        #endif
        let leading = shape.map { shown(barItems($0.leading, c, stillCurrent: stillCurrent), in: c) }
        guard stillCurrent() else { return false }
        let trailing = shape.map { shown(barItems(Array($0.trailing.reversed()), c, stillCurrent: stillCurrent), in: c) + filters }
        guard stillCurrent() else { return false }
        let ids = Set(((shape?.leading ?? []) + (shape?.trailing ?? [])).map(\.id))
        c.barItemsMade = c.barItemsMade.filter { ids.contains($0.key) }; c.barItemDimmed = c.barItemDimmed.filter { ids.contains($0.key) }
        c.barSpaces = c.barSpaces.filter { ids.contains($0.key) }
        // Items that come or go on a route that shows animate, as UIKit's own
        // do; a route's first items appear with it.
        let animated = c.barProjected && c.viewIfLoaded?.window != nil && !ExactEnv.agentFreezes
        c.barProjected = true
        if !Self.same(item.leftBarButtonItems, leading) { item.setLeftBarButtonItems(leading, animated: animated) }
        guard stillCurrent() else { return false }
        if !Self.same(item.rightBarButtonItems, trailing) { item.setRightBarButtonItems(trailing, animated: animated) }
        guard stillCurrent() else { return false }
        #if os(iOS)
        c.reconcileHostedBarEdges()
        #endif
        if let shape {
            if shape.authored.isEmpty {
                shape.header.isHidden = true
                c.lifted = shape.header
            } else {
                c.barNodes = shape.placed
                for node in c.barNodes { node.isHidden = true }
            }
            // A picture a face draws (a bar item's or title avatar's photo) loads although its header is hidden.
            let titlePicture = HeaderShape.presented(shape.group, segments: shape.segments)?.avatar?.pictureNode
            c.barPictures = (shape.leading + shape.trailing).compactMap { $0.badge?.pictureNode } + (titlePicture.map { [$0] } ?? [])
            for id in c.barPictures { presenter.views[id]?.drawnByBar = true }
            if !c.barPictures.isEmpty { presenter.session?.rasters?.visibilityChanged() }
        }
        return stillCurrent()
    }

    /// The bar items of `items` the bar shows: on iOS, a readout's only while
    /// its element has a size, so UIKit brings it in and takes it out at that
    /// size (`BarHosted`, LLP 1141.004 D3), and a group's space only between
    /// two items.
    func shown(_ items: [UIBarButtonItem], in c: RouteController) -> [UIBarButtonItem] {
        #if os(iOS)
        let shown = items.filter(HostedItemView.shows)
        guard shown.count < items.count else { return items }
        let spaces = Set(c.barSpaces.values.map(ObjectIdentifier.init))
        let space = { (i: Int) in spaces.contains(ObjectIdentifier(shown[i])) }
        return shown.indices.filter { !space($0) || ($0 > 0 && $0 < shown.count - 1 && !space($0 + 1)) }.map { shown[$0] }
        #else
        items
        #endif
    }

    /// Project `c`'s bar again, its hatch after it: a hosted item came or went
    /// with no change to the header (`BarHosted`).
    func projectBar(of c: RouteController) {
        guard c.host === self, let stack = c.stack else { return }
        prepareRoutes(stack.stackRoutes.compactMap { $0 as? RouteController }, in: stack)
    }

    /// A picture a bar face draws (`BadgeFace`) arrived: its stack's bars
    /// are projected again, with the picture in the face.
    func barPictureArrived(_ node: NodeView) {
        for current in ViewPresentation.controllers(for: node) {
            guard let route = current as? RouteController, route.host === self, let stack = route.stack else { continue }
            prepareRoutes(stack.stackRoutes.compactMap { $0 as? RouteController }, in: stack)
            return
        }
    }

    /// A header's tablist of text tabs is the item's title view: a segmented
    /// control whose selection is the tabs' `aria-selected`, a tap on a
    /// segment pressing its tab (§9.8), as the content's segmented control
    /// does (LLP 1035.001 D10). The heading stays the item's title, which
    /// the back button on the next route reads.
    @discardableResult
    private func segmentedTitle(_ list: NodeView?, in c: RouteController) -> Bool {
        let tabs = list.map(HeaderShape.titleTabs) ?? []
        for tab in tabs { tab.rejectNativeActiveProperties(on: "UISegmentedControl") }
        guard !tabs.isEmpty else {
            var wrote = false
            if let old = c.titleSegments?.control, c.navigationItem.titleView === old { c.navigationItem.titleView = nil; wrote = true }
            c.titleSegments = nil
            return wrote
        }
        let segments = c.titleSegments ?? TitleSegments(host: self)
        c.titleSegments = segments
        let control = segments.control
        segments.press.tabs = tabs.map(\.id)
        let titles = tabs.map { tab in
            if case .title(let words)? = tab.segmentFace { return words }
            return tab.drawnName
        }
        var wrote = false
        if control.numberOfSegments != titles.count {
            control.removeAllSegments()
            segments.press.settled = UISegmentedControl.noSegment
            for (i, t) in titles.enumerated() { control.insertSegment(withTitle: t, at: i, animated: false) }
            wrote = true
        } else {
            for (i, t) in titles.enumerated() where control.titleForSegment(at: i) != t { control.setTitle(t, forSegmentAt: i); wrote = true }
        }
        let selected = tabs.firstIndex { $0.props["accessibilitySelected"] == "true" } ?? UISegmentedControl.noSegment
        let pending = control.isTracking || control.selectedSegmentIndex != segments.press.settled
        if control.selectedSegmentIndex != selected, !pending { control.selectedSegmentIndex = selected; wrote = true }
        if control.selectedSegmentIndex == selected { segments.press.settled = selected }
        control.accessibilityIdentifier = list?.props["testId"]
        control.segmentLabels = zip(tabs, titles).map { tab, title in
            LabelledSegmentedControl.segmentLabel(tab, fallbackTitle: title)
        }
        control.segmentIDs = tabs.map { $0.props["testId"] }
        control.segmentOwners = tabs.map(\.id)
        control.segmentUnavailable = tabs.map { $0.disabled || $0.ariaUnavailable }
        for (index, tab) in tabs.enumerated() { control.setEnabled(!tab.disabled, forSegmentAt: index) }
        segments.fit(titles)
        if c.navigationItem.titleView !== control { c.navigationItem.titleView = control; wrote = true }
        return wrote
    }

    /// Select the top edge's scroller again where the route's selection differs (an app gave the edge back with nil), and
    /// lay the bar out for a pushed large title. A large title collapses with the scroller the route registers on its top
    /// edge (`registerEdges`, LLP 1123 rule 4).
    private func reselectTop(_ c: RouteController) {
        guard c.contentScrollView(for: .top) !== c.wantedTopScroll else { return }
        c.projectContentScrollView(c.automaticTopScroll, for: .top)
        c.navigationController?.navigationBar.setNeedsLayout()
    }

    /// Select the bottom edge's scroller again where the route's selection differs: the one the route registers there
    /// (`registerEdges`), whose insets and policy D14's writer holds.
    private func reselectBottom(_ c: RouteController) {
        if c.contentScrollView(for: .bottom) !== c.automaticBottomScroll { c.projectContentScrollView(c.automaticBottomScroll, for: .bottom) }
    }

    /// The bar's appearance at a scroller's top edge for a transparent bar:
    /// nothing drawn until the content scrolls under it, UIKit's own
    /// standard appearance then (`UINavigationBarAppearance`, "Customizing
    /// Your App's Navigation Bar").
    static let clearScrollEdge: UINavigationBarAppearance = {
        let appearance = UINavigationBarAppearance()
        appearance.configureWithTransparentBackground()
        return appearance
    }()

    /// A drawn bar item (`BadgeFace`) is an image for one
    /// appearance: a new colour scheme or contrast projects each live
    /// stack's bars again, and only an item whose face changed is drawn
    /// again. The change is heard in the Exact view's own trait change,
    /// before UIKit has given the views under it their new traits, which the
    /// faces read; the window's `updateTraitsIfNeeded` gives them theirs now,
    /// with its callbacks sent synchronously (UIView.h). A stack still
    /// showing an ended route (a sheet going away) is left alone.
    func appearanceChanged() {
        for nav in allNavigations {
            let before = nav.stackRoutes.compactMap { $0 as? RouteController }
            guard !before.isEmpty, before.allSatisfy({ controllers[$0.node.id] === $0 }) else { continue }
            nav.viewIfLoaded?.window?.updateTraitsIfNeeded()
            let routes = nav.stackRoutes.compactMap { $0 as? RouteController }
            guard !routes.isEmpty, routes.allSatisfy({ controllers[$0.node.id] === $0 }) else { continue }
            prepareRoutes(routes, in: nav)
        }
    }

    /// Keep the primary owner in the root's authored scroller. For a route's
    /// replacement, register it before its first native layout, preserving Back.
    /// A route whose registered scroller changed its backend hands UIKit the new one.
    func scrollBackendChanged(_ node: NodeView) {
        if node === container {
            fitOwner()
            return
        }
        for current in ViewPresentation.controllers(for: node, layout: true) {
            if let route = current as? RouteController, route.host === self, let stack = route.stack {
                guard route.collapseScroll === node || route.edgeScroll === node || (node.scrollView != nil && contentScroller(of: route) === node) else { return }
                #if os(iOS)
                // The bars follow the node's new scroll view now, not at the next batch's edge pass
                route.registerEdges(top: route.collapseScroll, bottom: route.edgeScroll)
                #endif
                prepareRoutes(stack.stackRoutes.compactMap { $0 as? RouteController }, in: stack)
                return
            }
        }
    }

    /// The physical backend owned by a content node.
    func shownScroll(_ node: NodeView?) -> UIScrollView? { node?.scrollView }

    func element(named name: String, in route: NodeView) -> NodeView? {
        presenter.carrying("id").first { $0.props["id"] == name && ($0 === route || $0.isDescendant(of: route)) }
    }

    /// The live node a route (by key) holds under an HTML id: a hatch's
    /// `route.element(id)` (LLP 1075.003 §3.4).
    func resolve(route key: String, id: String) -> NodeView? {
        guard let route = controllers.values.first(where: { $0.key == key && presenter.views[$0.node.id] === $0.node })?.node else { return nil }
        return element(named: id, in: route)
    }

    /// The app's delegate for a controller whose own slot Exact keeps
    /// (`ForwardingDelegate.give`).
    func setAppDelegate(_ controller: AnyObject, _ delegate: AnyObject?) {
        if let tabs = controller as? UITabBarController, tabs === tabController {
            tabProxy?.give(delegate as? UITabBarControllerDelegate)
            return
        }
        guard let nav = controller as? UINavigationController, let stack = stacks[ObjectIdentifier(nav)] else { return }
        stack.proxy.give(delegate as? UINavigationControllerDelegate)
    }
}
#endif
