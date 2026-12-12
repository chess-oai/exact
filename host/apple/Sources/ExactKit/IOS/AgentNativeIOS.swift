// @ref LLP 1080.001 — the UIKit walks behind `layout <target> native` and
// `layout agree` (the shared half is `AgentNative.swift`). Ownership is by
// identity: a subview is accounted for when it is a live node's view, a
// parked or leaving tree's, or one of the views the presenter and its hosts
// are known to add (D3's closed list, `inspectionAccount`). Only the private
// views UIKit hangs in a scroll view (its indicators, edge effect and large
// title) are matched by class, and only where they hang.
// Strays are judged only in a subview list Exact owns (`inspectionJudges`);
// inside a platform view — a text view, a web view, a control, a
// controller's view — what is not a node is counted `opaque`, and any node
// found there is still matched. The walks are the presenter's, so a test
// drives them with frames of its own; the agent gathers their inputs.
#if os(iOS) || os(tvOS)
import UIKit

/// Where a running scroll shows (LLP 1012 `layout`, ruled 2026-11-12). UIKit
/// draws a scroller at its presentation layer's offset; its model offset,
/// which `box` and `contentOffset` read, is where an animated scroll is
/// headed. One per `layout` read, each scroller's shift found once.
final class PresentedScrolls {
    private let viewport: UIScrollView
    private var shifts: [ObjectIdentifier: CGPoint] = [:]
    init(_ viewport: UIScrollView) { self.viewport = viewport }

    /// How far `v`'s box shows from its model box, in the viewport's space:
    /// each enclosing scroller's model offset less its presented one, carried
    /// through the scroller's transform.
    func shift(of v: UIView) -> CGPoint {
        var total = CGPoint.zero, above = v.superview
        while let s = above {
            if let sv = s as? UIScrollView {
                let d = shift(sv)
                total.x += d.x; total.y += d.y
            }
            if s === viewport { break }
            above = s.superview
        }
        return total
    }

    private func shift(_ sv: UIScrollView) -> CGPoint {
        if let known = shifts[ObjectIdentifier(sv)] { return known }
        let model = sv.bounds.origin, presented = Agent.presentedOffset(sv)
        var d = CGPoint.zero
        if presented != model {
            let a = sv.convert(model, to: viewport), b = sv.convert(presented, to: viewport)
            d = CGPoint(x: a.x - b.x, y: a.y - b.y)
        }
        shifts[ObjectIdentifier(sv)] = d
        return d
    }
}

extension Agent {
    /// The offset UIKit draws `sv` at: its presentation layer's, else its model's.
    static func presentedOffset(_ sv: UIScrollView) -> CGPoint { sv.layer.presentation()?.bounds.origin ?? sv.bounds.origin }

    /// A scroller's `sx`/`sy` (LLP 1012 `layout`): the presented offset, and
    /// while a running scroll is headed elsewhere, that `target` too. `left`
    /// and `top` are added on x and y (CSS scrollLeft and scrollTop under a
    /// list's insets).
    static func offset(of sv: UIScrollView, left: CGFloat = 0, top: CGFloat = 0) -> [String: Any] {
        let shown = presentedOffset(sv), model = sv.bounds.origin
        let sx = r2(shown.x + left), sy = r2(shown.y + top), tx = r2(model.x + left), ty = r2(model.y + top)
        return sx == tx && sy == ty ? ["sx": sx, "sy": sy] : ["sx": sx, "sy": sy, "target": ["sx": tx, "sy": ty]]
    }
}

/// UIKit's large title view, hosted either inside the navigation bar or at the top edge of the scroller it follows
/// (iOS 26 and later). No public API names it, so agent code matches it by class in those two places only.
private func isLargeTitleView(_ view: UIView) -> Bool {
    String(describing: Swift.type(of: view)) == "_UINavigationBarLargeTitleView"
}

#if os(iOS)
/// A control a bar shows (an item's button, a search field, a segmented control): its words may be the title's, but it
/// is no title. Bar buttons handle control events even when another view covers them.
private func isBarControl(_ view: UIView) -> Bool {
    view is UIButton || view is UISearchBar || view is UITextField || view is UISegmentedControl
        || (view as? UIControl)?.allControlEvents.isEmpty == false
}

/// A title lookup that would read more than `limit` views of `place` to settle which label shows the title.
package struct TitleLookupLimit: Error {
    /// A bar's views, or the scroller's own subviews (its content view, or a list's shown cells, and UIKit's few) and
    /// its large title view's.
    package static let limit = 512
    /// Where the lookup stopped: the navigation bar, or the scroller it follows.
    package let place: String
}

/// Each view in `roots` and under them that shows in `space` (not hidden, not transparent, in sight through `visible`
/// and every view that clips it) with its frame and the area it shows through, until `visit` returns false. A view in
/// `skipped`, a bar control, and what they hold are passed over. `read` views of `place` were read already to choose
/// `roots`; a failure where the walk would read more than `TitleLookupLimit.limit` in all. A view is queued only while
/// the views left to read cover the whole queue.
private func walkShown(_ roots: [UIView], read: Int = 0, of place: String, in space: UIView, visible: CGRect, skipping skipped: [UIView],
                       _ visit: (_ view: UIView, _ frame: CGRect, _ clip: CGRect) -> Bool) -> Result<Void, TitleLookupLimit> {
    precondition(read >= 0 && read <= TitleLookupLimit.limit, "the views read to choose the roots are within the limit")
    var unread = TitleLookupLimit.limit - read
    guard roots.count <= unread else { return .failure(TitleLookupLimit(place: place)) }
    var pending = roots.map { (view: $0, clip: visible) }
    while let (view, clip) = pending.popLast() {
        assert(pending.count < unread, "every queued view is within the views left to read")
        unread -= 1
        guard !view.isHidden, view.alpha > 0.01, !skipped.contains(view), !isBarControl(view) else { continue }
        let frame = view.convert(view.bounds, to: space)
        let port = view.clipsToBounds ? clip.intersection(frame) : clip
        guard !port.isEmpty else { continue }
        guard visit(view, frame, clip) else { return .success(()) }
        let children = view.subviews
        guard pending.count + children.count <= unread else { return .failure(TitleLookupLimit(place: place)) }
        pending += children.map { ($0, port) }
    }
    return .success(())
}

/// Whether `a` and `b` occupy the same box within half a point (Liquid Glass can draw title copies at one frame).
private func sameBox(_ a: CGRect, _ b: CGRect) -> Bool {
    a.insetBy(dx: -0.5, dy: -0.5).contains(b) && b.insetBy(dx: -0.5, dy: -0.5).contains(a)
}

/// Whether `view` is an accessibility element with no `accessibilityElementsHidden` ancestor below `stop`.
private func isAccessibilityExposed(_ view: UIView, upTo stop: UIView) -> Bool {
    guard view.isAccessibilityElement else { return false }
    return sequence(first: view, next: \.superview)
        .prefix(while: { $0 !== stop })
        .allSatisfy { !$0.accessibilityElementsHidden }
}

/// Orders same-frame title labels with accessibility-exposed ones first so single-view callers (`layout`,
/// `drawnTitleLabel`) pick an exposed representative while `tree --ax` keeps every same-frame candidate.
private func prioritizingExposed(_ labels: [UILabel], upTo stop: UIView) -> [UILabel] {
    guard labels.count > 1 else { return labels }
    let exposed = labels.filter { isAccessibilityExposed($0, upTo: stop) }
    if exposed.isEmpty || exposed.count == labels.count { return labels }
    return exposed + labels.filter { !isAccessibilityExposed($0, upTo: stop) }
}

/// Labels matching a candidate title text at one visual box (`sameBox`), recorded once during a bounded `walkShown`
/// pass so title-vs-subtitle disambiguation never re-walks `superview.subviews` or re-reads `UILabel.text`.
private struct TitleBox {
    let text: String
    let frame: CGRect
    var parents: Set<ObjectIdentifier>
    var labels: [UILabel]
}

/// Collects matching title and subtitle labels into at most two distinct `(text, frame)` boxes during one bounded
/// walk, then drops a generated plain subtitle box below its title box in the same non-root container.
private struct TitleCollector {
    private var boxes: [TitleBox] = []
    private(set) var ambiguous = false

    /// Records `label` (already verified visible and matching a target text). Returns `false` once a third distinct
    /// `(text, frame)` box proves the lookup ambiguous.
    mutating func add(_ label: UILabel, text: String, frame: CGRect, in space: UIView) -> Bool {
        let parent = label.superview.flatMap { $0 === space ? nil : ObjectIdentifier($0) }
        if let index = boxes.firstIndex(where: { $0.text == text && sameBox($0.frame, frame) }) {
            boxes[index].labels.append(label)
            if let parent { boxes[index].parents.insert(parent) }
            return true
        }
        guard boxes.count < 2 else { ambiguous = true; return false }
        boxes.append(TitleBox(text: text, frame: frame, parents: parent.map { [$0] } ?? [], labels: [label]))
        return true
    }

    /// Resolves the unique title box, removing UIKit's generated plain subtitle sitting strictly below and horizontally
    /// overlapping its title in a shared non-root container.
    func resolve(in space: UIView, subtitlePairs pairs: [(title: String, subtitle: String)]) -> [UILabel]? {
        guard !ambiguous, !boxes.isEmpty else { return nil }
        if boxes.count == 1 { return prioritizingExposed(boxes[0].labels, upTo: space) }
        assert(boxes.count == 2, "at most two distinct boxes are kept before ambiguity stops the walk")
        let a = boxes[0], b = boxes[1]
        func isSubtitle(_ sub: TitleBox, below title: TitleBox) -> Bool {
            guard pairs.contains(where: { $0.title == title.text && $0.subtitle == sub.text }),
                  !title.parents.isDisjoint(with: sub.parents),
                  !sameBox(title.frame, sub.frame) else { return false }
            return title.frame.minY < sub.frame.minY && title.frame.maxY < sub.frame.maxY
                && title.frame.maxX > sub.frame.minX && sub.frame.maxX > title.frame.minX
        }
        if isSubtitle(b, below: a) { return prioritizingExposed(a.labels, upTo: space) }
        if isSubtitle(a, below: b) { return prioritizingExposed(b.labels, upTo: space) }
        return nil
    }
}

extension UINavigationItem {
    /// The views that show beside the title and are none of it: the title view, which UIKit shows inline in the
    /// title's place, and the views shown under the title (a search scope's segments, say), which UIKit mounts in the
    /// bar or beside a large title.
    fileprivate var besideTitle: [UIView] {
        var views = [titleView].compactMap { $0 }
        if #available(iOS 26.0, *) { views += [subtitleView, largeSubtitleView].compactMap { $0 } }
        return views
    }

    /// The text UIKit renders for the inline title when `titleView` is nil (iOS 26+: `attributedTitle` overrides
    /// `title`).
    fileprivate var drawnInlineTitleText: String? {
        guard titleView == nil else { return nil }
        if #available(iOS 26.0, *), let attributed = attributedTitle { return String(attributed.characters) }
        return title
    }

    /// The text UIKit renders for the large title (iOS 26+: `largeTitle` overrides `attributedTitle` and `title`;
    /// `attributedTitle` is ignored while `titleView` is non-nil).
    fileprivate var drawnLargeTitleText: String? {
        if #available(iOS 26.0, *) {
            if let large = largeTitle { return large }
            if titleView == nil, let attributed = attributedTitle { return String(attributed.characters) }
        }
        return title
    }

    /// The text UIKit renders for a plain inline subtitle below the inline title (iOS 26+), or nil when suppressed
    /// by `titleView` or `subtitleView`.
    fileprivate var plainInlineSubtitleText: String? {
        guard #available(iOS 26.0, *), titleView == nil, subtitleView == nil else { return nil }
        if let attributed = attributedSubtitle { return String(attributed.characters) }
        return subtitle
    }

    /// The text UIKit renders for a plain large subtitle below the large title (iOS 26+), or nil when suppressed by
    /// `largeSubtitleView`. Follows `UINavigationItem`'s precedence: `largeAttributedSubtitle`, `largeSubtitle`,
    /// `attributedSubtitle`, then `subtitle`.
    fileprivate var plainLargeSubtitleText: String? {
        guard #available(iOS 26.0, *), largeSubtitleView == nil else { return nil }
        if let attributed = largeAttributedSubtitle { return String(attributed.characters) }
        if let large = largeSubtitle { return large }
        if let attributed = attributedSubtitle { return String(attributed.characters) }
        return subtitle
    }
}

extension UINavigationBar {
    /// All shown labels that display the top item's title at one place in the bar, inline or large: in sight, outside
    /// every item's frame, inside a heading or a control of its own size (UIKit can wrap the inline label in a control
    /// sized to its text). Labels inside UIKit's large title view match only the effective large title
    /// (`largeTitle ?? attributedTitle ?? title`); labels outside it match the effective inline title
    /// (`attributedTitle ?? title`), or `largeTitle` as well in a vertical bar (which renders `largeTitle` in its title
    /// control). Same-frame copies (Liquid Glass) are all kept, accessibility-exposed ones first. When UIKit draws a
    /// plain subtitle below the title (iOS 26+), that subtitle sibling is dropped from the collected candidates before
    /// checking ambiguity. Not searched: inline bars with a `titleView`, the items' own views, the item's title view
    /// and subtitle views, and controls. Nil where no such label shows, or two do in different places; a failure where
    /// settling it would read more than `TitleLookupLimit.limit` of the bar's views.
    package func drawnTitleLabels(_ title: String) -> Result<[UILabel], TitleLookupLimit>? {
        guard !title.isEmpty, let item = topItem, item.title == title, let window else { return nil }
        let canShowLarge = prefersLargeTitles && item.largeTitleDisplayMode != .never
        let inlineTitle = item.drawnInlineTitleText.flatMap { $0.isEmpty ? nil : $0 }
        let largeTitle = canShowLarge ? item.drawnLargeTitleText.flatMap { $0.isEmpty ? nil : $0 } : nil
        guard inlineTitle != nil || largeTitle != nil else { return nil }
        let items = (item.leftBarButtonItems ?? []) + (item.rightBarButtonItems ?? [])
        let skipped = items.compactMap(\.customView) + item.besideTitle
        let itemFrames = items.filter { !$0.isHidden }.compactMap { $0.frame(in: self) }
        var subtitlePairs: [(title: String, subtitle: String)] = []
        if let largeTitle, let sub = item.plainLargeSubtitleText { subtitlePairs.append((largeTitle, sub)) }
        if let inlineTitle, let sub = item.plainInlineSubtitleText { subtitlePairs.append((inlineTitle, sub)) }
        var visible = bounds.intersection(convert(window.bounds, from: window))
        var ancestor = superview
        while let view = ancestor {
            if view.clipsToBounds { visible = visible.intersection(convert(view.bounds, from: view)) }
            ancestor = view.superview
        }
        let verticalBar = traitCollection.placesVerticalBar
        var collector = TitleCollector()
        let walk = walkShown(subviews, of: "the navigation bar", in: self, visible: visible, skipping: skipped) { view, frame, clip in
            guard let label = view as? UILabel, let text = label.text,
                  text == inlineTitle || text == largeTitle,
                  !clip.intersection(frame).isEmpty else { return true }
            let middle = CGPoint(x: frame.midX, y: frame.midY)
            let owners = sequence(first: view, next: \.superview).prefix { $0 !== self }
            let inLarge = owners.contains(where: isLargeTitleView)
            let matchesTitle = inLarge ? text == largeTitle : (text == inlineTitle || (verticalBar && text == largeTitle))
            guard matchesTitle,
                  !itemFrames.contains(where: { $0.contains(middle) }),
                  owners.contains(where: { $0.accessibilityTraits.contains(.header) ||
                      $0 is UIControl && sameBox($0.convert($0.bounds, to: self), frame) }) else { return true }
            return collector.add(label, text: text, frame: frame, in: self)
        }
        if case .failure(let limit) = walk { return .failure(limit) }
        return collector.resolve(in: self, subtitlePairs: subtitlePairs).map { .success($0) }
    }

    /// One representative label for `drawnTitleLabels`, preferring an accessibility-exposed label.
    package func drawnTitleLabel(_ title: String) -> Result<UILabel, TitleLookupLimit>? {
        drawnTitleLabels(title)?.map { $0[0] }
    }

    /// The large title label(s) where UIKit hangs them in `scroll`, the scroller the bar follows (a route's, iOS 26
    /// and later): at one place in UIKit's large title view there, saying the top item's effective large title
    /// (`largeTitle ?? title`) as a heading, with some of their area in sight through every view that clips them. When
    /// UIKit draws a plain large subtitle with the same text, that subtitle sibling below the title is dropped from the
    /// collected candidates before checking ambiguity. Not searched: before iOS 26 (where UIKit keeps large titles in
    /// the bar), the scroller's content, the item's subtitle views, and controls. Nil where no such label shows, or two
    /// do in different places; a failure where settling it would read more than `TitleLookupLimit.limit` views.
    package func drawnLargeTitleLabels(_ title: String, in scroll: UIScrollView) -> Result<[UILabel], TitleLookupLimit>? {
        guard #available(iOS 26.0, *), !title.isEmpty, prefersLargeTitles, let item = topItem, item.title == title,
              item.largeTitleDisplayMode != .never, let largeTitle = item.drawnLargeTitleText, !largeTitle.isEmpty,
              let window = scroll.window, RouteGeometry.shownBar(scroll) != nil else { return nil }
        var visible = scroll.convert(window.bounds, from: window)
        for view in sequence(first: scroll as UIView, next: \.superview) where view.clipsToBounds {
            visible = visible.intersection(scroll.convert(view.bounds, from: view))
        }
        // Each of the scroller's subviews is read once for its class.
        let place = "the scroller the navigation bar follows", roots = scroll.subviews
        guard roots.count <= TitleLookupLimit.limit else { return .failure(TitleLookupLimit(place: place)) }
        let subtitlePairs = item.plainLargeSubtitleText.map { [(title: largeTitle, subtitle: $0)] } ?? []
        var collector = TitleCollector()
        let walk = walkShown(roots.filter(isLargeTitleView), read: roots.count, of: place, in: scroll, visible: visible,
                             skipping: item.besideTitle) { view, frame, clip in
            guard let label = view as? UILabel, let text = label.text, text == largeTitle,
                  !clip.intersection(frame).isEmpty,
                  sequence(first: view, next: \.superview).prefix(while: { $0 !== scroll }).contains(where: { $0.accessibilityTraits.contains(.header) }) else { return true }
            return collector.add(label, text: text, frame: frame, in: scroll)
        }
        if case .failure(let limit) = walk { return .failure(limit) }
        return collector.resolve(in: scroll, subtitlePairs: subtitlePairs).map { .success($0) }
    }

    /// Whether `control` is UIKit's inline title wrapper rather than a Back button: it handles no bar-control events
    /// and holds a shown label saying `title` sized to `control`'s own box or marked as a heading. Bounded to
    /// `control`'s own subtree so a crowded bar elsewhere cannot defeat the check; returns `.failure` when `control`
    /// itself holds more than `TitleLookupLimit.limit` views and cannot be settled.
    private func isInlineTitleControl(_ control: UIControl, title: String?, box: CGRect) -> Result<Bool, TitleLookupLimit> {
        precondition(!isBarControl(control), "bar controls are settled before walking for an inline title")
        guard let title, !title.isEmpty else { return .success(false) }
        var matched = false
        let walk = walkShown(control.subviews, of: "a navigation bar control", in: self,
                             visible: control.clipsToBounds ? box : bounds, skipping: []) { view, frame, clip in
            guard let label = view as? UILabel, label.text == title, !clip.intersection(frame).isEmpty else { return true }
            let owners = sequence(first: view, next: \.superview).prefix { $0 !== control }
            if sameBox(box, frame) || owners.contains(where: { $0.accessibilityTraits.contains(.header) }) {
                matched = true
                return false
            }
            return true
        }
        switch walk {
        case .success: return .success(matched)
        case .failure(let limit):
            assert(!matched, "a matched title stops walkShown with success")
            return .failure(limit)
        }
    }

    /// UIKit projects Back's effective item into the rail. In a horizontal bar its default
    /// Back is the leading control, ahead of the items that supplement it (LLP 1080.000 §13).
    package func drawnBackControl() -> UIControl? {
        guard let backItem, let item = topItem, !item.hidesBackButton,
              item.leftBarButtonItems?.isEmpty != false || item.leftItemsSupplementBackButton else { return nil }
        #if EXACT_INSPECT
        let key = "_effectiveBackBarButtonItem"
        let effective = backItem.backBarButtonItem ?? (backItem.responds(to: NSSelectorFromString(key)) ? backItem.value(forKey: key) as? UIBarButtonItem : nil)
        if let control = effective?.projectedControl(in: window) as? UIControl {
            return RouteGeometry.shownBar(control) as? UIControl
        }
        #endif
        // On an ordinary iPhone or iPad this can measure an app button directly behind a hidden, transparent or detached
        // Back because UIKit supplies no view for default Back and the horizontal bar still needs its box (LLP 1035.003).
        return drawnBackControlPublicFallback()
    }

    /// Horizontal-bar fallback for locating UIKit's default Back control without reading
    /// `_effectiveBackBarButtonItem`. Excludes UIKit's inline title control (which two
    /// trailing buttons can shift into the leading half on iOS 27), header-trait controls,
    /// custom item views, and projected non-Back item controls. Prefers a unique positively
    /// identified bar control over an unclassified non-bar control whose inline-title check
    /// hit `TitleLookupLimit`.
    package func drawnBackControlPublicFallback() -> UIControl? {
        guard backItem != nil, let item = topItem, !item.hidesBackButton,
              item.leftBarButtonItems?.isEmpty != false || item.leftItemsSupplementBackButton,
              !traitCollection.placesVerticalBar, RouteGeometry.shownBar(self) != nil else { return nil }
        let rtl = effectiveUserInterfaceLayoutDirection == .rightToLeft
        let items = (item.leftBarButtonItems ?? []) + (item.rightBarButtonItems ?? [])
        let custom = items.compactMap(\.customView)
        let otherFrames = items.filter { !$0.isHidden }.compactMap { $0.frame(in: self) }
        #if EXACT_INSPECT
        let otherControls = items.compactMap { $0.projectedControl(in: window) }
        #else
        let otherControls: [UIView] = []
        #endif
        let inlineTitle = item.drawnInlineTitleText
        var barBack: UIControl?, otherBack: UIControl?, indeterminate = false, pending = subviews
        while let view = pending.popLast() {
            guard !view.isHidden, view.alpha > 0.01, view.isUserInteractionEnabled,
                  view !== item.titleView,
                  !custom.contains(view), !otherControls.contains(where: { $0 === view }),
                  !view.accessibilityTraits.contains(.header),
                  !(view is UISearchBar || view is UITextField || view is UISegmentedControl) else { continue }
            guard let control = view as? UIControl else { pending += view.subviews; continue }
            let box = control.convert(control.bounds, to: self), mid = CGPoint(x: box.midX, y: box.midY)
            guard bounds.contains(mid), (rtl ? mid.x > bounds.midX : mid.x < bounds.midX),
                  !otherFrames.contains(where: { $0.contains(mid) }),
                  item.titleView?.isDescendant(of: control) != true,
                  hitTest(mid, with: nil)?.isDescendant(of: control) == true else { continue }
            if isBarControl(control) {
                if barBack != nil || otherBack != nil { return nil }
                barBack = control
                continue
            }
            switch isInlineTitleControl(control, title: inlineTitle, box: box) {
            case .success(true): continue
            case .success(false):
                if barBack != nil || otherBack != nil { return nil }
                otherBack = control
            case .failure:
                indeterminate = true
            }
        }
        return barBack ?? (indeterminate ? nil : otherBack)
    }
}
#endif

extension Agent {
    /// A route's navigation bar, which draws its header (LLP 1115.000 D5.2): whether it shows, and where
    func navigationBarObservation(of host: NodeView) -> [String: Any]? {
        guard let route = presenter.navigation.routeSurfaces[host.id], route.node === host, let nav = route.navigationController else { return nil }
        let shown = !nav.isNavigationBarHidden && nav.navigationBar.window != nil
        return shown ? ["visible": true, "frame": AgreementReport.rect(box(nav.navigationBar))] : ["visible": false]
    }

    func drawnBarBoxes() -> [UInt32: BarLayoutBox] {
        let nav = presenter.navigation
        var boxes = nav.headerLayout { node in
            guard case .success(let place)? = barItem(node), RouteGeometry.shownBar(place.bar) != nil else { return nil }
            return BarLayoutBox(place.bar, place.item, "UIBarButtonItem")
        }
        #if os(iOS)
        for list in presenter.carrying("role:tablist") {
            let adopted = !ExactEnv.authoredChrome && nav.adopts(tablist: list)
            let rootController = adopted ? tabBarController(forTab: nil, panel: nil) : nil
            let rootTabs = rootController.flatMap { _ in nav.container.flatMap { NavigationTabs.of($0, presenter) } }
            let tabs = rootTabs?.tabs ?? list.childNodes.filter { $0.props["accessibilityRole"] == "tab" }
            let shown = rootController?.shownTabBar ?? RouteGeometry.shownBar(presenter.segments.bar(of: list.id))
            if let shown {
                boxes[list.id] = BarLayoutBox(shown, nil, shown is UITabBar ? "UITabBar" : "UICollectionView")
                for (index, tab) in tabs.enumerated() {
                    let panel = rootTabs.flatMap { $0.panels.indices.contains(index) ? $0.panels[index] : nil }
                    let controller = adopted ? (tabBarController(forTab: index, panel: panel) ?? rootController) : nil
                    let bar = controller?.shownTabBar ?? shown
                    let item = controller.flatMap { tabBarItem(ofTab: index, in: $0, panel: panel) } ?? presenter.segments.barItem(of: tab)?.item
                    if let item, case .success(let control) = presentedTabItem(item, in: bar, controller: controller) {
                        boxes[tab.id] = BarLayoutBox(control, nil, "UITabBarItem")
                    }
                }
            }
        }
        // A grip a grouped list projects (`reorderFor`) is where UIKit draws its
        // row's reorder control; the authored grip is hidden and has no box.
        for (id, node) in presenter.views where node.props["reorderFor"] != nil && boxes[id] == nil {
            if case .view(let control, _)? = presenter.groupedLists?.shown(node) {
                boxes[id] = BarLayoutBox(control, nil, "UICollectionViewListCell reorder control")
            }
        }
        #endif
        return boxes
    }

    /// Why a grouped list's projected reorder grip has no on-screen box now, or nil.
    func unavailableGroupedGrip(_ node: NodeView) -> String? {
        #if os(iOS)
        guard node.props["reorderFor"] != nil, case .refused(let why)? = presenter.groupedLists?.shown(node) else { return nil }
        return why
        #else
        return nil
        #endif
    }

    /// Report an off-screen or unshown grouped-list reorder grip as unavailable in `layout <id>`
    /// rather than exposing the hidden `0×0` authored box.
    func applyUnavailableGroupedGrip(to node: inout [String: Any], native: inout [String: Any], for v: NodeView) {
        guard let why = unavailableGroupedGrip(v) else { return }
        let vp = presenter.viewport
        node["space"] = ["unavailable": why, "capture": ["scale": Agent.r2(vp.window?.screen.scale ?? vp.traitCollection.displayScale)]]
        node["visible"] = ["hidden": true, "inert": v.disabled || v.inert, "inViewport": false, "clipped": true]
        node.removeValue(forKey: "geometry")
        node.removeValue(forKey: "radii")
        native["view"] = "UICollectionViewListCell reorder control"
    }

    #if os(iOS)
    /// Before accessibility loads, follow the item's backing view, including into the Duo rail.
    /// In the bar itself its title can identify a control that glass draws twice at one place.
    func drawnTabControl(_ item: UITabBarItem, in bar: UITabBar) -> UIView? {
        let items = bar.items ?? [], id = item.accessibilityIdentifier, title = item.title
        if let id, !id.isEmpty, items.filter({ $0.accessibilityIdentifier == id }).count != 1 { return nil }
        if let view = item.backingTabControl(in: bar) { return view }
        let uniqueTitle = title?.isEmpty == false && items.filter { $0.title == title }.count == 1
        var named: [UIView] = [], titled: [UIView] = [], pending = bar.subviews
        while let view = pending.popLast() {
            guard !view.isHidden, view.alpha > 0.01 else { continue }
            if let control = view as? UIControl {
                if let identifier = control.accessibilityIdentifier, !identifier.isEmpty {
                    if identifier == id { named.append(control) }
                    continue
                }
                if uniqueTitle, control.accessibilityLabel == title { titled.append(control) }
            }
            if uniqueTitle, let label = view as? UILabel, label.text == title,
               let control = sequence(first: view, next: \.superview).prefix(while: { $0 !== bar }).first(where: { $0 is UIControl }) {
                titled.append(control)
            }
            pending += view.subviews
        }
        var found: UIView?, frame: CGRect?
        for control in named.isEmpty ? titled : named {
            let box = control.convert(control.bounds, to: bar)
            guard !box.isEmpty, box.intersects(bar.bounds) else { continue }
            if let frame, frame != box { return nil }
            found = control
            frame = box
        }
        return found
    }
    #endif

    func layout() -> [String: Any] { layout(bars: drawnBarBoxes()) }

    func layoutDetails(_ ids: [Int], plan: Bool, expected: SnapshotTags) -> [String: Any] {
        #if os(iOS)
        if presenter.navigation.holdsAgentTargets {
            return ["error": "The UIKit targets are moving. Run clock settle first."]
        }
        #endif
        let bars = ids.isEmpty ? [:] : drawnBarBoxes()
        let scrolls = PresentedScrolls(presenter.viewport)
        let reply = Self.assembleLayoutDetails(
            ids: ids,
            expected: expected,
            readTags: currentSnapshotTags,
            readDetail: { layoutNodeDetail($0, includePlan: plan, bars: bars, scrolls: scrolls) },
            clock: session.now(),
            viewport: presenter.viewport.bounds.size
        )
        #if os(iOS)
        if reply["error"] == nil, reply["malformed"] == nil, presenter.navigation.holdsAgentTargets {
            return ["error": "The UIKit targets are moving. Run clock settle first."]
        }
        #endif
        return reply
    }

    func layout(bars: [UInt32: BarLayoutBox]) -> [String: Any] {
        let vp = presenter.viewport, shown = PresentedScrolls(vp)
        var nodes: [[String: Any]] = []
        for (id, v) in presenter.views.sorted(by: { $0.key < $1.key }) where v.window != nil {
            if presenter.menus.ownsConfirmationNode(v) {
                nodes.append(["id": Int(id), "presentation": "native-confirmation", "geometry": "unavailable"])
                continue
            }
            if bars[id] == nil, unavailableGroupedGrip(v) != nil { continue }
            let nativeAction = presenter.swipeActions.ownsAction(id)
            let actionView = presenter.swipeActions.actionView(id)
            // A bar's segment is where UIKit draws it.
            let scope = (v as? NodeView).flatMap { presenter.navigation.barSegment($0) }.map { s in
                s.control.convert(s.segment, to: vp).offsetBy(dx: -vp.pageOrigin.x, dy: -vp.pageOrigin.y)
            }
            let drawn = bars[id]
            let shift = nativeAction || scope != nil ? .zero : shown.shift(of: drawn?.view ?? v)
            // A box reach draws past its laid-out box is reported by that box (LLP 1123 D13)
            let frame = nativeAction ? actionView.map { box($0) } ?? .zero : scope ?? drawn.map { box($0.view, region: $0.region) } ?? box(v, region: v.laidOutBox)
            let r = frame.offsetBy(dx: shift.x, dy: shift.y)
            var n: [String: Any] = ["id": Int(id), "x": Agent.r2(r.origin.x), "y": Agent.r2(r.origin.y), "w": Agent.r2(r.width), "h": Agent.r2(r.height)]
            if !nativeAction, scope == nil, drawn == nil {
                n["radii"] = v.effectiveCornerSizes(in: v.laidOutBox).map { [Double($0.width), Double($0.height)] }
            }
            if nativeAction { n["presentation"] = "native-swipe-action"; n["visible"] = actionView != nil }
            // A waiting scroll (a closed swipe row's) is at its start, with no range until it scrolls.
            if v.scrollDormant { n["sx"] = 0.0; n["sy"] = 0.0; n["rx"] = 0.0; n["ry"] = 0.0 }
            if let sv = v.scrollView {
                n.merge(Agent.offset(of: sv, left: v.scrollLeftInset(sv), top: v.scrollTopInset(sv))) { _, new in new }
                n.merge(Agent.range(of: sv)) { _, new in new }
                // A zoomable scroller's zoom and range (LLP 1057.001.000 §6).
                if v.extras?.zoom != nil, let range = v.zoomRange {
                    n["scrollZoom"] = Double(sv.zoomScale); n["minZoom"] = Double(range.lowerBound); n["maxZoom"] = Double(range.upperBound)
                }
                let p = port(of: v, sv)
                n["port"] = [p[0] + Double(shift.x), p[1] + Double(shift.y), p[2], p[3]].map { Agent.r2(CGFloat($0)) }
                // How far past its own ends it sits: a stretched bounce is a
                // state a driver cannot read from the offset alone.
                let past = { (value: CGFloat, start: CGFloat, end: CGFloat) -> CGFloat in
                    if value < start - 0.5 { return value - start }
                    if value > end + 0.5 { return value - end }
                    return 0
                }
                let i = sv.adjustedContentInset
                let ox = past(sv.contentOffset.x, -i.left, max(-i.left, sv.contentSize.width + i.right - sv.bounds.width))
                let oy = past(sv.contentOffset.y, -i.top, max(-i.top, sv.contentSize.height + i.bottom - sv.bounds.height))
                if ox != 0 { n["ox"] = Agent.r2(ox) }
                if oy != 0 { n["oy"] = Agent.r2(oy) }
            }
            nodes.append(n)
        }
        for (id, leaf) in presenter.flats.leaves.sorted(by: { $0.key < $1.key }) {
            guard let host = presenter.flats.host(of: id), host.window != nil,
                  let frame = presenter.flats.frameInHost(id) else { continue }
            let shift = shown.shift(of: host.container)
            let r = box(host, region: host.convert(frame, from: host.container)).offsetBy(dx: shift.x, dy: shift.y)
            let local = CGRect(origin: .zero, size: leaf.frame.size)
            let corners = BorderPaint.reduced(BorderPaint.radii(leaf.style, in: local), in: local)
            nodes.append(["id": Int(id), "x": Agent.r2(r.minX), "y": Agent.r2(r.minY),
                          "w": Agent.r2(r.width), "h": Agent.r2(r.height),
                          "radii": corners.map { [Double($0.width), Double($0.height)] }])
        }
        nodes.append(contentsOf: inlineLayout(scrolls: shown))
        nodes.sort { ($0["id"] as? Int ?? 0) < ($1["id"] as? Int ?? 0) }
        // The page's environment (LLP 1012 §1): the insets the kernel was
        // given, and the keyboard's inset on the viewport, by the web's
        // `env()` names.
        let i = presenter.insets
        let env: [String: Any] = ["safe-area-inset-top": Agent.r2(i.top), "safe-area-inset-right": Agent.r2(i.right), "safe-area-inset-bottom": Agent.r2(i.bottom), "safe-area-inset-left": Agent.r2(i.left), "keyboard-inset-height": Agent.r2(presenter.keyboardInset)].merging(presenter.fold.env) { a, _ in a }
            .merging(LayoutRegions.env(presenter.regions, safe: (i.top, i.right, i.bottom, i.left), round: Agent.r2)) { a, _ in a }
        var reply: [String: Any] = ["clock": session.now(), "viewport": ["w": Agent.r2(vp.pageSize.width), "h": Agent.r2(vp.pageSize.height)], "env": env, "nodes": nodes]
        // A presentation the platform draws scaled (a floating sheet): its
        // boxes above are the authored frames times `scale`, not the app's doing.
        let scaled = presenter.modals.drawnScales.map { ["route": $0.route.props["navigationKey"] ?? "", "presentation": $0.kind, "scale": (Double($0.scale) * 1000).rounded() / 1000] as [String: Any] }
        if !scaled.isEmpty { reply["scaled"] = scaled }
        #if os(iOS)
        // The status bar's style and the system bars' hiding Exact asks for
        // (LLP 1105 D7), and the nodes that decided them.
        let bar = presenter.statusBar
        reply["statusBar"] = ["style": bar.style == .lightContent ? "light-content" : bar.style == .darkContent ? "dark-content" : "default",
                              "source": bar.source.map { Int($0) } ?? NSNull(),
                              "hidden": bar.hidden, "hiddenSource": bar.hiddenSource.map { Int($0) } ?? NSNull()] as [String: Any]
        #endif
        // The window's safe area, and the device's screen, where the viewport
        // sits on it (LLP 1035.002 D4's `screen` space) and the scene's
        // interface orientation: what a real touch's aim is checked against
        // (LLP 1080.000 D4).
        if let w = vp.window, let container = vp.superview {
            let safe = w.safeAreaInsets
            reply["safeArea"] = ["top": Agent.r2(safe.top), "right": Agent.r2(safe.right), "bottom": Agent.r2(safe.bottom), "left": Agent.r2(safe.left)]
            let screen = w.screen
            let origin = container.convert(presenter.pageFrame.origin, to: screen.coordinateSpace) // the page's area (LLP 1130)
            reply["screen"] = ["w": Agent.r2(screen.bounds.width), "h": Agent.r2(screen.bounds.height), "scale": Agent.r2(screen.scale),
                               "x": Agent.r2(origin.x), "y": Agent.r2(origin.y), "orientation": Agent.orientation(w.windowScene)]
        }
        return reply
    }


    // MARK: D1 — `layout <target> native`

    func nativeSubviews(_ id: UInt32, depth: Int, limit: Int, plan: Bool) -> [String: Any] {
        let runner = runnerNode(id, plan: plan)
        if let e = runner["error"] { return ["error": e] }
        // A stale id is refused before a layer is read.
        return showingHeldMotion { nativeSubviews(id, runner: runner, depth: depth, limit: limit, plan: plan) }
    }

    private func nativeSubviews(_ id: UInt32, runner: [String: Any], depth: Int, limit: Int, plan: Bool) -> [String: Any] {
        var reply: [String: Any]
        var root: UIView?, rootKind = "view", flatOnly: UInt32?
        if presenter.textHost(id) != nil {
            reply = layout(["id": Int(id), "plan": plan])
            if reply["error"] != nil { return reply }
            reply["nodes"] = nil
            root = presenter.textHost(id)
            if presenter.views[id] == nil { rootKind = "inline-owner" }
        } else {
            let vp = presenter.viewport
            reply = ["clock": session.now(), "viewport": ["w": Agent.r2(vp.pageSize.width), "h": Agent.r2(vp.pageSize.height)], "node": runner]
            if let parent = presenter.flats.inspectionParent(of: id), let pv = presenter.views[parent] {
                root = pv; rootKind = "flat-run"; flatOnly = id
            } else {
                // An SVG element: its `svg` node's view.
                var at = Agent.integer(runner["parent"])
                while let p = at, root == nil {
                    if let v = presenter.views[UInt32(p)] { if v.kind == "svg" { root = v; rootKind = "svg-owner" }; break }
                    at = Agent.integer(runnerNode(UInt32(p))["parent"])
                }
            }
        }
        var node = reply["node"] as? [String: Any] ?? runner
        var native = node["native"] as? [String: Any] ?? [:]
        native["subviews"] = root.map { presenter.inspectionDump($0, kind: rootKind, depth: depth, limit: limit, flatOnly: flatOnly) { self.box($0, region: $1) } }
            ?? ["unavailable": "no platform view for #\(id) (a live node no view, flat run or owner paints)"]
        node["native"] = native
        reply["node"] = node
        return reply
    }

    // MARK: D2 — `layout agree`

    func agreement(limit: Int) -> [String: Any] {
        let vp = presenter.viewport
        var reply: [String: Any] = ["clock": session.now(), "viewport": ["w": Agent.r2(vp.pageSize.width), "h": Agent.r2(vp.pageSize.height)]]
        let scale = vp.window?.screen.scale ?? vp.traitCollection.displayScale
        // A pixel, and the layout unit an edge is taken to before it is
        // rounded to one (`PixelGridIOS.swift`).
        let report = AgreementReport(tolerance: 1 / max(scale, 1) + 1.0 / 64)
        guard let kernel = kernelFrames() else { return ["error": "layout agree: the runner's frames are unreadable"] }
        guard let exactView = presenter.session?.view else { return ["error": "layout agree: the session has no view"] }
        if exactView.window == nil { report.incomplete("no-window") }
        let roots = presenter.surfaces(includingRetiring: true).map { ($0.view, $0.label) }
        presenter.inspectAgreement(roots: roots, kernel: kernel, inFlight: nativeInFlight() || settle() != nil, report: report) { self.box($0) }
        if currentEpoch() != kernel.epoch { report.incomplete("spanned") }
        reply["agreement"] = report.json(limit: limit)
        return reply
    }
}

extension Presenter {
    /// Kinds whose view holds a platform object: what they add is UIKit's
    /// (NodePool's heavy leaves, LLP 1068 §4.0).
    private static let platformKinds: Set<String> = NodePool.leaves

    /// The trees the presenter keeps on purpose: parked, leaving.
    private func keptTrees() -> (parked: (roots: [NodeView], members: Set<ObjectIdentifier>), leaving: Set<ObjectIdentifier>) {
        var leaving = Set<ObjectIdentifier>()
        for l in self.leaving.values {
            leaving.insert(ObjectIdentifier(l.view))
            for m in l.members { leaving.insert(ObjectIdentifier(m)) }
        }
        return (pool.inspection, leaving)
    }

    private func liveView(_ v: UIView) -> NodeView? {
        guard let n = v as? NodeView, views[n.id] === n else { return nil }
        return n
    }

    /// Whether Exact owns `v`'s subview list, so a subview nothing accounts
    /// for there is a stray. `owner` is the nearest node view at or above `v`.
    private func inspectionJudges(_ v: UIView, owner: NodeView?) -> Bool {
        if let n = liveView(v) { return !Self.platformKinds.contains(n.kind) && n.props["hatch"] == nil }
        if v === viewport || v === documentMount || v === root || v === session?.view { return true }
        if fixedOverlay.inspectionOwns(v, under: owner) { return true }
        if let o = owner {
            let containers: [UIView?] = [o.clipBox, o.scroll, o.overlay, o.materialView?.contentView,
                                         o.glassGroupView?.contentView, o.glassSlot?.contentView]
            if containers.contains(where: { $0 === v }) { return true }
        }
        return surfaces(includingRetiring: true).contains { $0.view === v } || menus.inspectionOwns(v)
    }

    /// What accounts for `sub`, a subview of `parent` under node `owner`, by
    /// identity: its role and the node it belongs to; nil when nothing does.
    private func inspectionAccount(_ sub: UIView, in parent: UIView, owner: NodeView?) -> (role: String, owner: UInt32?)? {
        // A `position: fixed` holder (`FixedOverlayIOS.swift`). Nothing of its owner's hangs
        // in it, so a hatched or platform owner excuses no view there.
        if fixedOverlay.inspectionOwns(sub, under: owner) { return ("fixed", owner?.id) }
        if let o = owner, !fixedOverlay.inspectionOwns(parent, under: o) {
            let id = o.id
            if sub === o.symbolView { return ("glyph", id) }
            // A paragraph's painted words (`NodeView.hostText`).
            if sub === o.textView { return ("text", id) }
            if sub === o.materialView || sub === o.glassSlot || sub === o.glassGroupView || sub === o.vibrancyView { return ("material", id) }
            if sub === o.clipBox { return ("clip", id) }
            // A box's extension (LLP 1123 D13), whose own subviews are UIKit's
            if sub === o.boxExtension?.view { return ("extension", id) }
            if sub === o.metal || sub === o.overlay { return ("canvas", id) }
            if sub === o.field || sub === o.textArea { return ("editor", id) }
            if sub === o.scroll { return ("scroll", id) }
            if sub === o.scroll?.content { return ("scroll content", id) }
            if sub === o.video || sub === o.web { return ("heavy", id) }
            if sub === controls.controls[id] { return ("control", id) }
            if segments.inspectionOwns(sub) { return ("segment", id) }
            if swipeActions.inspectionOwns(sub) { return ("swipe", id) }
            if rowCells.inspectionOwns(sub) { return ("row-cells", id) }
            if groupedLists?.inspectionOwns(sub) == true { return ("grouped-list", id) }
            if Self.platformKinds.contains(o.kind) || o.props["hatch"] != nil { return ("platform", id) }
        }
        if menus.inspectionOwns(sub) { return ("menu", owner?.id) }
        // A live flight's layer on the presentation it flies in, and the
        // empty slot it holds open where its view lays out (FlightsIOS.swift).
        if flightHost.owns(sub) { return ("flight", nil) }
        // A grouped list's background past the viewport's edge, beside it (LLP 1116.004 D2).
        if owner == nil, groupedLists?.inspectionOwns(sub) == true { return ("grouped-list", nil) }
        if sub === viewport { return ("viewport", nil) }
        if sub === documentMount { return ("document mount", nil) }
        if sub === root { return ("document", nil) }
        if session?.view?.inspectionOwned.contains(where: { $0 === sub }) == true { return ("probe", nil) }
        if session?.buttonMeasurements.probeView === sub { return ("probe", nil) }
        #if os(iOS)
        // The readable width's measuring view, in the session view or an owner's view (LLP 1123 D8)
        if ReadableWidthIOS.view(in: parent) === sub { return ("probe", nil) }
        #endif
        if surfaces(includingRetiring: true).contains(where: { $0.owned.contains { $0 === sub } }) { return ("modal", nil) }
        // A controller's root view: navigation stacks, tabs, a modal's
        // covered owner. Its interior is UIKit's; nodes in it are matched.
        if sub.next is UIViewController { return ("controller", nil) }
        if let scroll = parent as? UIScrollView {
            #if !os(tvOS)
            if sub === scroll.refreshControl { return ("refresh", owner?.id) }
            #endif
            if String(describing: Swift.type(of: sub)) == "_UIScrollViewScrollIndicator" { return ("indicator", owner?.id) }
            // iOS 26's scroll edge effect (LLP 1077 D16): UIKit hangs each
            // edge's effect in a passthrough container on the scroll view,
            // the root viewport's included under `viewport-fit="cover"`.
            let kinds = sub.subviews.map { String(describing: Swift.type(of: $0)) }
            if String(describing: Swift.type(of: sub)) == "_UITouchPassthroughView",
               kinds.contains(where: { $0 == "ScrollEdgeEffectView" || $0 == "BackdropView" }) { return ("edge-effect", owner?.id) }
            if isLargeTitleView(sub), Agent.bar(following: scroll)?.navigationController != nil { return ("large-title", owner?.id) }
        }
        return nil
    }

    /// The host that hid `n`, when one may (D3's hiders).
    private func inspectionHider(_ n: NodeView) -> String? {
        if n.placementHidden { return "placement" }
        if n.disclosureHidden { return "navigation" }
        // Lifted out of a hidden ancestor's view, so hidden itself (`fixedHidden`, LLP 1083.001 D4).
        if n.props["fixedHidden"] == "true" { return "fixed" }
        if segments.hides(n) { return "segments" }
        if menus.hides(n) { return "menus" }
        if navigation.routeSurfaces.values.contains(where: { $0.lifted === n }) { return "navigation" }
        if swipeActions.hides(n) { return "swipe" }
        if groupedLists?.hides(n) == true { return "grouped-list" }
        return nil
    }

    private func geometryAnimating(_ layer: CALayer) -> Bool {
        func moves(_ animation: CAAnimation) -> Bool {
            if let group = animation as? CAAnimationGroup { return group.animations?.contains(where: moves) == true }
            guard let path = (animation as? CAPropertyAnimation)?.keyPath, let property = path.split(separator: ".").first else { return false }
            return ["bounds", "position", "transform", "anchorPoint"].contains(String(property))
        }
        return layer.animationKeys()?.contains { layer.animation(forKey: $0).map(moves) == true } == true
    }

    /// D1: the views and flat-leaf layers under `root`, preorder, bounded;
    /// `box` puts a view's region in the viewport's space.
    func inspectionDump(_ root: UIView, kind: String, depth: Int, limit: Int, flatOnly: UInt32?,
                        box: (UIView, CGRect?) -> CGRect) -> [String: Any] {
        let kept = keptTrees()
        var entries: [[String: Any]] = [], truncated: [String] = []
        func cut(_ reason: String) { if !truncated.contains(reason) { truncated.append(reason) } }
        func layers(of n: NodeView, at d: Int) {
            for (layer, leaves) in flats.inspectionLayers(under: n.id) {
                if let only = flatOnly, !leaves.contains(only) { continue }
                guard entries.count < limit else { cut("limit"); return }
                // A run of zero-sized leaves has an empty path, whose box is
                // null (infinite origins): reported as empty, never encoded.
                let local = (layer as? CAShapeLayer).map { $0.path?.boundingBoxOfPath ?? .null } ?? layer.frame
                let path: [String: Any] = local.isNull || local.isInfinite || ![local.minX, local.minY, local.width, local.height].allSatisfy(\.isFinite)
                    ? ["x": 0, "y": 0, "w": 0, "h": 0, "empty": true] : AgreementReport.rect(box(n.container, local))
                var e: [String: Any] = ["kind": "layer", "depth": d, "class": String(describing: Swift.type(of: layer)),
                                        "role": leaves.count > 1 ? "flat-run" : "flat-leaf", "leaves": leaves.prefix(16).map(Int.init),
                                        "leafCount": leaves.count, "path": path,
                                        "attached": layer.superlayer != nil, "hidden": layer.isHidden, "opacity": Agent.r2(CGFloat(layer.opacity))]
                if !CATransform3DIsIdentity(layer.transform) { e["transform"] = "3d" }
                entries.append(e)
            }
        }
        func visit(_ v: UIView, _ d: Int, parent: UIView?, owner: NodeView?) {
            guard entries.count < limit else { cut("limit"); return }
            var e: [String: Any] = ["kind": "view", "depth": d, "class": String(describing: Swift.type(of: v)), "frame": AgreementReport.rect(box(v, nil)),
                                    "hidden": v.isHidden, "alpha": Agent.r2(v.alpha), "interactive": v.isUserInteractionEnabled]
            var l: [String: Any] = ["masksToBounds": v.layer.masksToBounds, "zPosition": Double(v.layer.zPosition)]
            let t = v.layer.transform
            if !CATransform3DIsIdentity(t) {
                if CATransform3DIsAffine(t) {
                    let a = CATransform3DGetAffineTransform(t)
                    l["transform"] = [a.a, a.b, a.c, a.d, a.tx, a.ty].map { Agent.r2($0) }
                } else { l["transform"] = "3d" }
            }
            e["layer"] = l
            let n = liveView(v)
            if let n { e["node"] = Int(n.id) }
            else if kept.parked.members.contains(ObjectIdentifier(v)) { e["role"] = "pooled" }
            else if kept.leaving.contains(ObjectIdentifier(v)) { e["role"] = "leaving" }
            else if let parent, let a = inspectionAccount(v, in: parent, owner: owner) { e["role"] = a.role; if let o = a.owner { e["owner"] = Int(o) } }
            else { e["role"] = "unaccounted" }
            let nextOwner = n ?? owner
            let entered = n != nil || inspectionJudges(v, owner: nextOwner)
            if !entered, !v.subviews.isEmpty { e["opaque"] = "platform"; e["children"] = v.subviews.count }
            entries.append(e)
            // A node's flat layers are one level down, under the same bound as its views.
            if let n {
                if d + 1 > depth { if !flats.inspectionLayers(under: n.id).isEmpty { cut("depth") } } else { layers(of: n, at: d + 1) }
            }
            guard entered else { return }
            if d + 1 > depth { if !v.subviews.isEmpty { cut("depth") }; return }
            for sub in v.subviews { visit(sub, d + 1, parent: v, owner: nextOwner) }
        }
        if flatOnly != nil, let n = root as? NodeView { layers(of: n, at: 0) } else { visit(root, 0, parent: nil, owner: root as? NodeView) }
        var out: [String: Any] = ["root": kind, "depth": depth, "limit": limit, "count": entries.count, "complete": truncated.isEmpty, "entries": entries]
        if !truncated.isEmpty { out["truncated"] = truncated }
        return out
    }

    /// D2: walk `roots` and the kept trees, then compare frames; `box` puts
    /// a view in the viewport's space for a disagreement's report.
    func inspectAgreement(roots: [(UIView, String)], kernel: KernelFrames, inFlight: Bool, report: AgreementReport,
                          box: (UIView) -> CGRect) {
        if !kernel.complete { report.incomplete("frames-cap") }
        if inFlight { report.incomplete("in-flight") }
        let kept = keptTrees()
        let retiringRoots = modals.inspectionRetiring + (navigation.retiringRoots as [UIView])
        report.walked = roots.map(\.1)
        var seen: [UInt32: NodeView] = [:]
        var stack: [(UIView, NodeView?)] = roots.reversed().map { ($0.0, nil) }
        walk: while let (v, owner) = stack.popLast() {
            let judged = inspectionJudges(v, owner: owner)
            // A box's extension holds UIKit's own views, which the check does not judge (LLP 1123 D13)
            for sub in v.heldSubviews.reversed() {
                report.views += 1
                if report.views > AgreementReport.walkCap { report.incomplete("walk-cap"); break walk }
                if judged { report.judged += 1 } else {
                    report.opaque += 1
                    if let what = elements.regionOwner(of: sub) { report.opaqueBy[what, default: 0] += 1 }
                }
                if let n = sub as? NodeView {
                    // In the presenter's map is not alive: the kernel must
                    // still have the node (a complete `frames`), or the view
                    // is a retired one the map forgot to drop.
                    if views[n.id] === n, kernel.complete, kernel.frames[n.id] == nil {
                        var fields: [String: Any] = ["class": "NodeView", "retired": Int(n.id), "inMap": true, "frame": AgreementReport.rect(box(n))]
                        if let o = owner { fields["under"] = Int(o.id) }
                        report.add("stray", fields)
                        continue
                    }
                    if views[n.id] === n {
                        seen[n.id] = n
                        if n.window != nil {
                            report.hiddenCompared += 1
                            let hider = inspectionHider(n)
                            let displayNone = kernel.frames[n.id]?.displayNone ?? (n.style["display"]?.string == "none")
                            if n.isHidden {
                                if let hider { report.claim(hider) }
                                else if displayNone { report.claim("display") }
                                else { report.add("hidden", ["id": Int(n.id), "native": ["hidden": true], "expected": ["hidden": false]]) }
                            } else if n.placementHidden {
                                report.add("hidden", ["id": Int(n.id), "native": ["hidden": false], "expected": ["hidden": true], "hider": "placement"])
                            } else if displayNone {
                                report.add("hidden", ["id": Int(n.id), "native": ["hidden": false], "expected": ["hidden": true], "hider": "display"])
                            }
                        }
                        stack.append((n, n))
                        continue
                    }
                    if kept.parked.members.contains(ObjectIdentifier(n)) || kept.leaving.contains(ObjectIdentifier(n)) { continue }
                    // A retiring modal keeps its removed route on screen until
                    // UIKit's dismissal ends, and a removed route its views until
                    // UIKit's transition ends: kept on purpose.
                    if retiringRoots.contains(where: { n === $0 || n.isDescendant(of: $0) }) { continue }
                    // An unmapped node view is a leak wherever it hangs, an
                    // opaque controller interior included (D3: nodes there are matched).
                    do {
                        var fields: [String: Any] = ["class": "NodeView", "retired": Int(n.id), "frame": AgreementReport.rect(box(n))]
                        if let o = owner { fields["under"] = Int(o.id) }
                        report.add("stray", fields)
                    }
                    continue
                }
                if judged, inspectionAccount(sub, in: v, owner: owner) == nil {
                    var fields: [String: Any] = ["class": String(describing: Swift.type(of: sub)), "frame": AgreementReport.rect(box(sub))]
                    if let o = owner { fields["under"] = Int(o.id) }
                    report.add("stray", fields)
                    continue
                }
                stack.append((sub, owner))
            }
        }
        // The trees kept on purpose must not show or take input (D2).
        for root in kept.parked.roots {
            report.parkedRoots += 1
            if !root.isHidden { report.add("parked-visible", ["class": "NodeView", "frame": AgreementReport.rect(box(root))]) }
        }
        for (id, l) in leaving {
            report.leaving += 1
            if l.view.isUserInteractionEnabled || !l.view.accessibilityElementsHidden {
                report.add("leaving-interactive", ["id": Int(id), "interactive": l.view.isUserInteractionEnabled, "accessibilityHidden": l.view.accessibilityElementsHidden])
            }
        }
        if !inFlight { compareFrames(kernel, seen: seen, report: report) }
        labelDisagreements(report, kernel: kernel)
    }

    /// testIds from the snapshot the walk read, never a later tree: a live
    /// node (mapped and in `frames`) gives its own; a retired one none.
    private func labelDisagreements(_ report: AgreementReport, kernel: KernelFrames) {
        func testId(_ id: Any?) -> String? {
            guard let id = id as? Int, let v = views[UInt32(id)], kernel.frames[UInt32(id)] != nil else { return nil }
            return v.props["testId"]
        }
        report.found = report.found.map { d in
            var d = d
            if let t = testId(d["id"]) { d["testId"] = t }
            if let t = testId(d["under"]) { d["underTestId"] = t }
            return d
        }
    }

    /// `frame` (D2): only an ordinary node — in a window, untransformed in
    /// the view and the model, not animating, not placed, projected, held
    /// or reparented — and its origin only where its superview lines up
    /// with its parent's bounds.
    private func compareFrames(_ kernel: KernelFrames, seen: [UInt32: NodeView], report: AgreementReport) {
        for id in kernel.order {
            guard let f = kernel.frames[id] else { continue }
            if f.inlineRun { report.skip("inline"); continue }
            if f.hostOwned { report.skip("region"); continue }
            guard let v = views[id] else {
                if flats.isFlat(id) { report.skip("flat") }
                else if inlineOwners[id] != nil { report.skip("inline") }
                else {
                    var at = f.parent, svg = false
                    while let p = at { if let pv = views[p] { svg = pv.kind == "svg"; break }; at = kernel.frames[p]?.parent }
                    report.skip(svg ? "svg" : "unviewed")
                }
                continue
            }
            guard seen[id] === v, v.window != nil else { report.skip("offWindow"); continue }
            if v.placedAncestor != nil { report.skip("placed"); continue }
            if menus.projects(v) || swipeActions.projects(v) || groupedLists?.projects(v) == true { report.skip("projected"); continue }
            if navigation.routeSurfaces[id]?.node === v { report.skip("route"); continue }
            if f.transformed || !CATransform3DIsIdentity(v.layer.transform) { report.skip("transformed"); continue }
            if geometryAnimating(v.layer) { report.skip("animating"); continue }
            let sv = v.superview
            var sizeOnly = false, parentShift = CGPoint.zero
            if let parent = f.parent {
                guard let pv = views[parent] else { report.skip("reparented"); continue }
                if sv === pv {
                    parentShift = pv.laidOutOrigin
                } else if sv === pv.scroll?.content || sv === pv.overlay {
                    sizeOnly = true
                } else if let sv, [pv.clipBox, pv.materialView?.contentView, pv.glassGroupView?.contentView, pv.glassSlot?.contentView].contains(where: { $0 === sv }) {
                    sizeOnly = !(sv.frame == pv.bounds && sv.bounds.origin == .zero)
                } else { report.skip("reparented"); continue }
                // A collection row's origin is the list's (LLP 1080.001 §5).
                if collections.owns(parent) { sizeOnly = true }
            } else if sv !== root { report.skip("reparented"); continue }
            // A box is compared where it is placed in its parent's laid-out box, less what reach or cover draws past either (LLP 1123 D13)
            let native = parentShift == .zero ? v.placedFrame : v.placedFrame.offsetBy(dx: -parentShift.x, dy: -parentShift.y)
            report.compare(id, kernel: f.rect, native: native, sizeOnly: sizeOnly)
        }
    }
}
extension Agent {
    #if os(iOS)
    private func tabStack(forTab index: Int?, panel: NodeView?) -> UIViewController? {
        let nav = presenter.navigation
        if let index, let stack = nav.tabStackController(ofTab: index) { return stack }
        guard let panel else { return nil }
        return nav.routeSurfaces.values.first { $0.node === panel || nav.logicalParent(of: $0.node) === panel }?.stack
    }

    private func enclosingTabBarController(of stack: UIViewController, within owner: UIViewController) -> UITabBarController? {
        var found: UITabBarController?
        for holder in sequence(first: stack, next: \.parent) {
            if let tabs = holder as? UITabBarController { found = tabs }
            if holder === owner { return found }
        }
        return nil
    }

    /// The `UITabBarController` holding `index`/`panel`'s tab (or the first root tab): Exact's own, or one found
    /// from the tabs' stacks up to `primaryOwner` (never an embedder's above `primaryOwner`, LLP 1075.003 §3.6).
    func tabBarController(forTab index: Int?, panel: NodeView?) -> UITabBarController? {
        let navigation = presenter.navigation
        if let own = navigation.tabController { return own }
        guard let owner = navigation.primaryOwner else { return nil }
        if let stack = tabStack(forTab: index, panel: panel), let found = enclosingTabBarController(of: stack, within: owner) { return found }
        return navigation.primaryStacks.lazy.compactMap { self.enclosingTabBarController(of: $0, within: owner) }.first
    }

    /// The `UITabBarItem` standing for root tab `index` in `controller` (Exact's own or the app's `tabContainer`).
    func tabBarItem(ofTab index: Int, in controller: UITabBarController, panel: NodeView? = nil) -> UITabBarItem? {
        let nav = presenter.navigation
        if controller === nav.tabController { return nav.barItem(ofTab: index) }
        let stack = tabStack(forTab: index, panel: panel)
        func holds(_ vc: UIViewController) -> Bool {
            if let stack { return sequence(first: stack, next: \.parent).contains { $0 === vc } }
            if let panel, let view = vc.viewIfLoaded { return panel.isDescendant(of: view) }
            return false
        }
        if #available(iOS 18.0, *), !controller.tabs.isEmpty {
            let bar = controller.tabBar
            let matched = controller.tabs.enumerated().first { $0.element.viewController.map(holds) == true }
            let slot = matched?.offset ?? index
            if bar.window != nil, let count = bar.items?.count, count < controller.tabs.count, slot >= count - 1 { return nil }
            let barItem: (Int) -> UITabBarItem? = { i in bar.items.flatMap { $0.indices.contains(i) ? $0[i] : nil } }
            if let matched { return matched.element.viewController?.tabBarItem ?? barItem(matched.offset) }
            guard controller.tabs.indices.contains(index) else { return nil }
            return controller.tabs[index].viewController?.tabBarItem ?? barItem(index)
        }
        guard let controllers = controller.viewControllers else { return nil }
        let vc: UIViewController? = controllers.first(where: holds)
            ?? (controllers.indices.contains(index) ? controllers[index] : nil)
        guard let item = vc?.tabBarItem else { return nil }
        return controller.tabBar.items?.contains(where: { $0 === item }) == true ? item : nil
    }

    /// Whether UIKit is replacing an iPad's tab list in a tab controller that holds a tab's stack: Exact's
    /// own, or each of the app's from a stack up to the container its `tabContainer` hatch returned, that
    /// container included (LLP 1075.003 §3.6). A tab controller above the container is an embedder's and is
    /// not asked.
    private var replacingStacksTabList: Bool {
        let navigation = presenter.navigation
        if let own = navigation.tabController { return own.replacingTabList }
        guard let owner = navigation.primaryOwner else { return false }
        var asked = Set<ObjectIdentifier>()
        return navigation.primaryStacks.contains { stack in
            var holders: [UITabBarController] = []
            for holder in sequence(first: stack, next: \.parent) {
                if let tabs = holder as? UITabBarController { holders.append(tabs) }
                // Only a stack inside the container has holders to ask
                if holder === owner { return holders.contains { asked.insert(ObjectIdentifier($0)).inserted && $0.replacingTabList } }
            }
            return false
        }
    }
    #endif

    /// Native transitions, keyboard work and an agent-issued caret reveal
    /// must finish before `clock settle` returns (LLP 1035.003 D5).
    func nativeInFlight() -> Bool {
        if hostsInTransition || nativeGeometryInFlight() { return true }
        #if os(iOS)
        // UIKit takes about 1.3 s to replace an iPad's top tab bar with its sidebar, or the sidebar with the
        // bar (iPadOS 26.5, 27.2), and animates no layer the geometry walk sees.
        if replacingStacksTabList { return true }
        #endif
        // A smooth correction (a list following its end, a smooth
        // `scrollIntoView`) and an element reveal are UIKit's scroll
        // animation under platform timing (LLP 1070.000 §11, §14): the fixed
        // point is where it lands, within settle's bound (LLP 1035.003 D5).
        if !presenter.collections.animating.isEmpty || presenter.elementScrolls.revealsInFlight || session.activationInFlight || presenter.launchAutofocusPending { return true }
        guard let editor = pendingTextReveal else { return false }
        guard let node = editor.owner, presenter.views[node.id] === node,
              node.textArea === editor, !presenter.navigation.isInactiveRoute(containing: node),
              editor.window != nil, editor.isFirstResponder,
              !editor.isTracking, !editor.isDragging, !editor.isDecelerating,
              let selection = editor.selectedTextRange else {
            pendingTextReveal = nil
            return false
        }
        // TextKit's caret can exceed the authored line box. Clamp both
        // alignments to UIKit's scrollable range; require only reachable
        // visibility, with one physical pixel for native quantization.
        let caret = editor.caretRect(for: selection.end)
        let inset = editor.adjustedContentInset
        let minimum = -inset.top
        let maximum = max(minimum, editor.contentSize.height + inset.bottom - editor.bounds.height)
        let top = min(max(caret.minY - inset.top, minimum), maximum)
        let bottom = min(max(caret.maxY + inset.bottom - editor.bounds.height, minimum), maximum)
        let tolerance = 1 / max(editor.traitCollection.displayScale, 1)
        let offset = editor.contentOffset.y
        if editor.bounds.height <= 0 || (offset >= min(top, bottom) - tolerance && offset <= max(top, bottom) + tolerance) {
            pendingTextReveal = nil
            return false
        }
        return true
    }

    /// UIKit can animate keyboard-driven geometry even when the agent applies
    /// its own resize synchronously. Observe only this session's mounted views;
    /// inspecting geometry animations avoids waiting for a caret's opacity blink.
    func nativeGeometryInFlight() -> Bool {
        guard presenter.viewport.window != nil else { return false }
        func movesGeometry(_ animation: CAAnimation) -> Bool {
            if let group = animation as? CAAnimationGroup {
                return group.animations?.contains(where: movesGeometry) == true
            }
            guard let path = (animation as? CAPropertyAnimation)?.keyPath,
                  let property = path.split(separator: ".").first else { return false }
            return ["bounds", "position", "transform", "sublayerTransform", "anchorPoint", "zPosition"].contains(String(property))
        }
        var pending = [presenter.viewport] + presenter.presentations(includingRetiring: true)
        let now = CACurrentMediaTime()
        var moving = false
        LayerMotion.pruneUnbegun(now: now)
        while let view = pending.popLast() {
            guard !view.isHidden, view.alpha > 0, (view as? NodeView)?.drawnBySurface != true else { continue }
            // Only one still running (`inFlight`): not one held at speed 0
            // for the agent's clock (a lowered `@keyframes`), repeating for
            // ever, or kept on the layer past its end. Every one is looked
            // at, so ones with no begin time are first seen together.
            for key in view.layer.animationKeys() ?? [] {
                if let a = view.layer.animation(forKey: key), movesGeometry(a), LayerMotion.inFlight(a, on: view.layer, key: key, now: now) { moving = true }
            }
            pending.append(contentsOf: view.subviews)
        }
        return moving
    }
}
#endif
